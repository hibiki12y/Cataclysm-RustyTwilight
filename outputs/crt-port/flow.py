#!/usr/bin/env python3
"""The state of the wide port run: which package is where, who works on what, and what comes next. All of it is on disk.

flow.py init --trunk COMMIT [--wave N]     begin a run; crt-port/trunk starts at this commit
flow.py start NAME [--places N] [--force]  a new run of a track (port-a, port-b, .., review-a, .. or trunk): prints the arguments of crt-port-flow
flow.py up                 the arguments of every track without a sign of life for 20 minutes, as a JSON list
flow.py wait RUN PLACE [PLACE...]  wait until there are tasks and reserve them for these places (for the agents)
flow.py task RUN PLACE     the task of this place (for the agents)
flow.py finish TOKEN FILE  take the result of a task and reserve the next one (for the agents)
flow.py status | progress | startable
flow.py landed ID...       packages that came into the trunk by hand
flow.py park ID REASON     take a package out until a decision;  unpark ID puts it back where it was
flow.py add TEXT           a repair by hand, for example after playing the client

Packages: todo > building > review > (fixing > review) > accepted > merged > released, or parked and blocked.
Who holds a task is only in "leases": when a lease goes, its task is free again.
An agent learns its task only after it has started, so each kind of track has its own tasks (KINDS) and its own model:
port builds and repairs, review reads what they built, trunk merges and releases. policy.flow of packages.json is read at every step:
models names the model of a kind of track (none: that of the session), and opus_build "hard" gives the hard packages without a brief to the review tracks.
"""
import collections, contextlib, copy, datetime, fcntl, json, os, pathlib, re, shutil, statistics, string, subprocess, sys, time

sys.dont_write_bytecode = True
import jobs, plan

HERE = pathlib.Path(__file__).resolve().parent
ROOT = pathlib.Path(os.environ.get("CRT_FLOW_ROOT") or plan.cfg["root"])
REPO = pathlib.Path(os.environ.get("CRT_FLOW_REPO") or HERE.parent.parent)
RUN, ROLES = ROOT / "run", HERE / "roles"
TRUNK = "crt-port/trunk"
PLACES = {"port-a": 16, "port-b": 16, "review-a": 16, "trunk": 12}
POLL, CALL, CALLS = 10, 260, 10  # seconds between two looks, seconds of one call, calls until another agent looks
SILENT = 20 * 60                 # a run without a sign of life for so long is dead
WORKING = ("building", "review", "fixing", "accepted")
SERIOUS = ("blocker", "major")
START_PERCENT, START_LOAD = 58.1, 500  # progress after wave 2; load of policy.order
NINETY = round((90 - START_PERCENT) / (100 - START_PERCENT) * START_LOAD)  # points for 90 %
clock = time.time


# --- the state on disk ---

class Refused(Exception):
    """The result of an agent is not complete. The text tells what is missing."""


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    new = path.with_name(f".{path.name}.{os.getpid()}")
    new.write_text(text)
    new.replace(path)


def load():
    try:
        return json.loads((RUN / "state.json").read_text())
    except FileNotFoundError:
        sys.exit("flow.py: no run yet: flow.py init --trunk COMMIT")


