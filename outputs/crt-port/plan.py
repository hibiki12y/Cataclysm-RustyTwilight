#!/usr/bin/env python3
"""Plan the parallel CRT port. packages.json holds the packages and their status.

plan.py check              validate coverage, dependencies and write sets
plan.py waves              project all remaining waves
plan.py table              print the wave table for todo.md
plan.py args [--lanes N]   print the arguments of the next wave for the workflow
plan.py show ID            print one package in full
plan.py diff ID BASE REF   compare the files changed in a checkout with the package's write set
plan.py done|todo ID...    record merged packages, or reopen them
plan.py start TRACK [--places N]   print the arguments of a track (port-a, port-b, review-a, trunk) for the workflow crt-port-flow
plan.py up                 the arguments of all tracks that do not work, as a JSON list
plan.py progress           how far the port is, how fast, what to expect at the deadline, and how often work was sent back
plan.py startable          the packages that can start now, and what holds back each other one
"""
import collections, functools, graphlib, json, os, pathlib, re, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parent.parent
DATA = HERE / "packages.json"
plan, pk, cfg = {}, {}, {}
SIZE = {"S": 1, "M": 2, "L": 4}
VALUE = {"high": 3, "medium": 1, "low": 0}
writes = lambda p: set(p["exclusive_files"]) | set(p["new_files"])
status = lambda *names: {k for k, p in pk.items() if p["status"] in names}


def load():
    """Read packages.json again. A run of many hours sees corrections of the plan in this way."""
    global plan, pk, cfg
    plan = json.loads(DATA.read_text())
    pk, cfg = plan["packages"], plan["policy"]
    clash.cache_clear()


def save():
    new = DATA.with_suffix(f".{os.getpid()}")
    new.write_text(json.dumps(plan, ensure_ascii=False, indent=1) + "\n")
    new.replace(DATA)  # atomic, because jobs.py and flow.py read it at any time


def gate_name(k):
    """The constant of the package in crates/crt-core/src/world/gates.rs."""
    return k.upper().replace("-", "_")


@functools.lru_cache(None)
def clash(k, o):
    """Why two packages cannot be in work together."""
    p, q = pk[k], pk[o]
    mine, theirs, regions, areas = writes(p), writes(q), p.get("regions", {}), q.get("regions", {})
    uses, others = set(p["seam_files"]), set(q["seam_files"])
    own = mine - set(regions)
    found = [f"{o} must stay apart"] if [k, o] in cfg.get("apart", []) or [o, k] in cfg.get("apart", []) else []
    # A file with regions has no single owner: there only the same function clashes. A name with + is a list with one entry per line.
    found += [f"{o} owns {f}" for f in sorted((own | uses | set(regions)) & (theirs - set(areas)))]
    found += [f"{o} uses {f}" for f in sorted(own & (others | set(areas)) - (theirs - set(areas)))]
    found += [f"{o} changes {name} in {f}" for f in sorted(set(regions) & set(areas))
              for name in sorted(set(regions[f]) & set(areas[f])) if not name.startswith("+")]
    return found


def users_of(ids):
    """How many packages add to each shared file."""
    return collections.Counter(f for k in ids for f in set(pk[k]["seam_files"]))


def conflicts(k, others, users=None):
    """Why package k cannot be in work together with the others: one reason per clash, none when it can."""
    users = users_of(o for o in others if o != k) if users is None else users
    most = lambda f: cfg["hook_users"] if f in cfg.get("hook_files", []) else cfg["seam_users"]
    return [why for o in others if o != k for why in clash(k, o)] + [f"{users[f]} packages use {f}" for f in pk[k]["seam_files"] if users[f] >= most(f)]


load()


def survey(merged, working, stopped=()):
    """{id: reasons} for each package of policy.order that is not in work, by value. Those without a reason can all start together."""
    around, users, found = set(working), users_of(working), {}
    for k in cfg["order"]:
        if k in merged or k in working or k in stopped or pk[k]["status"] != "todo":
            continue
        # A package may start against a merged contract. It merges only after finish_after, so those must at least be on their way.
        why = [f"needs {n}" for n in pk[k]["needs"] if n not in merged]
        why += [f"finishes after {n}" for n in pk[k].get("finish_after", []) if n not in merged and n not in around]
        found[k] = why or conflicts(k, around, users)
        if not found[k]:
            around.add(k)
            users += users_of([k])
    return found


def startable(merged, working, stopped=()):
    return [k for k, why in survey(merged, working, stopped).items() if not why]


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
        wave, load = [], 0
        for k in sorted((k for k in active if set(pk[k]["needs"] + pk[k].get("finish_after", [])) <= done), key=score, reverse=True):
            size = SIZE[pk[k]["size"]]
            if len(wave) >= cfg["wave_packages"] or load + size > cfg["wave_load"] or conflicts(k, wave):
                continue
            wave.append(k)
            load += size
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


def graph_errors():
    before = {k: p["needs"] + p.get("finish_after", []) for k, p in pk.items()}
    order = cfg.get("order", [])
    errors = [f"{k} needs unknown package {n}" for k, names in before.items() for n in names if n not in pk]
    errors += [f"policy.{key} names unknown package {n}" for key, names in
               {"order": order, "apart": sum(cfg.get("apart", []), []), "optional_contracts": cfg.get("optional_contracts", [])}.items()
               for n in names if n not in pk]
    errors += [f"policy.order names {k} {n} times" for k, n in collections.Counter(order).items() if n > 1]
    errors += [f"{k} is a part of {p['part_of']}, which is still a package" for k, p in pk.items() if p.get("part_of") in pk]
    errors += [f"{k} has regions in {f}, which it does not name" for k, p in pk.items()
               for f in p.get("regions", {}) if f not in writes(p) | set(p["seam_files"])]
    # A wrong word would leave the hard packages to the wrong model without a sign.
    errors += [f"policy.flow.opus_build is none or hard, not {word}" for word in [cfg.get("flow", {}).get("opus_build", "none")] if word not in ("none", "hard")]
    errors += ["policy.flow.releases must be false: the wide run cuts no release"] * (cfg.get("flow", {}).get("releases", False) is not False)
    errors += [f"policy.flow.models names the unknown track {kind}" for kind in cfg.get("flow", {}).get("models", {}) if kind not in ("port", "review", "trunk")]
    if errors:
        return errors
    try:
        rank = {k: n for n, k in enumerate(graphlib.TopologicalSorter(before).static_order())}
    except graphlib.CycleError as e:
        return [f"cycle over needs and finish_after: {' -> '.join(e.args[1])}"]

    @functools.lru_cache(None)
    def above(k):
        return frozenset(before[k]).union(*map(above, before[k]))

    # Two packages that change a file one after the other are normal. Two that create the same file do not know of each other.
    makers = collections.defaultdict(list)
    for k in sorted(status("todo", "hold"), key=rank.get):
        for f in set(pk[k]["new_files"]) - set(pk[k].get("regions", {})):
            errors += [f"{o} and {k} both create {f}" for o in makers[f] if o not in above(k)]
            makers[f].append(k)
    return errors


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
    errors += graph_errors()
    if errors:
        print("\n".join(errors))
        return True
    waves, stopped = schedule()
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
        save()
        print(cmd, *rest)
    elif cmd in ("start", "up", "progress", "startable"):
        sys.dont_write_bytecode = True
        import flow  # the state of the wide run
        return flow.main([cmd, *rest])
    else:
        print(__doc__)
    return 0


if __name__ == "__main__":
    sys.exit(main())
