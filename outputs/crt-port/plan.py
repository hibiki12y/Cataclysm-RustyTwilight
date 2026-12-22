#!/usr/bin/env python3
"""Plan the parallel CRT port. packages.json holds the packages and their status.

plan.py check              validate coverage, dependencies and write sets
plan.py waves              project all remaining waves
plan.py table              print the wave table for todo.md
plan.py args [--lanes N]   print the arguments of the next wave for the workflow
plan.py show ID            print one package in full
plan.py diff ID BASE REF   compare the files changed in a checkout with the package's write set
plan.py done|todo ID...    record merged packages, or reopen them
"""
import collections, functools, json, os, pathlib, re, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parent.parent
DATA = HERE / "packages.json"
plan = json.loads(DATA.read_text())
pk = plan["packages"]
cfg = plan["policy"]
SIZE = {"S": 1, "M": 2, "L": 4}
VALUE = {"high": 3, "medium": 1, "low": 0}
writes = lambda p: set(p["exclusive_files"]) | set(p["new_files"])


def schedule():
    done = {k for k, p in pk.items() if p["status"] == "done"}
    stopped = {k for k, p in pk.items() if p["status"] == "hold"}
    while True:
        more = {k for k, p in pk.items() if k not in stopped and set(p["needs"]) & stopped}
        if not more:
            break
        stopped |= more
    active = set(pk) - done - stopped
    users = collections.defaultdict(set)
    for k in active:
        for n in pk[k]["needs"]:
            users[n].add(k)

    @functools.lru_cache(None)
    def depth(k):
        return 1 + max((depth(x) for x in users[k]), default=0)

    @functools.lru_cache(None)
    def below(k):
        return frozenset({k}).union(*(below(x) for x in users[k]))

    def score(k):
        wanted = any(pk[x]["priority"] for x in below(k))
        return (pk[k]["foundation"], VALUE[pk[k]["value"]] * 6 + depth(k) * 5 + min(len(below(k)), 40) / 4 + 15 * wanted, k)

    waves = []
    while active:
        wave, taken, seams, load = [], set(), collections.Counter(), 0
        for k in sorted((k for k in active if set(pk[k]["needs"]) <= done), key=score, reverse=True):
            p = pk[k]
            if len(wave) >= cfg["wave_packages"] or load + SIZE[p["size"]] > cfg["wave_load"]:
                continue
            if writes(p) & taken or set(p["seam_files"]) & taken or any(seams[f] for f in writes(p)):
                continue
            if any(seams[f] >= cfg["seam_users"] for f in p["seam_files"]):
                continue
            wave.append(k)
            taken |= writes(p)
            seams.update(p["seam_files"])
            load += SIZE[p["size"]]
        if not wave:
            sys.exit("no package is ready; check the dependencies")
        waves.append(wave)
        done |= set(wave)
        active -= set(wave)
    return waves, stopped