@contextlib.contextmanager
def change():
    """The state for one change. Only one process holds it; an exception leaves everything as it was."""
    RUN.mkdir(parents=True, exist_ok=True)
    with open(RUN / "lock", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        s = load()
        before = json.dumps(s, ensure_ascii=False)
        yield s
        after = json.dumps(s, ensure_ascii=False)
        if after != before:
            write(RUN / "state.json", after)
            old = sorted((RUN / "backup").glob("state-*"))
            write(RUN / "backup" / f"state-{time.time_ns()}.json", before)
            for path in old[:-19]:
                path.unlink()


def event(what, **more):
    with open(RUN / "events.jsonl", "a") as log:
        log.write(json.dumps({"at": round(clock()), "what": what} | more, ensure_ascii=False) + "\n")


def seen(name, mark=False):
    """When a run or a token last showed a sign of life. These marks need no lock."""
    path = RUN / "seen" / name
    if mark:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.touch()
        os.utime(path, (clock(), clock()))
    return path.stat().st_mtime if path.exists() else 0


def git(*words, at=None, ok=False):
    p = subprocess.run(["git", "-C", str(at or REPO), *map(str, words)], text=True, capture_output=True)
    if p.returncode and not ok:
        raise Refused(f"git {' '.join(map(str, words))}: {p.stderr.strip()}")
    return None if p.returncode else p.stdout.strip()


def inside(commit, other):
    return git("merge-base", "--is-ancestor", commit, other, ok=True) is not None


limits = lambda: plan.cfg["flow"]
at = lambda key: datetime.datetime.fromisoformat(limits()[key]).timestamp() if limits().get(key) else float("inf")


# --- what is true now ---

entry = lambda k: plan.pk.get(k, {})
size = lambda k: plan.SIZE[entry(k)["size"]] if k in plan.pk else 0
merged = lambda s: plan.status("done") | set(s["landed"]) | in_state(s, "merged", "released")
in_state = lambda s, *names: {k for k, p in s["packages"].items() if p["state"] in names}
held = lambda s, *roles: {k for l in s["leases"].values() if l["role"] in roles for k in l["ids"]}
repairs = lambda ids: {k for k in ids if k.startswith("r-")}
now_open = lambda s: s["release"] and s["release"]["state"] == "checks"


def rank(k):
    """Repairs first, then the order of the plan: by value and by the work that a package unlocks."""
    return -1 if k.startswith("r-") else plan.cfg["order"].index(k) if k in plan.cfg["order"] else len(plan.pk)


def brief(k):
    """The brief of a package, or None: a file that begins with "Deferred:" is none."""
    path = ROOT / "briefs" / f"{k}.md"
    text = path.read_text(errors="replace").lstrip("# *\n") if path.exists() else ""
    return path if text and not text.startswith("Deferred:") else None


def builder(k):
    """The kind of track that builds and repairs a package. The owner can change it at any time: whoever has a task finishes it."""
    hard = limits().get("opus_build") == "hard" and (entry(k).get("risk") == "high" or entry(k).get("size") == "L")
    return "review" if hard and not brief(k) else "port"


def living(s, kind):
    """The names of the tracks of this kind that work."""
    return [n for n, r in s["runs"].items() if r["track"] == kind and clock() - seen(r["run"]) < SILENT]


def build_places(s, name):
    """How many more packages a review track may build. Half of its places stay free, because a build takes an hour and reviews must go on."""
    row = s["runs"][name]
    return max(1, row["places"] // 2) - sum(l["run"] == row["run"] and l["role"] in ("build", "fix") for l in s["leases"].values())


def survey(s):
    working = in_state(s, *WORKING, "waiting")
    return plan.survey(merged(s), working - repairs(working), in_state(s, "parked", "blocked"))


def gpt(name):
    """The answer of the other model: None, "ok" or "problems". "VERDICT: not checked" is no answer."""
    path = ROOT / "gpt/out" / f"{name}.md"
    text = path.read_text(errors="replace").lstrip("# *") if path.exists() else ""
    return None if not text or text.startswith("VERDICT: not checked") else "ok" if text.startswith("VERDICT: ok") else "problems"


def answers():
    path = ROOT / "gpt/out"
    return {name.removesuffix(".md") for name in os.listdir(path)} if path.exists() else set()


def machine():
    """What the computer gives at this moment. Everything that a choice needs from outside the state."""
    cfg, end = jobs.config(), time.time()
    row = jobs.sample(cfg)
    rows = [row]
    with contextlib.suppress(OSError):
        rows += [json.loads(line) for line in (cfg["room"] / "samples.jsonl").read_text().splitlines()[-200:]]
    room = statistics.median(r["available"] + r["own"] for r in rows if end - r["at"] <= 900)
    lim = limits()
    return {"now": clock(), "room": round(room, 1), "width": int(min(max(room - lim["reserve"], lim["width_min"]), lim["width_max"])),
            "waiting": row["waiting"], "running": row["running"], "disk": shutil.disk_usage(ROOT).free / 2**30, "ahead": ahead(), "answers": answers()}


def ahead():
    """{branch: commit} of the branches that the next train takes over: the end of wave 2 and the repairs of releases."""
    names = limits().get("take", []) + git("for-each-ref", "--format=%(refname:short)", "refs/heads/crt-port/release-*").split()
    tips = {n: git("rev-parse", "-q", "--verify", f"refs/heads/{n}", ok=True) for n in names}
    return {n: c for n, c in tips.items() if c and not inside(c, TRUNK)}


def usual_seconds(s):
    """How long a package takes from its start to acceptance."""
    took = [p["accepted"] - p["started"] for p in s["packages"].values() if p.get("accepted") and p.get("started")][-20:]
    return statistics.median(took) if len(took) >= 3 else 3 * 3600


def late(s, m):
    """A package that starts now would miss the last train."""
    return m["now"] >= at("last_start") or m["now"] + usual_seconds(s) > at("last_train")


def may_start(s, m, kept=0):
    """Why no new package may start now, or "". kept: building lanes that another track is about to take."""
    active = len(in_state(s, "building", "fixing")) + kept
    return (f"{active} packages are being built, {m['width']} fit" if active >= m["width"] else
            f"{m['waiting']} commands wait for the pool" if m["waiting"] >= max(6, m["width"] / 2) else
            f"only {m['disk']:.0f} GiB of disk are free" if m["disk"] < limits()["disk_new"] else
            "a new package would not end before the last train" if late(s, m) else "")


# --- the choice of the next task. Each function returns the lease or None ---

def package_task(s, role, k, **more):
    p = s["packages"][k]
    return {"role": role, "ids": [k], "lane": str(ROOT / "lanes" / k), "branch": p["branch"], "base": p["base"]} | more


def aside(s, role, k):
    """A checkout of its own, because the package may be merged and its lane removed in the meantime."""
    return package_task(s, role, k, lane=str(ROOT / "lanes" / f"{k}-{role}"), branch="", base=s["packages"][k]["commit"], compare=s["packages"][k]["base"])


def next_of(s, state, role, kind=None):
    """The first package in this state without an agent; with a kind of track only one that this kind builds."""
    ready = sorted(in_state(s, state) - held(s, "build", "review", "fix", "train"), key=rank)
    return next((package_task(s, role, k) for k in ready if not kind or builder(k) == kind), None)


def take_review(s, m):
    return next_of(s, "review", "review")


def take_fix(s, m, kind="port"):
    return next_of(s, "fixing", "fix", kind) if m["disk"] >= limits()["disk_stop"] else None


def take_confirm(s, m):
    """Findings of the other model that no review has read. They never wait for a place of a review."""
    for k in sorted(in_state(s, "accepted", "merged", "released") - held(s, "confirm"), key=rank):
        p = s["packages"][k]
        if not p.get("gpt") and f"diff-{k}" in m["answers"] and (verdict := gpt(f"diff-{k}")):
            if verdict == "problems":
                return aside(s, "confirm", k)
            p["gpt"] = "ok"


def take_capture(s, m):
    """Up to 6 BN captures for one agent. One at a time, because all use the one BN build. It needs no trunk."""
    if held(s, "capture") or m["disk"] < limits()["disk_stop"] or late(s, m):
        return None
    left = [k for k in plan.cfg["order"] if entry(k)["native_capture"] == "new" and k not in s["captures"] and k not in merged(s)]
    ready = [k for k, why in survey(s).items() if not why]
    ids = sorted(left, key=lambda k: (k not in ready, rank(k)))[:6]
    return {"role": "capture", "ids": ids, "lane": "", "branch": "", "base": s["trunk"]} if ids else None


def take_build(s, m, kind="port"):
    if m["disk"] < limits()["disk_stop"]:
        return None
    lost = next_of(s, "building", "build", kind)  # an earlier agent did not finish it
    if lost or may_start(s, m):
        return lost
    settling = held(s, "settle")
    # A package whose BN values are not measured yet comes later, but it does not wait when nothing else is left.
    ready = sorted((k for k, why in survey(s).items() if not why and k not in settling), key=lambda k: entry(k)["native_capture"] == "new" and k not in s["captures"])
    k = next((k for k in ready if builder(k) == kind), None)
    if k and kind == "port":
        # A place that ends a build takes the next one at once, so the review tracks would never see a free lane. Leave them those that come before k.
        before = sum(builder(o) != kind for o in ready[:ready.index(k)])
        if before and may_start(s, m, min(before, sum(max(0, build_places(s, n)) for n in living(s, "review")))):
            return None
    if k:
        s["packages"][k] = {"state": "building", "branch": f"crt-port/p/{k}", "base": s["trunk"], "round": 0, "tries": 0, "started": m["now"]}
        event("started", id=k, brief=bool(brief(k)))
        return package_task(s, "build", k)


def take_hard(s, m):
    """What the owner took from the port tracks (opus_build)."""
    return take_fix(s, m, "review") or take_build(s, m, "review")


def take_settle(s, m):
    """Correct the brief of a package that starts soon. Needs no build."""
    if late(s, m):
        return None
    gone = {*s["settled"], *s["packages"], *held(s, "settle"), *merged(s)}
    k = next((k for k in plan.cfg["order"] if k not in gone and f"brief-{k}" in m["answers"] and gpt(f"brief-{k}") == "problems"), None)
    return {"role": "settle", "ids": [k], "lane": "", "branch": "", "base": s["trunk"]} if k else None


def take_second(s, m):
    which = limits().get("second_review")
    for k in sorted(in_state(s, "review", "accepted", "merged") - held(s, "second") - repairs(s["packages"]), key=rank):
        if not s["packages"][k].get("second") and (which == "all" or entry(k)["risk"] == which):
            return aside(s, "second", k)


def cut_due(s, m):
    """A release takes the packages merged since the last one: when there are enough of them, or once at the last hour for a cut."""
    ids = sorted(k for k in in_state(s, "merged") if not s["packages"][k].get("release") and not k.startswith("r-"))
    if not ids or s["release"] or s["last_cut"] or (m["now"] < at("last_cut") and len(ids) < limits()["release_min"]):
        return None
    # The release would take the broken package: wait for its repair. At the last hour it is cut anyway and lists the repair as open.
    if m["now"] < at("last_cut") and any(p["state"] in WORKING and set(p.get("of", ())) & set(ids) for p in s["packages"].values()):
        return None
    n = s["wave"]
    return {"release": n, "version": f"0.{207 + n}.0", "branch": f"crt-port/release-{n}", "gates": [plan.gate_name(k) for k in ids], "ids": ids}


def passengers(s, most):
    """Accepted packages for one train. Built up one by one: a package waits for those before it, so the first ones could stop it for ever."""
    ready, chosen, done = sorted(in_state(s, "accepted"), key=rank), [], merged(s)
    while len(chosen) < most:
        k = next((k for k in ready if k not in chosen and set(entry(k).get("finish_after", [])) <= done | set(chosen)), None)
        if not k:
            break
        chosen.append(k)
    return chosen


def offered(s, m):
    """The branches that a train takes over now. One that a train refused comes again only when it or the trunk has changed."""
    return {b: c for b, c in m["ahead"].items() if s.get("refused", {}).get(b) != [c, s["trunk"]]}


def take_train(s, m):
    lim = limits()
    if any(l["role"] == "train" for l in s["leases"].values()) or m["disk"] < lim["disk_stop"] or m["now"] >= at("last_train"):
        return None
    ids, cut = passengers(s, 4 if s["red"] >= 2 else lim["train_max"]), cut_due(s, m)
    waited = m["now"] - min([s["packages"][k]["accepted"] for k in ids], default=m["now"])
    idle = not in_state(s, *WORKING[:3])  # also without an agent: a review may have to wait for a place of another track
    old = m["now"] - s["trained"] >= 60 * lim["train_wait_min"]
    last = m["now"] + 60 * lim["train_wait_min"] >= at("last_train")  # after the usual wait no train may start
    take = offered(s, m)
    if not (cut or len(ids) >= lim["train_min"] or ids and (idle or last or waited >= 60 * lim["train_wait_min"]) or take and (idle or old)):
        return None
    return {"role": "train", "ids": ids, "lane": str(ROOT / "trunk"), "branch": f"{TRUNK}-next", "base": s["trunk"], "take": take} | ({"cut": cut} if cut else {})


def take_task(s, m):
    """Checks, play and documents."""
    for name, t in s["tasks"].items():
        if "result" not in t and name not in held(s, "check", "play", "docs"):
            return {"role": t["role"], "ids": [name], "lane": str(ROOT / "lanes" / name), "branch": t.get("branch", ""), "base": t["commit"]}


# What each kind of track does. The trunk helps with the short tasks of the reviews, so they go on when a review track dies.
KINDS = {"port": (take_fix, take_capture, take_build), "review": (take_review, take_confirm, take_hard, take_settle, take_second),
         "trunk": (take_train, take_task, take_review, take_confirm, take_settle, take_second)}


def wake(s):
    """Unparked packages go on when no package in work is in their way: another one may have started while they were parked."""
    for k in sorted(in_state(s, "waiting"), key=rank):
        working = in_state(s, *WORKING)
        if k not in plan.pk or not plan.conflicts(k, working - repairs(working)):
            p = s["packages"][k]
            p["state"] = p.pop("was")


def choose(s, m, run, place):
    """Take the next task for this place, or None."""
    wake(s)
    name = run.rsplit(".", 1)[0]
    track = s["runs"][name]
    kinds = KINDS[track["track"]]
    if track["track"] == "trunk":
        # One place always stays free for the train, so that accepted packages never wait for an agent.
        busy = sum(l["run"] == run and l["role"] != "train" for l in s["leases"].values())
        kinds = kinds if busy < max(1, track["places"] - 1) else (take_train,)
    elif track["track"] == "review" and build_places(s, name) < 1:
        kinds = [kind for kind in kinds if kind != take_hard]
    for kind in kinds:
        if lease := kind(s, m):
            s["count"] += 1
            token = f"{run}.{place}.{s['count']}"
            lease |= {"token": token, "run": run, "place": place, "at": m["now"], "given": m["now"], "tries": 1}
            s["leases"][token] = lease
            return lease


def unserved(s, m):
    """{task: kind of track} for the tasks that wait although no living track takes them."""
    served, found = {kind for name in KINDS if living(s, name) for kind in KINDS[name]}, {}
    with muted():
        for name, kinds in KINDS.items():
            for kind in () if living(s, name) else kinds:
                if kind not in served and (lease := kind(copy.deepcopy(s), m)):
                    found.setdefault(name_of(lease), name)
    return found


@contextlib.contextmanager
def muted():
    global event
    real, event = event, lambda *_, **__: None
    try:
        yield
    finally:
        event = real


def over(s, m):
    """Nothing is in work, and nothing can come any more."""
    if m["now"] >= at("last_train") and not s["leases"] and not s["release"]:
        return True
    # An accepted package can wait for one that is parked. It stays for the next run.
    if s["leases"] or in_state(s, *WORKING[:3]) or passengers(s, 1) or s["release"] or any("result" not in t for t in s["tasks"].values()):
        return False
    # A port track must not end while a check of another track can still send work back to it.
    if cut_due(s, m) or offered(s, m) or take_confirm(s, m) or take_second(s, m):
        return False
    if late(s, m):
        return True
    outside = plan.status("todo") - set(plan.cfg["order"]) - merged(s)  # still on their way from wave 2
    return not any(not why or any(w.removeprefix("needs ") in outside for w in why) for why in survey(s).values())


# --- leases ---

def name_of(l):
    ids = l["ids"]
    return f"{l['role']}:" + (f"{len(ids)} packages" if l["role"] == "train" else ids[0] + f" +{len(ids) - 1}" * (len(ids) > 1))


holds = lambda s, run, place: next((l for l in s["leases"].values() if (l["run"], l["place"]) == (run, place)), None)

def lease(token):
    """The task that the token stands for; marks it as alive. SystemExit when the token is not valid any more.

    {token, run, place, role, ids: [..],
     lane:   absolute path of the checkout (ROOT/lanes/ID, ROOT/trunk for a train); "" for settle and capture,
     branch: branch to create or use there; "" means: detached at base,
     base:   commit from which the branch starts, and against which a review compares,
     compare: only for second and confirm, which stand on the commit under review (base): what they compare it with,
     take:   only for a train: {branch: commit} to merge first,
     cut:    only for a train that must first cut a release: {release: 3, version: "0.210.0", branch: "crt-port/release-3",
             ids, gates: ["SM_DIET", ..] constants of gates.rs that belong to the release}}
    """
    found = load()["leases"].get(token)
    if not found:
        sys.exit("stop, your task has another owner. Change nothing more, and return state wait, next \"\", more 0.")
    seen(token, mark=True)
    seen(found["run"], mark=True)
    return found


def stop_commands(token):
    import lane
    with contextlib.redirect_stdout(None):
        for spec in (RUN / "work").glob("*/spec.json"):
            if read(spec).get("token") == token:
                lane.stop(spec.parent)


def drop_lease(s, token):
    """The agent is gone: its task is free again, and the next agent is told that somebody worked on it."""
    l = s["leases"].pop(token)
    s["lost"] = sorted({*s["lost"], name_of(l)})
    stop_commands(token)


def give_up(s, l):
    """Three agents died with this task. Another try would cost the same again."""
    event("gave up", role=l["role"], ids=l["ids"])
    drop_lease(s, l["token"])
    k = l["ids"][0] if l["ids"] else ""
    if l["role"] in ("build", "fix", "review"):
        park(s, k, f"{limits()['tries']} agents died in {l['role']}")
    elif l["role"] == "train":
        s["red"] += 1
    elif l["role"] == "settle":
        s["settled"].append(k)
    elif l["role"] == "capture":
        s["captures"] |= {k: {"passed": False, "path": "", "measured": "the capture agents died"} for k in l["ids"]}
    elif l["role"] in ("second", "confirm"):
        s["packages"][k]["second" if l["role"] == "second" else "gpt"] = "failed"
    else:
        s["tasks"][k]["result"] = {"passed": False, "not_run": [f"{k}: three agents died"], "failures": []}
        advance_release(s)


def expire(s):
    """Free the tasks of agents that show no sign of life."""
    for token, l in list(s["leases"].items()):
        if clock() - max(l["given"], seen(token)) > 60 * limits()["lease_min"]:
            event("silent", token=token, role=l["role"], ids=l["ids"])
            drop_lease(s, token)


def evict():
    """Give disk back: the build output of lanes that nobody uses, the oldest first."""
    import lane
    used = {pathlib.Path(l["lane"]).name for l in load()["leases"].values() if l["lane"]}
    lanes = [p.with_suffix("") for p in sorted((ROOT / "lanes").glob("*.target"), key=lambda p: p.stat().st_mtime)]
    for path in lanes:
        if shutil.disk_usage(ROOT).free / 2**30 >= limits()["disk_evict"]:
            break
        if path.name not in used and lane.evict(path):
            event("evicted", lane=path.name)


# --- results ---

COMMON_FIELDS = {"status": str, "summary": str, "commit": str}
BUILT = {"acceptance": ["criterion", "met", "evidence"], "tests": str, "unplanned_files": list, "deviations": list, "left_out": list,
         "brief_findings": ["finding", "right", "why"]}
PROBLEM = ["severity", "where", "problem", "evidence"]
FIELDS = {
    "build": BUILT, "fix": BUILT, "review": {"accept": bool, "problems": PROBLEM, "gpt": str}, "second": {"accept": bool, "problems": PROBLEM, "gpt": str},
    "confirm": {"confirmed": PROBLEM, "refuted": ["finding", "evidence"]}, "train": {"merged": list, "rejected": ["id", "reason"], "conflicts": list},
    "check": {"passed": bool, "not_run": list, "failures": ["severity", "what", "evidence", "package"]},
    "capture": {"captures": ["package", "passed", "path", "measured"]}, "settle": {"changed": list, "open": list}, "docs": {"text_ko": str}}
FIELDS["play"] = FIELDS["check"]


def need(ok, text):
    if not ok:
        raise Refused(text)


def validate(role, r):
    need(isinstance(r, dict), "the result must be one JSON object")
    for name, kind in (COMMON_FIELDS | FIELDS[role]).items():
        need(name in r, f"the field {name} is missing")
        plain = kind if isinstance(kind, type) else list
        need(isinstance(r[name], plain), f"{name} must be {plain.__name__}")
        for row in r[name] if isinstance(kind, list) else []:
            need(isinstance(row, dict) and set(kind) <= set(row), f"each entry of {name} needs {', '.join(kind)}")
            need(row.get("severity", "minor") in (*SERIOUS, "minor"), f"{name}: severity is blocker, major or minor")
    need(r["status"] in ("complete", "partial", "blocked"), "status is complete, partial or blocked")


serious = lambda rows: [r for r in rows if r["severity"] in SERIOUS]


def park(s, k, why, state="parked"):
    p = s["packages"].setdefault(k, {"state": "todo"})
    if p["state"] not in ("parked", "blocked", "waiting"):
        p["was"] = p["state"]
    p |= {"state": state, "reason": why}
    event(state, id=k, why=why)
    if of_release(s, p):
        advance_release(s)  # it may be the last one that the release waited for


def of_release(s, p):
    """Whether this is a repair of the release that is being checked now. A repair that was parked can come back during a later one."""
    return bool(now_open(s)) and p.get("onto") == s["release"]["n"]


def add_repair(s, title, problems, release=None, of=()):
    """A repair is a small package without load. It starts from the release that is being checked, or from the trunk."""
    n = 1 + len(repairs(s["packages"]))
    branch = s["release"]["branch"] if release else TRUNK
    k = f"r-{n:02}"
    s["packages"][k] = {"state": "fixing", "branch": f"crt-port/p/{k}", "base": git("rev-parse", branch), "round": 0, "tries": 0, "started": clock(),
                        "title": title, "findings": problems, "onto": release,
                        "of": list(of), "problem": problems[0]["problem"]}
    event("repair", id=k, title=title)
    return k


def found(s, k, problems, source, of=()):
    """Problems of a package that come from outside its review: confirmed GPT findings, second reviews, play."""
    s["minor"] += [{"package": k, "source": source} | r for r in problems if r["severity"] == "minor"]
    bad = [{"source": source} | r for r in serious(problems)]
    p = s["packages"].get(k)
    if not bad:
        return
    if p and p["state"] in ("building", "review", "fixing"):
        p.setdefault("pending", []).extend(bad)
    elif p and p["state"] == "accepted" and k not in held(s, "train"):
        p |= {"state": "fixing", "findings": bad}
    else:
        checked = now_open(s) and k in s["release"]["ids"]
        add_repair(s, f"{k}: {source}", bad, s["release"]["n"] if checked else None, of or [k])


def after_build(s, l, r):
    k, p = l["ids"][0], s["packages"][l["ids"][0]]
    if r["status"] != "complete":
        p["tries"] += 1
        p["report"] = r
        if r["status"] == "blocked":
            park(s, k, r["summary"], "blocked")
        elif p["tries"] >= limits()["tries"]:
            park(s, k, f"not finished after {p['tries']} agents: {r['summary']}")
        return
    lane, onto = l["lane"], s["release"]["branch"] if of_release(s, p) else TRUNK
    need(not git("status", "--porcelain", at=lane), f"{lane} has uncommitted changes: commit or remove them")
    head = git("rev-parse", "HEAD", at=lane)
    need(git("rev-parse", "-q", "--verify", f"refs/heads/{p['branch']}", ok=True) == head, f"the commits must be on the branch {p['branch']}")
    base = git("merge-base", onto, head)
    need(head != base, f"{p['branch']} has no commit of its own")
    ready = read(RUN / "ready" / f"{k}.json")
    need(ready.get("commit") == head and ready.get("passed"), f"there is no green \"ready\" for {head[:10]}: run the lane command ready with the tests that the change can affect")
    unmet = [a["criterion"] for a in r["acceptance"] if not a["met"]]
    need(not unmet, f"status complete needs every criterion met; use partial or blocked. Not met: {unmet}")
    p |= {"commit": head, "base": base, "tries": 0, "report": r, "files": git("diff", "--name-only", f"{base}..{head}").split()}
    if p.get("pending"):  # they came while the agent worked
        p |= {"state": "fixing", "findings": p.pop("pending")}
        return
    p["state"] = "review"
    if l["role"] == "build":
        ask_gpt(k, p)


def ask_gpt(k, p):
    write(ROOT / "gpt/in" / f"diff-{k}.md", f"""You check one finished package of CRT, a Rust rewrite of Cataclysm: Bright Nights. Another AI model wrote it. Do not trust it. You can only read.
Package: key "{k}" in packages of {HERE}/packages.json (acceptance, bn_sources, saved_state, review_notes). Brief: {ROOT}/briefs/{k}.md. BN source: {REPO}/src and {REPO}/data.
The change: git -C {REPO} diff {p['base']} {p['commit']} ; a whole file: git -C {REPO} show {p['commit']}:PATH
Compare the change with the BN code. Look for: behaviour that differs from BN without being declared, rules that are active in campaigns of earlier releases (a new rule must ask in_wave(gates::{plan.gate_name(k)})), state that is lost or accepted without checks on restore, panics or overflow on imported values, acceptance criteria without a real test, tests that would pass without the change.
Differences that the author declares: {json.dumps(p['report']['deviations'], ensure_ascii=False)}
Answer in Markdown. Begin with one line: VERDICT: ok, or VERDICT: N problems. Then for each problem: severity (blocker, major, minor), what is wrong, the proof with file and line, and the correction. No praise, no summary, nothing that you did not verify in the source.
""")


def after_review(s, l, r):
    k, p = l["ids"][0], s["packages"][l["ids"][0]]
    need(r["status"] == "complete", "a review must be complete. If something stops you, say it in problems")
    bad = serious(r["problems"])
    need(r["accept"] == (not bad), "accept is false exactly when there is a blocker or a major problem")
    if r["gpt"] == "read" and gpt(f"diff-{k}"):
        p["gpt"] = "read"
    p["round"] += 1
    rest = [q for q in r["problems"] if q not in bad]
    bad += p.pop("pending", [])
    if bad:
        p |= {"state": "fixing", "findings": bad + rest}
        if p["round"] >= limits()["rounds"]:
            park(s, k, f"not accepted after {p['round']} reviews: {bad[0]['problem']}")
        return
    s["minor"] += [{"package": k, "source": "review"} | q for q in rest]
    p |= {"state": "accepted", "accepted": clock()}
    event("accepted", id=k, round=p["round"])
    if of_release(s, p):
        merge_repair(s, k, p)


def merge_repair(s, k, p):
    """Bring an accepted repair onto the release branch. The checks that failed run again afterwards."""
    rel = s["release"]
    tip = git("rev-parse", rel["branch"])
    tree = git("merge-tree", "--write-tree", tip, p["commit"], ok=True)
    if not tree:
        p |= {"state": "fixing", "findings": [{"severity": "blocker", "where": rel["branch"], "problem": f"The repair conflicts with {rel['branch']}: merge that branch into yours and test again.", "evidence": "git merge-tree"}]}
        return
    new = git("commit-tree", tree.splitlines()[0], "-p", tip, "-p", p["commit"], "-m", f"merge: repair {k} into release {rel['n']}")
    git("update-ref", f"refs/heads/{rel['branch']}", new, tip)
    p |= {"state": "merged", "merged": clock(), "release": rel["n"]}
    advance_release(s)


def after_second(s, l, r):
    k = l["ids"][0]
    remove_lane(l)
    s["packages"][k]["second"] = "done"
    found(s, k, r["problems"], "second review")


def after_confirm(s, l, r):
    k = l["ids"][0]
    remove_lane(l)
    s["packages"][k]["gpt"] = "confirmed" if r["confirmed"] else "refuted"
    found(s, k, r["confirmed"], "GPT finding, confirmed")


def after_train(s, l, r):
    import lane
    done, out = r["merged"], {x["id"]: x["reason"] for x in r["rejected"]}
    need(set(done) <= set(l["ids"]), f"merged names packages that are not in this train: {sorted(set(done) - set(l['ids']))}")
    need(not set(done) & set(out), "a package is either merged or rejected")
    commit, old = r["commit"], git("rev-parse", TRUNK)
    if r["status"] == "complete":
        need(set(l["ids"]) == set(done) | set(out) - set(l["take"]), f"say for each package whether it is merged or rejected: {sorted(set(l['ids']) - set(done) - set(out))}")
        commit = git("rev-parse", "--verify", f"{commit}^{{commit}}")
        moved = commit != l["base"]  # else every package was rejected
        need(not moved or read(RUN / "verify" / f"{commit}.json").get("passed"), f"there is no green verify for {commit[:10]}")
        need(inside(l["base"], commit), f"{commit[:10]} does not contain the trunk")
        for name, tip in [(k, s["packages"][k]["commit"]) for k in done] + [(b, c) for b, c in l["take"].items() if b not in out]:
            need(inside(tip, commit), f"{name} is not in {commit[:10]}: merge it or name it under rejected")
        have = merged(s) | set(done)
        early = [k for k in done if not set(entry(k).get("finish_after", [])) <= have]
        need(not early, f"{early} may merge only after the packages in their finish_after: reject them too")
        for k in done:
            p = s["packages"][k]
            tip = git("rev-parse", "-q", "--verify", f"refs/heads/{p['branch']}", ok=True)
            late = tip and tip != p["commit"] and set(git("rev-list", tip, "--not", p["commit"], l["base"]).split()) & set(git("rev-list", commit, "--not", l["base"]).split())
            need(not late, f"{commit[:10]} holds commits of {p['branch']} that no review has read: merge the accepted commit {p['commit']}, not the branch")
        need(old in (l["base"], commit), f"{TRUNK} moved to {old[:10]} without this train")
        if moved:
            lane.make_seed(commit)
            git("update-ref", f"refs/heads/{TRUNK}", commit, old)
        s["trunk"], s["trained"], s["red"] = commit, clock(), 0 if moved else s["red"] + 1
        s["landed"] += sorted(landed(l["base"], commit) - merged(s))
        for k in done:
            s["packages"][k] |= {"state": "merged", "merged": clock()}
            event("merged", id=k, load=size(k), commit=commit)
        if l.get("cut"):
            open_release(s, l["cut"], commit)
        screens = [k for k in done if any(f.startswith("crates/crt/src/") for f in s["packages"][k]["files"])]
        for i in range(0, len(screens), 3):
            add_task(s, "play", f"play-{s['count']}-{i // 3 + 1}", commit=commit, packages=screens[i:i + 3])
        clear_lanes(s, lane)
    else:
        need(not done, "a train that is not complete merges nothing: name the packages under rejected, or leave them for the next train")
        s["red"] += 1
        s["trained"] = clock()
    for b in set(out) & set(l["take"]):
        s.setdefault("refused", {})[b] = [l["take"][b], s["trunk"]]
        event("refused", branch=b, why=out[b])
    for k in set(out) & set(l["ids"]):
        s["packages"][k] |= {"state": "fixing", "findings": [{"severity": "blocker", "where": "train", "evidence": f"result of {l['token']}",
                             "problem": f"The package did not fit into the trunk. Merge {TRUNK} into its branch first, then repair this: {out[k]}"}]}
        event("rejected", id=k, why=out[k])


def landed(old, new):
    """Packages of wave 2 by the subjects of its merge commits."""
    names = re.findall(r"^merge: (\S+) into port wave", git("log", "--merges", "--format=%s", f"{old}..{new}"), re.M)
    return {k for k in names if k in plan.pk and k not in plan.cfg["order"]}


def clear_lanes(s, lane):
    """Remove the checkouts that are merged and that nobody uses."""
    used = {pathlib.Path(l["lane"]).name for l in s["leases"].values() if l["lane"]} | {k for k, p in s["packages"].items() if p["state"] not in ("merged", "released")}
    for path in (ROOT / "lanes").glob("*/.git"):
        if path.parent.name not in used and (why := lane.drop(path.parent)):
            event("lane stays", id=path.parent.name, why=why)


def add_task(s, role, name, **more):
    s["tasks"][name] = {"role": role} | more


def remove_lane(l):
    """The checkout of a task that writes nothing."""
    import lane
    stop_commands(l["token"])
    if why := lane.drop(pathlib.Path(l["lane"])):
        event("lane stays", id=pathlib.Path(l["lane"]).name, why=why)


def after_task(s, l, r):
    name = l["ids"][0]
    t = s["tasks"][name]
    if l["role"] != "docs":
        need(r["passed"] == (not serious(r["failures"])), "passed is false exactly when there is a blocker or major failure. A step that could not run belongs under not_run")
    t["result"] = r
    if l["role"] == "docs":
        need(not git("status", "--porcelain", at=l["lane"]), f"{l['lane']} has uncommitted changes")
        rel = s["release"]
        rel |= {"state": "ready", "commit": git("rev-parse", rel["branch"]), "text_ko": r["text_ko"]}
        for k in in_state(s, "merged"):
            if s["packages"][k].get("release") == rel["n"]:
                s["packages"][k]["state"] = "released"
        s["releases"].append(rel)
        s["release"] = None
        remove_lane(l)
        event("release ready", n=rel["n"], commit=rel["commit"], open=len(rel["open"]))
        return
    remove_lane(l)
    rows = [{"severity": x["severity"], "where": name, "problem": x["what"], "evidence": x["evidence"], "package": x["package"]} for x in r["failures"]]
    if t.get("release"):
        s["minor"] += [{"source": name} | x for x in rows if x["severity"] == "minor"]
        if serious(rows):
            # After the last repetition the trunk still gets the repair, but the release goes out with an open point.
            last = s["release"]["round"] >= 2
            add_repair(s, f"failures of {name}", serious(rows), None if last else t["release"])
        advance_release(s)
    else:
        for k in sorted({x["package"] for x in rows}):
            found(s, k, [x for x in rows if x["package"] == k], name, [k] if k in s["packages"] else t.get("packages", ()))
        advance_release(s)  # it waits for the play of its packages


def open_release(s, cut, commit):
    tip = git("rev-parse", "-q", "--verify", f"refs/heads/{cut['branch']}", ok=True)
    if not tip or not inside(tip, commit):
        event("no cut", release=cut["release"])
        return
    s["release"] = {"n": cut["release"], "version": cut["version"], "branch": cut["branch"], "ids": cut["ids"], "base": s["cut_from"], "round": 0, "state": "checks", "open": []}
    s["cut_from"], s["last_cut"], s["wave"] = tip, clock() >= at("last_cut"), cut["release"] + 1
    for k in cut["ids"]:
        s["packages"][k]["release"] = cut["release"]
    add_checks(s, ["tests", "saves", "diff-1", "diff-2", "diff-3", "diff-4"])
    event("cut", release=cut["release"], commit=tip, ids=cut["ids"])


def add_checks(s, parts):
    rel = s["release"]
    for part in parts:
        role = "play" if part == "play" else "docs" if part == "docs" else "check"
        ids = [k for k, p in s["packages"].items() if part == "play" and p.get("onto") == rel["n"] and any(f.startswith("crates/crt/src/") for f in p.get("files", []))]
        add_task(s, role, f"release-{rel['n']}-{part}" + (f"-again-{rel['round']}" if rel["round"] and role != "docs" else ""), part=part, release=rel["n"], round=rel["round"],
                 commit=git("rev-parse", rel["branch"]), packages=ids or rel["ids"], **({"branch": rel["branch"]} if role == "docs" else {}))


def plays(s, ids):
    """The play tasks of trains that played one of these packages, by name."""
    return {n: t for n, t in s["tasks"].items() if t["role"] == "play" and not t.get("release") and set(t["packages"]) & set(ids)}


def advance_release(s):
    """When all checks of a round, their repairs and the play of its packages are over: repeat what failed, at most twice, then write the documents."""
    rel = s["release"]
    if not now_open(s):
        return
    every = [t for t in s["tasks"].values() if t.get("release") == rel["n"]]
    checks = [t for t in every if t["round"] == rel["round"]]
    played = plays(s, rel["ids"]).values()
    fixes = {k: p for k, p in s["packages"].items() if p.get("onto") == rel["n"]}
    if any("result" not in t for t in [*checks, *played]) or any(p["state"] in WORKING for p in fixes.values()):
        return
    failed = [t["part"] for t in checks if not t["result"]["passed"]]
    new = [p for p in fixes.values() if p["state"] == "merged" and not p.get("checked")]
    for p in new:
        p["checked"] = True
    if new and "tests" not in failed:
        failed.append("tests")  # the commit is another one now
    if "play" not in failed and any(f.startswith("crates/crt/src/") for p in new for f in p["files"]):
        failed.append("play")
    if failed and rel["round"] < 2:
        rel["round"] += 1
        add_checks(s, failed)
        return
    # What a part said last counts: a later round repeats only what failed.
    last = [t["result"] for t in {t["part"]: t for t in sorted(every, key=lambda t: t["round"])}.values()]
    rel["open"] = [x for r in last for x in serious(r["failures"])]
    for k, p in s["packages"].items():
        if p.get("onto") == rel["n"]:
            missing = p["state"] != "merged"
        else:  # a repair of one of its packages that went to the trunk
            missing = bool(set(p.get("of", ())) & set(rel["ids"])) and not (p.get("commit") and p["state"] in ("merged", "released") and inside(p["commit"], rel["branch"]))
        if missing:
            rel["open"].append({"severity": "major", "what": f"repair {k} is {p['state']} and not in this release: {p.get('reason') if p['state'] in ('parked', 'blocked') else p.get('problem', '')}"})
    rel["open"] += [{"severity": "major", "what": f"not run: {x}"} for r in [*last, *(t["result"] for t in played)] for x in r["not_run"]]
    rel["state"] = "docs"
    add_checks(s, ["docs"])


def after_capture(s, l, r):
    given = {c["package"]: c for c in r["captures"]}
    need(set(given) == set(l["ids"]), f"captures needs one entry for each of {l['ids']}; use passed false and say why in measured")
    s["captures"] |= given


def after_settle(s, l, r):
    s["settled"].append(l["ids"][0])


AFTER = {"build": after_build, "fix": after_build, "review": after_review, "second": after_second, "confirm": after_confirm, "train": after_train,
         "check": after_task, "play": after_task, "docs": after_task, "capture": after_capture, "settle": after_settle}


# --- what an agent sees ---

def read(path):
    try:
        return json.loads(path.read_text())
    except (OSError, ValueError):
        return {}


def role_file(s, l):
    part = s["tasks"][l["ids"][0]]["part"].split("-")[0] if l["role"] == "check" else ""
    return ROLES / (f"check-{part}.md" if part else f"{l['role']}.md")


def variables(s, l, again):
    k = l["ids"][0] if l["ids"] else ""
    p, t, rel, e = s["packages"].get(k, {}), s["tasks"].get(k, {}), s["release"] or {}, entry(k)
    show = lambda data: json.dumps(data, ensure_ascii=False, indent=1)
    me = str(HERE / "flow.py")
    asked = "brief" if l["role"] in ("build", "settle") else "diff"
    ids = t.get("packages") or l["ids"]
    reports = {i: {f: s["packages"][i]["report"].get(f) for f in ("summary", "deviations", "left_out", "tests", "unplanned_files")}
               for i in ids if s["packages"].get(i, {}).get("report")}
    capture = s["captures"].get(k)
    need_capture = {i: entry(i).get("capture_note") for i in ids} if l["role"] == "capture" else None
    findings = {"train": {"first merge these": l.get("take"), "first cut this release": l.get("cut"), "merge these commits": {i: s["packages"].get(i, {}).get("commit") for i in l["ids"]}} if l["role"] == "train" else "",
                "docs": {"open points": rel.get("open"), "not checked by GPT": unchecked(s), "merged after the cut, not release-checked": sorted(in_state(s, "merged") - set(rel.get("ids", []))), "not played, because they change no file of the client": sorted(set(rel.get("ids", [])) - {k for x in plays(s, rel.get("ids", [])).values() for k in x["packages"]}), "minor findings": s["minor"], "checks": {n: x.get("result") for n, x in s["tasks"].items() if x.get("release") == rel.get("n")}}}
    said = "An earlier agent was cut off in this task. Continue from its last commit and from the files in the checkout; a command may still run (more).\n" if again else ""
    if l["role"] in ("fix", "review", "second", "confirm", "build") and p.get("report"):
        said += f"Report of the author: {show(p['report'])}"
    elif len(reports) and l["role"] not in ("build", "fix"):
        said += f"Reports of the packages: {show(reports)}"
    return {
        "id": k, "ids": " ".join(ids), "title": p.get("title") or e.get("title") or t.get("part", ""), "role": l["role"], "attempt": str(l["tries"]), "token": l["token"], "lane": l["lane"],
        "x": f"python3 -B {HERE / 'lane.py'} {l['token']}", "result": str(RUN / "results" / f"{l['token']}.json"),
        "finish": f"python3 -B {me} finish {l['token']} {RUN / 'results' / l['token']}.json",
        "brief": str(brief(k) or (ROOT / "briefs" / f"{k}.md" if l["role"] == "settle" else "there is no brief: read the BN source yourself")), "gpt": str(ROOT / "gpt/out" / f"{asked}-{k}.md"),
        "package": show({i: entry(i) for i in ids if entry(i)}),
        # For a train or a capture, p is only the first of its packages: its old findings must not take the place of the task.
        "findings": show(findings.get(l["role"]) if l["role"] in ("train", "docs") else need_capture if l["role"] == "capture" else p.get("findings") or []), "previous": said or "nothing",
        "measured": show(capture) if capture else "a BN capture is planned but not measured yet: work from the BN source and say so under left_out" if e.get("native_capture") == "new" else "no new BN capture is planned",
        "base": l.get("compare") or (rel.get("base") if t.get("release") else None) or l["base"], "branch": l["branch"] or l["base"], "gate": plan.gate_name(k) if e else "none: a repair keeps the gate of the rule that it repairs",
        "wave": str(s["wave"]), "release": f"{t['release']} (branch {rel.get('branch')}, version {rel.get('version')}, part {t['part']})" if t.get("release") else "none",
        "trunk": TRUNK, "repo": str(REPO), "root": str(ROOT)}


def render(s, l, again=False):
    text = (ROLES / "COMMON.md").read_text() + "\n" + role_file(s, l).read_text()
    return string.Template(text).safe_substitute(variables(s, l, again))


def answer(state, next_="", n=0, note=""):
    print(json.dumps({"state": state, "next": next_, "more": n, "note": note[:300]}, ensure_ascii=False))
    return 0


def replaced(s, run):
    """Whether a newer run took the place of this one. Otherwise its call is a sign of life."""
    if s["runs"].get(run.rsplit(".", 1)[0], {}).get("run") != run:
        return True
    seen(run, mark=True)
    expire(s)
    return False


def task(run, place):
    """Print the task of the place. Without one the place hears at once that it must wait: "wait" looks for all free places together."""
    plan.load()
    with change() as s:
        if replaced(s, run):
            return answer("stop", note="this run was replaced by a newer one")
        l, again = holds(s, run, place), False
        if l and l.get("printed"):
            # The agent before this one is dead, or its call was cut off. Only the first counts.
            again = True
            if clock() - l["given"] > 180:
                l["tries"] += 1
                s["dead"] += 1
            if l["tries"] > limits()["tries"]:
                give_up(s, l)
                l, again = None, False
        m = None if l else machine()
        l = l or choose(s, m, run, place)
        if not l:
            return answer("end", note="nothing is left to do") if over(s, m) else answer("wait")
        l |= {"printed": True, "given": clock()}
        seen(l["token"], mark=True)
        text = render(s, l, again or name_of(l) in s["lost"])
    print(text)
    return 0


def wait(run, places):
    """Wait until a place of this run can have a task, and reserve one for each of the places as long as there are some.

    The answer names them in the order of the places: "next" holds all names, and "more" counts those after the first.
    Reserved tasks cannot be lost: the place gets its own when it asks, and nobody else does."""
    end, asks = time.time() + CALL, RUN / "seen" / f"{run}.asks"
    while True:
        plan.load()
        with change() as s:
            if replaced(s, run):
                return answer("stop", note="this run was replaced by a newer one")
            m, names = machine(), []
            for place in places:
                if not (l := holds(s, run, place) or choose(s, m, run, place)):
                    break
                names.append(name_of(l))
            if names:
                asks.unlink(missing_ok=True)
                return answer("go", ", ".join(names), len(names) - 1)
            if over(s, m):
                return answer("end", note="nothing is left to do")
            stuck = unserved(s, m) if time.time() + POLL > end else {}
        if m["disk"] < limits()["disk_evict"]:
            evict()
        if time.time() + POLL > end:
            break
        time.sleep(POLL)
    calls = 1 + (int(asks.read_text()) if asks.exists() else 0)
    if calls >= CALLS:
        asks.unlink(missing_ok=True)
        return answer("wait", note=f"nothing was ready for {CALLS * CALL // 60} minutes" + f"; no living track takes {', '.join(stuck)}: flow.py up" * bool(stuck))
    write(asks, str(calls))
    print("Nothing is ready yet. Run the same command again.")
    return 0


def finish(token, path):
    plan.load()
    run, place = token.rsplit(".", 2)[:2]
    with change() as s:
        l = s["leases"].get(token)
        if s["runs"].get(run.rsplit(".", 1)[0], {}).get("run") != run:
            return answer("stop", note="this run was replaced by a newer one; the result was not used")
        note = "" if l else "the task had another owner by now; the result was not used"
        seen(run, mark=True)
        if l:
            try:
                r = json.loads(pathlib.Path(path).read_text())
            except (OSError, ValueError) as e:
                raise Refused(f"{path}: {e}") from None
            validate(l["role"], r)
            del s["leases"][token]
            AFTER[l["role"]](s, l, r)
            stop_commands(token)
            s["lost"] = [x for x in s["lost"] if x != name_of(l)]
            write(RUN / "results" / f"{token}.json", json.dumps(r, ensure_ascii=False, indent=1))
            event("finished", token=token, role=l["role"], ids=l["ids"], status=r["status"], minutes=round((clock() - l["at"]) / 60), **{f: r[f] for f in ("accept",) if f in r})
            note = f"{l['role']} {' '.join(l['ids'])}: {r['status']}" + (f", {'accepted' if r['accept'] else 'not accepted'}" if "accept" in r else "")
        m = machine()
        new = holds(s, run, int(place)) or choose(s, m, run, int(place))
    # Tasks for other places are not counted here: the place that waits finds them, and two calls for one task would start agents for nothing.
    return answer("go", name_of(new), 0, note) if new else answer("end" if over(s, m) else "wait", note=note)


# --- for the main session ---

def init(trunk, wave):
    if (RUN / "state.json").exists():
        sys.exit(f"{RUN}/state.json exists already")
    commit = git("rev-parse", "--verify", f"{trunk}^{{commit}}")
    if not git("rev-parse", "-q", "--verify", f"refs/heads/{TRUNK}", ok=True):
        git("branch", TRUNK, commit)
    elif git("rev-parse", TRUNK) != commit:
        sys.exit(f"{TRUNK} exists and is not at {commit}")
    s = {"trunk": commit, "wave": wave, "cut_from": commit, "count": 0, "red": 0, "dead": 0, "trained": clock(), "began": clock(), "last_cut": False, "release": None, "releases": [], "lost": [],
         "landed": sorted(landed(git("merge-base", plan.cfg["branch"], commit), commit)), "settled": [], "minor": [], "packages": {}, "leases": {}, "runs": {}, "tasks": {}, "captures": {}}
    write(RUN / "state.json", json.dumps(s))
    event("init", trunk=commit, wave=wave)
    print(f"trunk {commit[:10]}, wave {wave}, {len(s['landed'])} packages of wave 2 are in it: {' '.join(s['landed'])}")


def start(name, places=None, force=False):
    """A new run of a track. Tasks of the run before it are free again, and its commands end."""
    if not re.fullmatch(r"(port|review)-[a-z]|trunk", name):
        sys.exit("a track is port-a, port-b, .., review-a, .. or trunk")
    with change() as s:
        old = s["runs"].get(name)
        if old and not force and clock() - seen(old["run"]) < SILENT:
            sys.exit(f"{old['run']} is alive; use --force only when its workflow has ended")
        for token in [t for t, l in s["leases"].items() if old and l["run"] == old["run"]]:
            drop_lease(s, token)
        n = old["n"] + 1 if old else 1
        s["runs"][name] = {"run": f"{name}.{n}", "n": n, "track": name.split("-")[0], "places": places or (old or {}).get("places") or PLACES.get(name, 16)}
        row = s["runs"][name]
        seen(row["run"], mark=True)
        event("start", run=row["run"])
    return {"version": 1, "run": row["run"], "track": row["track"], "name": name, "places": row["places"], "max_agents": 900, "max_dead": 5,
            "flow": f"python3 -B {HERE / 'flow.py'}", "root": str(ROOT)} | ({"model": model} if (model := limits().get("models", {}).get(row["track"])) else {})


def up():
    with change() as s:
        expire(s)
        if over(s, machine()):
            return []
        names = [n for n in [*PLACES, *(n for n in s["runs"] if n not in PLACES)] if n not in s["runs"] or clock() - seen(s["runs"][n]["run"]) >= SILENT]
    return [start(n) for n in names]


def unchecked(s):
    return sorted(k for k in in_state(s, "merged", "released") - repairs(s["packages"]) if s["packages"][k].get("gpt") in (None, "failed"))


def percent(points):
    return START_PERCENT + (100 - START_PERCENT) * points / START_LOAD


def progress():
    s, m = load(), machine()
    order = set(plan.cfg["order"])
    points = lambda ids: sum(size(k) for k in ids if k in order)
    done, checked = merged(s) & order, (plan.status("done") | in_state(s, "released")) & order
    times = [(p["merged"], k) for k, p in s["packages"].items() if p.get("merged") and k in order]
    hours = (m["now"] - s["began"]) / 3600
    lines = [f"progress {percent(points(done)):.1f} % ({points(done)} of {START_LOAD} points, {len(done)} packages); release-checked {percent(points(checked)):.1f} %"]
    for back in (1, 3, None):
        span = max(min(back or hours, hours), .25)
        ids = [k for t, k in times if t >= m["now"] - span * 3600]
        lines.append(f"last {f'{back} h' if back else 'all hours'}: {len(ids) / span:.1f} packages and {points(ids) / span:.1f} points per hour")
        if back == 3:
            rate = points(ids) / span
    if at("last_train") < float("inf"):
        left = max(0, at("last_train") - m["now"]) / 3600
        lines.append(f"expected at the deadline: {percent(min(START_LOAD, points(done) + rate * left)):.0f} % (rate of the last 3 h for {left:.1f} h until the last train; 90 % needs {max(0, NINETY - points(done))} points more)")
    lines += status_lines(s, m)
    waits = sorted(in_state(s, "parked", "blocked"))
    lines += [f"{name} ({len(ids)}): {' '.join(ids)}" for name, ids in {
        "parked": waits, "not cross-checked": unchecked(s),
        "merged, not release-checked": sorted(in_state(s, "merged") - repairs(s["packages"]))}.items()]
    print("\n".join(lines))
    return 0


def history():
    """Lines about the tasks that ended, and how many reviews a package needed: whether the work of a model passes."""
    events = [json.loads(line) for line in (RUN / "events.jsonl").read_text().splitlines()]
    ended, back = collections.Counter(), 0
    briefs, tracks, reviews, first = {}, {}, collections.Counter(), {}
    for e in events:
        k = e.get("id") or (e.get("ids") or [""])[0]
        if e["what"] == "started":
            briefs[k] = e.get("brief")
        elif e["what"] == "accepted":  # comes before the end of its review. Later ones follow a train or a late finding
            first.setdefault(k, reviews[k] + 1)
        elif e["what"] == "finished":
            ended[e["role"]] += 1
            if e["role"] in ("build", "fix"):
                tracks.setdefault(k, e["token"].split(".")[0].split("-")[0])
            if e["role"] == "review":
                reviews[k] += 1
                back += e.get("accept") is False
    group = lambda k: "repairs" if k.startswith("r-") else f"{tracks.get(k, 'port')} track, {'with' if briefs.get(k) else 'without'} a brief"
    rows = collections.defaultdict(list)
    for k, n in first.items():
        rows[group(k)].append(n)
    lines = [f"tasks ended: {', '.join(f'{n} {role}' for role, n in ended.most_common()) or 'none'}" + f" ({back} of {ended['review']} reviews sent the package back)" * bool(ended["review"])]
    lines += [f"reviews until acceptance, {name}: {', '.join(f'{c} packages after {n}' for n, c in sorted(collections.Counter(ns).items()))}; mean {statistics.mean(ns):.1f}" for name, ns in sorted(rows.items())]
    hard = sorted(((n, k) for k, n in reviews.items() if n >= 2 and k not in first), reverse=True)
    return lines + [f"not accepted after 2 reviews or more: {', '.join(f'{k} ({n})' for n, k in hard)}"] * bool(hard)


def status_lines(s, m):
    count = collections.Counter(p["state"] for p in s["packages"].values())
    roles = collections.Counter(l["role"] for l in s["leases"].values())
    trains = [json.loads(x) for x in (RUN / "events.jsonl").read_text().splitlines() if '"role": "train"' in x and '"finished"' in x]
    rel = s["release"]
    return [f"packages: {', '.join(f'{n} {k}' for k, n in count.items()) or 'none started'}", f"agents: {', '.join(f'{n} {k}' for k, n in roles.items()) or 'none'}; {s['dead']} died",
            f"trains: {len(trains)}, {sum(t['status'] == 'complete' for t in trains)} green; trunk {s['trunk'][:10]}" + (f"; to take over: {' '.join(m['ahead'])}" if m["ahead"] else ""),
            f"releases ready: {' '.join(r['version'] for r in s['releases']) or 'none'}" + (f"; {rel['version']} in {rel['state']}, round {rel['round']}" if rel else ""),
            f"memory for us {m['room']:.0f} GiB, {m['width']} building lanes allowed, {m['running']} commands run, {m['waiting']} wait; disk {m['disk']:.0f} GiB free",
            f"new packages: {may_start(s, m) or 'may start'}; hard ones without a brief: {'review' if limits().get('opus_build') == 'hard' else 'port'} tracks",
            f"tracks: {', '.join(tracks(s)) or 'none'}"] + open_lines(s, m) + [f"NOBODY TAKES {name}: start a {kind} track (flow.py up)" for name, kind in unserved(s, m).items()] + history()


def open_lines(s, m):
    """What was not done, so that nothing disappears without a trace."""
    lines = [f"open in {r['version']} ({len(r['open'])}): {'; '.join(x['what'][:100] for x in r['open'])}" for r in [*s["releases"], s["release"]] if r and r["open"]]
    lines += [f"not played: {x}" for t in s["tasks"].values() if t["role"] == "play" and not t.get("release") for x in t.get("result", {}).get("not_run", [])]
    refused = sorted(set(m["ahead"]) - set(offered(s, m)))
    return lines + [f"refused by a train, offered again when it or the trunk changes: {' '.join(refused)}"] * bool(refused)


def tracks(s):
    for r in s["runs"].values():
        yield f"{r['run']} ({limits().get('models', {}).get(r['track'], 'session model')}, last sign {(clock() - seen(r['run'])) / 60:.0f} min ago)"


def status():
    s, m = load(), machine()
    print("\n".join(status_lines(s, m)))
    for l in s["leases"].values():
        print(f"  {l['token']:20} {name_of(l):40} {(m['now'] - l['at']) / 60:4.0f} min, last sign {(m['now'] - max(l['given'], seen(l['token']))) / 60:.0f} min ago")
    for k in sorted(in_state(s, "parked", "blocked")):
        print(f"  {s['packages'][k]['state']} {k}: {s['packages'][k]['reason']}")
    return 0


def show_startable():
    s = load() if (RUN / "state.json").exists() else {"packages": {}, "landed": []}
    rows = survey(s)
    ready = [k for k, why in rows.items() if not why]
    print(f"{len(ready)} packages with {sum(map(size, ready))} points can start now, all at the same time:\n  {' '.join(ready)}\n{len(rows) - len(ready)} wait:")
    for k, why in rows.items():
        if why:
            print(f"  {k}: {'; '.join(why[:4])}" + (f"; {len(why) - 4} more" if len(why) > 4 else ""))
    return 0


def main(argv):
    cmd, *rest = argv or ["help"]
    value = lambda name: rest[rest.index(name) + 1] if name in rest else None
    if cmd == "task" and len(rest) == 2:
        return task(rest[0], int(rest[1]))
    if cmd == "wait" and len(rest) > 1:
        return wait(rest[0], [int(n) for n in rest[1:]])
    if cmd == "finish" and len(rest) == 2:
        try:
            return finish(*rest)
        except Refused as e:
            print(f"NOT ACCEPTED: {e}\nCorrect the result or finish the work, then run the finish command again.")
            return 1
    if cmd == "init" and value("--trunk"):
        return init(value("--trunk"), int(value("--wave") or plan.plan["merged_waves"]))
    if cmd == "start" and rest:
        return print(json.dumps(start(rest[0], int(value("--places") or 0), "--force" in rest)))
    if cmd == "up":
        return print(json.dumps(up()))
    if cmd in ("status", "progress", "startable"):
        return {"status": status, "progress": progress, "startable": show_startable}[cmd]()
    if cmd in ("landed", "park", "unpark", "add") and rest:
        with change() as s:
            if cmd == "add":
                print(add_repair(s, rest[0][:80], [{"severity": "major", "where": "", "problem": " ".join(rest), "evidence": "reported by hand"}]))
                return 0
            wrong = [k for k in (rest if cmd == "landed" else rest[:1]) if k not in plan.pk and k not in s["packages"]]
            if wrong:
                sys.exit(f"unknown packages: {wrong}")
            if cmd == "landed":
                s["landed"] = sorted({*s["landed"], *rest})
            else:
                for token in [t for t, l in s["leases"].items() if cmd == "park" and rest[0] in l["ids"] and l["role"] in ("build", "fix", "review")]:
                    drop_lease(s, token)
                p = s["packages"].get(rest[0], {})
                if cmd == "park":
                    park(s, rest[0], " ".join(rest[1:]) or "by hand")
                elif p.get("was") == "todo":
                    del s["packages"][rest[0]]
                elif p.get("was"):
                    p |= {"state": "waiting", "round": 0, "tries": 0}
                    wake(s)
        return 0
    print(__doc__)
    return cmd != "help"


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