def lanes():
    root = pathlib.Path(cfg["root"])
    probe = next(p for p in (root, *root.parents) if p.exists())
    stat = os.statvfs(probe)
    free = stat.f_bavail * stat.f_frsize / 2**30
    # Lanes and the integration checkout of an earlier wave are reused and already hold their share.
    ready = len([p for p in root.glob("lane-*") if p.is_dir() and not p.name.endswith("-target")])
    spare = free - cfg["reserve_gib"] - (0 if (root / "integration").exists() else cfg["integration_gib"])
    room = ready + int(spare // cfg["lane_gib"]) if spare >= 0 else 0
    return min(cfg["max_lanes"], room), free


def check():
    errors = []
    todo = (REPO / "todo.md").read_text()
    ids = re.findall(r"^- \[ \] \*\*([A-Z]\d\d)\*\* ", todo, re.M)
    planned = {i.split(":")[0] for p in pk.values() if p["status"] != "done" for i in p["items"]}
    errors += [f"todo item without a package: {i}" for i in ids if i not in planned]
    errors += [f"duplicate todo id: {i}" for i, n in collections.Counter(ids).items() if n > 1]
    errors += [f"open package {k} names closed item {i}" for k, p in pk.items() if p["status"] != "done"
               for i in p["items"] if i.split(":")[0] not in ids]
    unmarked = [l for l in todo.split("## 남은 미구현 요소")[1].split("### 의도적으로")[0].splitlines()
                if l.startswith("- [ ]") and not re.match(r"- \[ \] \*\*[A-Z]\d\d\*\* ", l)]
    errors += [f"open item without an id: {l[:60]}" for l in unmarked]
    for k, p in pk.items():
        errors += [f"{k} needs unknown package {n}" for n in p["needs"] if n not in pk]
    waves, stopped = schedule()
    for n, wave in enumerate(waves):
        owner = {}
        for k in wave:
            for f in writes(pk[k]):
                if f in owner:
                    errors.append(f"wave {n}: {owner[f]} and {k} both write {f}")
                owner[f] = k
    print("\n".join(errors) or f"ok: {len(ids)} open items, {len(pk)} packages, {len(waves)} waves, {len(stopped)} on hold")
    return bool(errors)


def main():
    cmd, rest = (sys.argv[1] if len(sys.argv) > 1 else "help"), sys.argv[2:]
    if cmd == "check":
        return check()
    if cmd == "waves":
        waves, stopped = schedule()
        for n, wave in enumerate(waves, plan["merged_waves"]):
            print(f"{n:02}", *wave)
        print("hold", *sorted(stopped))
    elif cmd == "table":
        waves, stopped = schedule()
        cell = lambda k: pk[k]["title"] + (f" ({', '.join(pk[k]['items'])})" if pk[k]["items"] else " (공용 기반)")
        print("| 웨이브 | 작업 묶음 (항목) |\n|---|---|")
        for n, wave in enumerate(waves, plan["merged_waves"]):
            print(f"| {n} | {' · '.join(map(cell, wave))} |")
        print("\n| 보류한 묶음 (항목) | 먼저 정할 것 |\n|---|---|")
        for k in sorted(stopped):
            why = pk[k].get("decision") or "선행 묶음이 보류됨: " + ", ".join(pk[n]["title"] for n in pk[k]["needs"] if n in stopped)
            print(f"| {cell(k)} | {why} |")
    elif cmd == "args":
        room, free = lanes()
        if rest[:1] == ["--lanes"]:
            room = min(room, int(rest[1]))
        if room < 1:
            sys.exit(f"only {free:.0f} GiB free; one lane needs {cfg['lane_gib']} GiB plus the reserve")
        waves, _ = schedule()
        if not waves:
            sys.exit("no package is left")
        row = lambda k: {f: pk[k][f] for f in ("title", "size", "native_capture", "risk", "owns_integrator_files")} | {"id": k} | {f: pk[k][f] for f in ["carry"] if f in pk[k]}
        print(json.dumps({"wave": plan["merged_waves"], "repo": str(REPO), "root": cfg["root"], "branch": cfg["branch"],
                          "lanes": min(room, len(waves[0])), "packages": [row(k) for k in waves[0]]},
                         ensure_ascii=False))
    elif cmd == "show":
        print(json.dumps(pk[rest[0]], ensure_ascii=False, indent=1))
        print("integrator files:", *plan["integrator_files"], sep="\n  ")
    elif cmd == "diff":
        p, (base, ref) = pk[rest[0]], rest[1:3]
        names = subprocess.run(["git", "diff", "--name-only", f"{base}...{ref}"], text=True, check=True, stdout=subprocess.PIPE).stdout.split()
        owned = set(plan["integrator_files"])
        for f in names:
            kind = ("own" if f in writes(p) else "INTEGRATOR" if f in owned and not p["owns_integrator_files"]
                    else "seam" if f in p["seam_files"] + plan["seam_files"] else "test" if "/tests" in f or f.startswith("tests/") else "UNPLANNED")
            print(f"{kind:10} {f}")
    elif cmd in ("done", "todo"):
        unknown = [k for k in rest if k not in pk]
        if unknown or not rest:
            sys.exit(f"unknown packages: {unknown}")
        for k in rest:
            pk[k]["status"] = cmd
        if cmd == "done":
            plan["merged_waves"] += 1
        DATA.write_text(json.dumps(plan, ensure_ascii=False, indent=1) + "\n")
        print(cmd, *rest)
    else:
        print(__doc__)
    return 0


sys.exit(main())
