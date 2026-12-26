#!/usr/bin/env python3
"""The state of the wide run with the real plan, simulated agents, a false clock and a false git. No builds.

Run: python3 -B outputs/crt-port/tests/flow_test.py
"""
import collections, contextlib, heapq, io, json, os, pathlib, random, shutil, sys, tempfile, types, unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
ROOT = pathlib.Path(tempfile.mkdtemp(prefix="flow-test-", dir="/dev/shm" if os.access("/dev/shm", os.W_OK) else None))
unittest.addModuleCleanup(shutil.rmtree, ROOT)
os.environ |= {"CRT_FLOW_ROOT": str(ROOT), "CRT_POOL": json.dumps({"room": str(ROOT / "jobs"), "meminfo": str(ROOT / "meminfo")})}
import flow, jobs, plan

lane = types.ModuleType("lane")
sys.modules["lane"] = lane
# Initial state of the simulation at b9754b55f3. The live plan has since finished.
# Keep the original dependencies, role definitions and write sets from packages.json.
WAVE_2 = """
animal-menu b-corpses b-live-explosives b-map-foundation b-stat-range combat-attack-registry-contract
f-client-status f-native-cases f-planned-modules f-site-work-contract f-targets-reports f-world-table
items-craft-outcome items-map-loot items-use-core npc-dialogue-engine sm-morale-ledger sm-timed-effects
ui-messages ui-zones veh-foundation w-events w-mapgen-notes w-smash
""".split()
HELD = """
b-old-versions b-unsaved-areas combat-offscreen-floors items-ownership items-relic-active misc-tutorial
npc-direct-control npc-random ui-translation-apply w-mapgen-levels w-open-view
""".split()
REAL = {name: getattr(flow, name) for name in ("git", "machine", "clock")}


class Git:
    """Commits as sets of their ancestors. It knows the commands that flow.py uses."""

    def __init__(self):
        self.above, self.refs, self.heads, self.texts, self.dirty = {}, {}, {}, {}, set()

    def commit(self, *parents, text=""):
        c = f"c{len(self.above):05}"
        self.above[c] = {c}.union(*(self.above[self.tip(p)] for p in parents))
        self.texts[c] = text
        return c

    def tip(self, name):
        name = name.removesuffix("^{commit}").removeprefix("refs/heads/")
        return self.refs.get(name, name if name in self.above else None)

    def __call__(self, *words, at=None, ok=False):
        words = [str(w) for w in words if w not in ("-q", "--verify")]
        cmd, rest = words[0], words[1:]
        if cmd == "rev-parse":
            return self.tip(self.heads[str(at)] if rest == ["HEAD"] else rest[0])
        if cmd == "merge-base":
            a, b = (self.above[self.tip(x)] for x in rest[-2:])
            if rest[0] == "--is-ancestor":
                return "" if self.tip(rest[1]) in b else None
            return max(a & b, key=lambda c: len(self.above[c]))
        if cmd == "status":
            return "?? left" if str(at) in self.dirty else ""
        if cmd == "diff":
            return "crates/crt/src/view/x.rs\ncrates/crt-core/src/y.rs" if int(rest[-1][-5:]) % 3 == 0 else "crates/crt-core/src/y.rs"
        if cmd == "rev-list":
            tip, *outside = [self.tip(x) for x in rest if x != "--not"]
            return "\n".join(self.above[tip].difference(*(self.above[c] for c in outside)))
        if cmd == "log":
            old, new = (self.above[self.tip(x)] for x in rest[-1].split(".."))
            return "\n".join(self.texts[c] for c in new - old)
        if cmd == "branch":
            self.refs[rest[0]] = self.tip(rest[1])
            return ""
        if cmd == "update-ref":
            assert len(rest) < 3 or self.tip(rest[0]) == rest[2]
            self.refs[rest[0].removeprefix("refs/heads/")] = rest[1]
            return ""
        if cmd == "merge-tree":
            return "tree"
        if cmd == "commit-tree":
            return self.commit(*(rest[i + 1] for i, w in enumerate(rest) if w == "-p"))
        raise AssertionError(words)


def report(role, **more):
    lists = {"build": "acceptance unplanned_files deviations left_out brief_findings", "review": "problems", "confirm": "confirmed refuted", "train": "merged rejected conflicts",
             "play": "not_run failures", "capture": "captures", "settle": "changed open"}
    same = {"fix": "build", "second": "review"}
    return {"status": "complete", "summary": "", "commit": "", "tests": "", "gpt": "missing", "accept": True, "passed": True} | {k: [] for k in lists[same.get(role, role)].split()} | more


bad = lambda text, severity="blocker", **more: {"severity": severity, "where": "x.rs:1", "problem": text, "what": text, "evidence": "seen"} | more


class Flow(unittest.TestCase):
    def setUp(self):
        for path in ROOT.iterdir():
            shutil.rmtree(path) if path.is_dir() else path.unlink()
        self.git, self.now, self.room, self.disk, self.made = Git(), 1798016400., 57, 200, []  # 23 December 18:00
        lane.make_seed, lane.evict, lane.stop = self.made.append, lambda path: True, lambda work: None
        lane.drop = lambda path: ""
        flow.git, flow.clock = self.git, lambda: self.now
        flow.machine = lambda: {"now": self.now, "room": self.room, "width": max(8, min(48, self.room - 30)), "waiting": 0, "running": 0, "disk": self.disk, "ahead": flow.ahead(), "answers": flow.answers()}
        flow.POLL, flow.CALL, flow.ROLES = 1, 0, ROOT / "roles"
        flow.ROLES.mkdir()
        for role in "COMMON build fix review second confirm train capture settle play".split():
            (flow.ROLES / f"{role}.md").write_text(f"{role} $id $x\n")
        plan.load()
        # Restore statuses only in memory. No test should reopen real work.
        for name in [*plan.cfg["order"], *WAVE_2]:
            plan.pk[name]["status"] = "todo"
        for name in HELD:
            plan.pk[name]["status"] = "hold"
        self.load, plan.load = plan.load, lambda: None  # so that a test can change the policy
        plan.cfg["flow"] |= {"models": {"port": "sonnet"}, "opus_build": "none", "width_max": 48, "second_review": "high", "play": True, "last_start": None, "last_train": None, "deadline": None, "take": ["crt-port/wave-02"]}
        self.base = self.git.commit()
        self.git.refs |= {"rusty-twilight": self.base, "crt-port/wave-02": self.git.commit(self.base)}

    def tearDown(self):
        plan.load = self.load
        for name, value in REAL.items():
            setattr(flow, name, value)

    def begin(self, *landed):
        with contextlib.redirect_stdout(io.StringIO()):
            flow.init("crt-port/wave-02", 3)
            flow.main(["landed", *(landed or WAVE_2)])

    def call(self, *words):
        """Output and exit code of a command."""
        with contextlib.redirect_stdout(io.StringIO()) as out:
            code = flow.main([str(w) for w in words])
        return out.getvalue(), code

    def take(self, run, place=0):
        """The lease that a place gets, or None."""
        self.call("task", run, place)
        return flow.holds(flow.load(), run, place)

    def finish(self, l, result):
        path = ROOT / "result.json"
        path.write_text(json.dumps(result))
        out, code = self.call("finish", l["token"], path)
        return (json.loads(out.splitlines()[-1]) if not code else out), code

    def write_code(self, l):
        """What a build agent leaves behind: a commit on its branch and a green ready record."""
        tip = self.git.refs[l["branch"]] = self.git.commit(self.git.tip(l["branch"]) or l["base"])
        self.git.heads[l["lane"]] = l["branch"]
        flow.write(flow.RUN / "ready" / f"{l['ids'][0]}.json", json.dumps({"commit": tip, "passed": True}))
        return tip

    def merge(self, l, ids):
        """What a train agent leaves behind."""
        s = flow.load()
        tip = self.git.commit(l["base"], *l["take"].values(), *(s["packages"][k]["commit"] for k in ids))
        flow.write(flow.RUN / "verify" / f"{tip}.json", json.dumps({"commit": tip, "passed": True}))
        return tip

    def to_review(self, l):
        self.write_code(l)
        self.finish(l, report("build"))

    def review(self, k, **more):
        """A review track takes the package and writes its verdict."""
        l = self.take("review-a.1", 0)
        self.assertEqual((l["role"], l["ids"]), ("review", [k]))
        out = self.finish(l, report("review", **more))
        with flow.change() as s:  # the place would keep what it got next
            s["leases"] = {t: x for t, x in s["leases"].items() if x["run"] != "review-a.1"}
        return out

    # --- single rules ---

    def test_train_never_blocks(self):
        """The first 20 accepted packages all merge only after the 21st. A train that takes the first 20 and drops the early ones would stay empty for ever."""
        self.begin()
        after = [k for k in plan.cfg["order"] if plan.pk[k].get("finish_after") == ["f-site-work"]][:20]
        state = {k: {"state": "accepted", "accepted": self.now, "commit": self.base, "branch": "", "base": self.base, "round": 1, "files": []} for k in after}
        with flow.change() as s:
            s["packages"] = dict(state)
            self.assertEqual(flow.passengers(s, 20), [], "without f-site-work nobody can go")
            s["packages"]["f-site-work"] = dict(state[after[0]])
            chosen = flow.passengers(s, 20)
        self.assertEqual((chosen[0], len(chosen)), ("f-site-work", 20))
        self.start("trunk")
        l = self.take("trunk.1")
        self.assertEqual(l["ids"], chosen)
        tip = self.merge(l, chosen[1:])
        out, code = self.finish(l, report("train", commit=tip, merged=chosen[1:], rejected=[{"id": "f-site-work", "reason": "red"}]))
        self.assertEqual(code, 1)
        self.assertIn("finish_after", out)
        self.assertIn("rejected", self.finish(l, report("train", commit=tip, merged=chosen[1:]))[0])
        got, code = self.finish(l, report("train", commit=self.merge(l, chosen), merged=chosen))
        self.assertEqual((code, len(flow.in_state(flow.load(), "merged"))), (0, 20))

    def start(self, name, *more):
        return json.loads(self.call("start", name, *more)[0])

    def test_arguments(self):
        """plan.py start prints what crt-port-flow.js expects, with a model only where the plan names one. A second run of a living track needs --force and ends the tasks of the first."""
        self.begin()
        a = self.start("port-a")
        self.assertEqual({k: type(v).__name__ for k, v in a.items()}, {"version": "int", "run": "str", "track": "str", "name": "str", "places": "int", "max_agents": "int", "max_dead": "int", "flow": "str", "root": "str", "model": "str"})
        self.assertEqual((a["version"], a["run"], a["track"], a["places"], a["model"]), (1, "port-a.1", "port", 16, "sonnet"))
        l = self.take("port-a.1")
        with self.assertRaises(SystemExit):
            self.call("start", "port-a")
        b = self.start("port-a", "--force", "--places", "3")
        self.assertEqual((b["run"], b["places"]), ("port-a.2", 3))
        with self.assertRaises(SystemExit) as stop:
            flow.lease(l["token"])
        self.assertIn("another owner", str(stop.exception))
        self.assertEqual(self.finish(l, report(l["role"]))[0]["state"], "stop")
        self.assertIn('"stop"', self.call("task", "port-a.1", 0)[0])
        self.assertEqual([(x["name"], x["track"], x["places"], x.get("model")) for x in json.loads(self.call("up")[0])],
                         [("port-b", "port", 16, "sonnet"), ("review-a", "review", 16, None), ("trunk", "trunk", 12, None)])
        plan.cfg["flow"]["models"] = {"review": "opus"}
        self.assertEqual([self.start(name, "--force").get("model") for name in ("port-a", "review-b", "trunk")], [None, "opus", None])
        with self.assertRaises(SystemExit):
            self.call("start", "review")

    def builder(self, run="port-a.1", place=1):
        """The next build; captures go to another place first."""
        while (l := self.take(run, place)) and l["role"] != "build":
            place += 1
        return l

    def test_place_keeps_its_task(self):
        """A dead agent leaves its task to the next one of the same place. After three deaths the package waits for a decision."""
        self.begin()
        self.start("port-a")
        l = self.builder()
        for _ in range(2):
            self.now += 600
            again = self.take("port-a.1", l["place"])
            self.assertEqual(again["token"], l["token"])
        self.now += 60
        self.assertEqual(self.take("port-a.1", l["place"])["tries"], 3, "a call that was cut off is not a death")
        self.now += 600
        self.assertNotEqual(self.take("port-a.1", l["place"])["token"], l["token"])
        self.assertEqual(flow.load()["packages"][l["ids"][0]]["state"], "parked")
        self.call("unpark", l["ids"][0])
        self.assertEqual(flow.load()["packages"][l["ids"][0]]["state"], "building")

    def test_unpark_waits(self):
        """While a package is parked, one that must stay apart from it may start. The parked one goes on only when that one is merged."""
        self.begin()
        a, b = next(p for p in plan.cfg["apart"] if set(p) <= set(plan.cfg["order"]))
        state = lambda k: flow.load()["packages"][k]["state"]
        with flow.change() as s:
            s["packages"] = {a: {"state": "building"}, b: {"state": "building"}}
            flow.park(s, a, "test")
        self.call("unpark", a)
        self.assertEqual(state(a), "waiting")
        self.call("unpark", a)
        with flow.change() as s:
            s["packages"][b]["state"] = "merged"
            flow.wake(s)
        self.assertEqual(state(a), "building")
        with flow.change() as s:
            s["packages"] = {a: {"state": "waiting", "was": "fixing"}}
            self.assertTrue(b in s["landed"] or flow.survey(s)[b], "no new package gets in its way")

    def test_silent_agent(self):
        """Without a sign of life for an hour somebody else gets the task. The late result is not used, but its agent's place goes on."""
        self.begin()
        self.start("port-a")
        l = self.builder()
        self.now += 50 * 60
        flow.lease(l["token"])
        self.now += 50 * 60
        self.take("port-a.1", 14)
        self.assertIn(l["token"], flow.load()["leases"])
        self.now += 61 * 60
        new = self.take("port-a.1", 15)
        self.assertNotIn(l["token"], flow.load()["leases"])
        self.assertNotEqual(new["token"], l["token"])
        self.write_code(l)
        got, code = self.finish(l, report("build"))
        self.assertEqual((code, got["state"]), (0, "go"))
        self.assertIn("another owner", got["note"])

    def test_facts_decide(self):
        """An agent cannot call a package complete: the checkout must be clean, the branch must have commits and "ready" must be green for them."""
        self.begin()
        self.start("port-a")
        self.start("review-a")
        l = self.builder()
        k = l["ids"][0]
        self.git.refs[l["branch"]] = l["base"]
        self.git.heads[l["lane"]] = l["branch"]
        said = lambda **more: self.finish(l, report("build", **more))[0]
        r = report("build")
        del r["left_out"]
        self.assertIn("left_out is missing", self.finish(l, r)[0])
        self.assertIn("criterion, met, evidence", said(acceptance=[{"criterion": "x"}]))
        self.assertIn("no commit", said())
        self.write_code(l)
        self.git.dirty.add(l["lane"])
        self.assertIn("uncommitted", said())
        self.git.dirty.clear()
        self.assertIn("Not met: ['x']", said(acceptance=[{"criterion": "x", "met": False, "evidence": ""}]))
        self.git.refs[l["branch"]] = self.git.commit(l["branch"])
        self.assertIn("no green \"ready\"", said())
        self.assertFalse((ROOT / "gpt/in" / f"diff-{k}.md").exists())
        self.write_code(l)
        self.assertNotIn("review", said()["next"], "a port track never reviews")
        self.assertFalse((ROOT / "gpt/in" / f"diff-{k}.md").exists(), "the owner stopped the checks by GPT")
        review = self.take("review-a.1")
        self.assertEqual((review["role"], review["ids"]), ("review", [k]))
        self.assertIn("exactly when", self.finish(review, report("review", problems=[bad("x")]))[0])
        got, _ = self.finish(review, report("review", accept=False, problems=[bad("x")]))
        self.assertNotIn("fix", got["next"], "a review track never repairs")
        fix = self.take("port-a.1", 15)
        self.assertEqual((fix["role"], fix["ids"]), ("fix", [k]))

    def test_a_check_that_did_not_happen_is_listed(self):
        """A second review or a check of GPT findings that ends "blocked" or "partial" did not take place. It must not count as done: progress names the package. A finding that such an agent did make still becomes a repair."""
        self.begin()
        self.start("review-a")
        high = [k for k in plan.cfg["order"] if plan.pk[k]["risk"] == "high"][:2]
        for status, k in zip(("blocked", "partial"), high):
            with flow.change() as s:
                s["packages"][k] = self.merged_package(k)
            flow.write(ROOT / "gpt/out" / f"diff-{k}.md", "VERDICT: 2 problems, blocker: a released save is refused")
            for role, more in (("confirm", {}), ("second", {"problems": [bad("half read")] if status == "partial" else []})):
                l = self.take("review-a.1")
                self.assertEqual(l["role"], role)
                if status == "blocked":  # "complete" needs an answer
                    self.assertEqual(self.finish(l, report(role, accept=False))[1], 1)
                self.finish(l, report(role, status=status, **more))
        out = self.call("progress")[0].splitlines()
        row = lambda name: next(line for line in out if line.startswith(name))
        self.assertEqual(row("second review missing"), f"second review missing or failed (2): {', '.join(sorted(high))}")
        self.assertEqual(row("GPT check missing"), f"GPT check missing (2): {', '.join(sorted(high))}")
        self.assertEqual([p["title"] for k, p in flow.load()["packages"].items() if k.startswith("r-")], [f"{high[1]}: second review"])

    def test_checks_read_what_was_merged(self):
        """A second review and a check of GPT findings read merged packages only. So a later round cannot change what they read, and a finding cannot be lost in a package that is parked or waits for its train: it becomes a repair."""
        self.begin()
        self.start("review-a")
        k = next(k for k in plan.cfg["order"] if plan.pk[k]["risk"] == "high")
        flow.write(ROOT / "gpt/out" / f"diff-{k}.md", "VERDICT: 1 problems")
        for state in ("review", "accepted", "parked", "fixing"):
            with flow.change() as s:
                s["packages"] = {k: self.merged_package(k, state=state)}
                m = flow.machine()
                self.assertEqual((flow.take_second(s, m), flow.take_confirm(s, m)), (None, None), state)
        with flow.change() as s:
            s["packages"] = {k: self.merged_package(k)}
            m = flow.machine()
            self.assertEqual([flow.take_second(s, m)["role"], flow.take_confirm(s, m)["role"]], ["second", "confirm"])

    def test_a_train_keeps_the_checkouts_of_the_main_session(self):
        """After a train only the checkouts of merged packages and ended tasks go. A checkout that the main session made for its own checks stays, with what it wrote beside it."""
        self.begin()
        self.start("trunk")
        a, b = plan.cfg["order"][:2]
        with flow.change() as s:
            s["packages"] = {a: self.merged_package(a, state="accepted", accepted=1), b: self.merged_package(b)}
            s["tasks"] = {"play-0": {"role": "play", "commit": "", "packages": [b], "result": {"status": "complete", "passed": True, "not_run": [], "failures": []}}}
        for name in (a, b, f"{b}-second", "play-0", "check-1", "mine"):
            flow.write(ROOT / "lanes" / name / ".git", "")
        dropped = []
        lane.drop = lambda path: dropped.append(path.name) or ""
        train = self.take("trunk.1")
        self.finish(train, report("train", commit=self.merge(train, [a]), merged=[a]))
        self.assertEqual(sorted(dropped), sorted([a, b, f"{b}-second", "play-0"]))

    def test_minor_findings_are_counted(self):
        """Minor findings, left out parts and deviations make no task. progress says how many there are and where they are."""
        self.begin()
        k = plan.cfg["order"][0]
        with flow.change() as s:
            s["packages"] = {k: self.merged_package(k, report=report("build", left_out=["x", "y"], deviations=["z"]))}
            flow.found(s, k, [bad("little", "minor")], "play-1")
        self.assertIn("kept for the end: 1 minor findings, 2 left out, 1 deviations", self.call("progress")[0])
        self.assertIn("minor", flow.__doc__)

    def test_a_cut_off_train_is_taken_over(self):
        """A train that started goes on, also after last_train: when its agent is silent or the trunk track is started again, another agent gets the same packages."""
        plan.cfg["flow"]["last_train"] = "2026-12-24T22:15+09:00"
        self.begin()
        self.start("trunk")
        k = plan.cfg["order"][0]
        with flow.change() as s:
            s["packages"] = {k: self.merged_package(k, state="accepted", accepted=1)}
        self.now = flow.at("last_train") - 60
        self.assertEqual(self.take("trunk.1")["ids"], [k])
        self.now += 7200  # silent
        self.assertEqual((self.take("trunk.1", 1)["role"], self.take("trunk.1", 1)["ids"]), ("train", [k]))
        self.start("trunk", "--force")
        with flow.change() as s:
            self.assertFalse(flow.over(s, flow.machine()))
        train = self.take("trunk.2")
        self.assertEqual((train["role"], train["ids"]), ("train", [k]))
        self.finish(train, report("train", commit=self.merge(train, [k]), merged=[k]))
        with flow.change() as s:
            self.assertEqual((flow.take_train(s, flow.machine()), "unfinished" in s), (None, False))

    def test_late_findings(self):
        """An answer of the other model after the merge gets its own check, and a true finding becomes a repair."""
        self.begin()
        self.start("review-a")
        k = plan.cfg["order"][0]
        with flow.change() as s:
            s["packages"] = {k: self.merged_package(k)}
        flow.write(ROOT / "gpt/out" / f"diff-{k}.md", "VERDICT: 1 problems\n")
        l = self.take("review-a.1")
        self.assertEqual((l["role"], l["branch"], l["base"]), ("confirm", "", flow.load()["packages"][k]["commit"]))
        self.finish(l, report("confirm", confirmed=[bad("true"), bad("little", "minor")]))
        s = flow.load()
        self.assertEqual((s["packages"][k]["state"], s["packages"][k]["gpt"]), ("merged", "confirmed"))
        self.assertEqual([p["title"] for i, p in s["packages"].items() if i.startswith("r-")], [f"{k}: GPT finding, confirmed"])
        self.assertEqual(len(s["minor"]), 1)

    def test_limits(self):
        """The number of building lanes follows the memory that the owner leaves. Little disk stops new packages first and then every build."""
        self.begin()
        machine = REAL["machine"]
        (ROOT / "jobs").mkdir(exist_ok=True)
        for gib, width in ((36, 8), (40, 10), (45, 15), (57, 27), (85, 48)):
            (ROOT / "jobs/samples.jsonl").unlink(missing_ok=True)
            (ROOT / "meminfo").write_text(f"MemAvailable: {gib << 20} kB\n")
            self.assertEqual(machine()["width"], width)
        self.start("port-a", "--places", "16")
        self.start("port-b")
        self.room = 40
        roles = [self.take(run, n) for run in ("port-a.1", "port-b.1") for n in range(16)]
        self.assertEqual(sum(bool(l) and l["role"] == "build" for l in roles), 10)
        self.room = 85
        self.disk = 55
        self.assertIsNone(self.take("port-b.1", 15))
        l = next(l for l in roles if l and l["role"] == "build")
        self.finish(l, report("build", status="partial"))
        self.assertEqual(self.take(l["run"], l["place"])["role"], "build", "a package in work goes on")
        self.disk = 39
        l = flow.holds(flow.load(), l["run"], l["place"])
        self.assertEqual(self.finish(l, report("build", status="partial"))[0]["state"], "wait")
        self.disk = 200
        flow.machine = lambda real=flow.machine: real() | {"waiting": 30}
        self.assertEqual(self.take("port-b.1", 15)["ids"], l["ids"], "the pool is full: only packages in work")
        self.assertIsNone(self.take("port-b.1", 14))

    def test_times(self):
        """Near the deadline no new package starts that could not merge any more."""
        plan.cfg["flow"] |= {"last_start": "2026-12-24T21:00+09:00", "last_train": "2026-12-24T22:15+09:00"}
        self.begin()
        when = lambda text: flow.datetime.datetime.fromisoformat(f"2026-12-24T{text}+09:00").timestamp()
        may = lambda text: flow.may_start(flow.load(), flow.machine() | {"now": when(text)})
        self.assertEqual(may("19:00"), "")
        self.assertIn("last train", may("19:30"))
        with flow.change() as s:
            s["packages"] = {f"x{i}": {"state": "accepted", "started": 1, "accepted": 1200} for i in range(3)}
        self.assertEqual(may("20:50"), "", "packages take 20 minutes here")
        self.assertIn("last train", may("21:01"))

    def merged_package(self, k, **more):
        return {"state": "merged", "merged": 1, "branch": f"crt-port/p/{k}", "base": self.base, "commit": flow.load()["trunk"], "round": 1, "files": [], "report": report("build")} | more

    def test_no_release(self):
        """The run cuts no release by itself: a train of many merged packages gives only play tasks, and a policy that asks for releases is refused. Run a train and look at what it leaves."""
        self.assertIs(plan.cfg.get("flow", {}).get("releases", False), False)
        self.assertIs(json.loads((HERE.parent / "packages.json").read_text())["policy"]["flow"]["releases"], False)
        self.begin()
        self.start("trunk")
        with flow.change() as s:
            s["packages"] = {k: {"state": "accepted", "accepted": self.now, "branch": "b", "base": self.base, "commit": s["trunk"], "round": 1, "files": ["crates/crt/src/x.rs"]} for k in plan.cfg["order"][:60]}
        for n in range(3):
            train = self.take("trunk.1", 0)
            self.assertEqual((train["role"], set(train) & {"cut"}), ("train", set()))
            self.finish(train, report("train", commit=self.merge(train, train["ids"]), merged=train["ids"]))
        s = flow.load()
        self.assertEqual({t["role"] for t in s["tasks"].values()}, {"play"})
        self.assertEqual((s["wave"], set(s) & {"release", "releases", "last_cut"}), (3, set()))
        self.assertFalse([r for r in self.git.refs if "release" in r])
        for gone in ("cut_due", "advance_release", "add_checks", "open_release", "merge_repair"):
            self.assertFalse(hasattr(flow, gone), gone)
        plan.cfg["flow"]["releases"] = True
        with self.assertRaises(SystemExit) as stop:
            self.call("status")
        self.assertIn("releases must be false", str(stop.exception))

    def test_no_play(self):
        """The owner can switch the checks by play off to save the limit. Take the same open task with both values."""
        s = {"tasks": {"play-1": {"role": "play", "commit": "abc"}}, "leases": {}}
        self.assertEqual(flow.take_task(s, {})["ids"], ["play-1"])
        plan.cfg["flow"]["play"] = False
        self.assertIsNone(flow.take_task(s, {}))

    def test_after_the_last_train(self):
        """After last_train nothing can be merged: no build, repair, review, brief or check of GPT is handed out, also not one that a dead agent held. Play and second reviews go on until the deadline."""
        plan.cfg["flow"] |= {"last_train": "2026-12-24T22:15+09:00", "deadline": "2026-12-25T00:00+09:00"}
        self.begin()
        when = lambda text: flow.datetime.datetime.fromisoformat(text + "+09:00").timestamp()
        for name in ("port-a", "review-a", "trunk"):
            self.start(name)
        a, b, c, d = plan.cfg["order"][:4]
        risky = next(k for k in plan.cfg["order"][4:] if plan.pk[k]["risk"] == "high")
        with flow.change() as s:
            s["packages"] = {a: self.merged_package(a, second="done"), b: self.merged_package(b, state="fixing", findings=[]),
                             c: self.merged_package(c, state="review"), d: self.merged_package(d, state="building")}
        fix = self.take("port-a.1", 0)
        self.assertEqual(fix["role"], "fix")
        self.now = when("2026-12-24T22:20")
        for k in (a, b, c):
            flow.write(ROOT / "gpt/out" / f"diff-{k}.md", "VERDICT: 1 problems")
        flow.write(ROOT / "gpt/out" / f"brief-{plan.cfg['order'][9]}.md", "VERDICT: 1 problems")
        for run in ("port-a.1", "review-a.1", "trunk.1"):
            self.start(run.split(".")[0], "--force")
        self.assertEqual([self.take(f"{name}.2", n) for name in ("port-a", "review-a", "trunk") for n in range(3)], [None] * 9)
        with flow.change() as s:
            self.assertTrue(flow.over(s, flow.machine()), "all that is left cannot be merged any more")
            s["packages"][risky] = self.merged_package(risky)
            flow.add_task(s, "play", "play-1", commit=s["trunk"], packages=[a])
            self.assertFalse(flow.over(s, flow.machine()))
        self.assertEqual([self.take("trunk.2", n)["role"] for n in (0, 1)], ["play", "second"])
        self.now = when("2026-12-25T00:01")
        self.assertIsNone(self.take("trunk.2", 0), "after the deadline a dead play is not handed out again")
        with flow.change() as s:
            s["leases"] = {}
            self.assertTrue(flow.over(s, flow.machine()))
        self.assertIsNone(self.take("trunk.2", 5))

    def test_a_started_train_ends_after_the_last_train(self):
        """A train that began in time ends, also after last_train and when another agent takes it over."""
        plan.cfg["flow"]["last_train"] = "2026-12-24T22:15+09:00"
        self.begin()
        self.start("trunk")
        k = plan.cfg["order"][0]
        with flow.change() as s:
            s["packages"] = {k: self.merged_package(k, state="accepted", accepted=1)}
        self.now = flow.at("last_train") - 60
        train = self.take("trunk.1")
        self.now += 3600
        flow.lease(train["token"])
        self.assertEqual(self.take("trunk.1")["token"], train["token"])
        self.finish(train, report("train", commit=self.merge(train, [k]), merged=[k]))
        self.assertEqual(flow.load()["packages"][k]["state"], "merged")

    def test_findings_on_the_trunk_become_repairs(self):
        """A second review or a play of a merged package makes a repair from the trunk."""
        self.begin()
        self.start("trunk")
        a = plan.cfg["order"][0]
        with flow.change() as s:
            s["packages"] = {a: self.merged_package(a)}
            flow.found(s, a, [bad("lost")], "second review")
            s["tasks"] = {"play-1": {"role": "play", "commit": s["trunk"], "packages": [a]}}
        s = flow.load()
        self.assertEqual([(p["title"], p["base"], p["packages"]) for k, p in s["packages"].items() if k == "r-01"], [(f"{a}: second review", s["trunk"], [a])])
        play = next(l for n in range(1, 5) if (l := self.take("trunk.1", n)) and l["role"] == "play")
        self.finish(play, report("play", passed=False, failures=[bad("cut off text", package=a)]))
        self.assertEqual(flow.load()["packages"]["r-02"]["title"], f"{a}: play-1")

    def test_what_is_open_has_a_name(self):
        """progress names the open repairs, parked packages, and the packages without a second review, play or check of GPT, so that nothing is lost in silence."""
        self.begin()
        high = [k for k in plan.cfg["order"] if plan.pk[k]["risk"] == "high"][:3]
        low = [k for k in plan.cfg["order"] if plan.pk[k]["risk"] != "high"][:5]
        with flow.change() as s:
            s["packages"] = {high[0]: self.merged_package(high[0], gpt="ok"), high[1]: self.merged_package(high[1], gpt="ok", second="failed"),
                             high[2]: self.merged_package(high[2], gpt="ok", second="done"), low[0]: self.merged_package(low[0])}
            flow.park(s, low[1], "x")
            done = {"status": "complete", "passed": True, "not_run": [], "failures": []}
            s["tasks"] = {n: {"role": "play", "commit": "", "packages": [k], **({"result": r} if r else {})} for n, k, r in (
                ("p1", low[0], None), ("p2", low[2], done), ("p3", low[3], done | {"status": "blocked"}), ("p4", low[4], done | {"not_run": ["SDL"]}))}
            flow.add_repair(s, "the forge crashes", [bad("x")])
        out = self.call("progress")[0].splitlines()
        row = lambda name: next(line for line in out if line.startswith(name))
        self.assertEqual(row("open repairs"), "open repairs (1): r-01 (fixing) the forge crashes")
        self.assertEqual(row("parked"), f"parked (1): {low[1]}")
        self.assertEqual(row("second review missing"), f"second review missing or failed (2): {', '.join(sorted(high[:2]))}")
        self.assertEqual(row("play missing"), f"play missing or failed (3): {low[0]} (not played yet), {low[3]} (blocked), {low[4]} (not run: SDL)")
        self.assertEqual(row("GPT check missing"), f"GPT check missing (1): {low[0]}")

    def test_add(self):
        """The main session hands the findings of its checks in with add: a title, the problems with severity and the packages. The next free port place gets the repair before a new package."""
        self.begin()
        self.start("port-a")
        k = plan.cfg["order"][0]
        path = ROOT / "problems.json"
        for wrong in ('{}', '[]', '[{"problem": "x"}]', '[{"severity": "bad", "problem": "x"}]', "nonsense"):
            path.write_text(wrong)
            with self.subTest(wrong), self.assertRaises(SystemExit):
                self.call("add", "a title", path, k)
        path.write_text(json.dumps([{"severity": "blocker", "problem": "a save of 0.209.0 is refused"}, {"severity": "minor", "problem": "a typo"}]))
        with self.assertRaises(SystemExit):
            self.call("add", "a title", path, "nobody")
        self.assertEqual(self.call("add", "upgrade fails", path, k), ("r-01\n", 0))
        p = flow.load()["packages"]["r-01"]
        self.assertEqual((p["title"], [x["severity"] for x in p["findings"]], p["packages"]), ("upgrade fails", ["blocker", "minor"], [k]))
        l = self.take("port-a.1", 0)
        self.assertEqual((l["role"], l["ids"]), ("fix", ["r-01"]), "before the captures and the builds")
        with flow.change() as s:
            text = flow.variables(s, l, False)
        self.assertIn("a save of 0.209.0 is refused", text["findings"])
        self.assertIn(k, json.loads(text["package"]))
        self.assertIn("flow.py add TITLE", flow.__doc__)

    def test_an_unchecked_answer_is_no_finding(self):
        """"VERDICT: not checked" means that the other model did not look: the package stays "not cross-checked" and nobody checks findings that do not exist."""
        self.begin()
        k = plan.cfg["order"][0]
        flow.write(ROOT / "gpt/out" / f"diff-{k}.md", "VERDICT: not checked. The limit is kept.")
        flow.write(ROOT / "gpt/out" / f"brief-{k}.md", "VERDICT: not checked.")
        with flow.change() as s:
            s["packages"] = {k: {"state": "merged", "merged": 1, "branch": "", "base": self.base, "commit": self.base}}
            m = flow.machine()
            self.assertIsNone(flow.take_confirm(s, m))
            self.assertEqual(flow.unchecked(s), [k])
            s["packages"] = {}
            self.assertIsNone(flow.take_settle(s, m))

    def test_a_track_that_waits_stays_alive(self):
        """The place that looks for tasks gives the sign of life of its track, so that "up" does not start a second one."""
        self.begin()
        self.start("port-a")
        for _ in range(5):
            self.now += 600
            self.call("wait", "port-a.1", 0)
        self.assertNotIn("port-a", [a["name"] for a in json.loads(self.call("up")[0])])

    def test_the_last_train_takes_what_is_accepted(self):
        """After last_train no train runs. So a few accepted packages must not wait for more when the usual wait would pass that time."""
        plan.cfg["flow"]["last_train"] = "2026-12-24T22:15+09:00"
        self.begin()
        when = lambda text: flow.datetime.datetime.fromisoformat(f"2026-12-24T{text}+09:00").timestamp()
        with flow.change() as s:
            s["packages"] = {k: {"state": "accepted", "accepted": when("21:50"), "commit": s["trunk"]} for k in plan.cfg["order"][:2]} | {"x": {"state": "review"}}
            s["trained"] = when("21:50")
        train = lambda text: flow.take_train(flow.load(), flow.machine() | {"now": when(text), "ahead": {}})
        self.assertIsNone(train("21:52"))
        self.assertEqual(len(train("21:56")["ids"]), 2)

    def test_a_refused_branch_waits_for_a_change(self):
        """A train that refuses a branch must not get it again at once: the run would never end. A new commit on the branch or the trunk offers it again."""
        self.begin()
        self.start("trunk")
        branch = "crt-port/wave-02"
        self.git.refs[branch] = self.git.commit("crt-port/trunk")
        self.now += 3600
        train = self.take("trunk.1")
        self.assertIn(branch, train["take"])
        self.finish(train, report("train", commit=train["base"], merged=[], rejected=[{"id": b, "reason": "red"} for b in train["take"]]))
        self.now += 3600
        offered = lambda: flow.offered(flow.load(), flow.machine())
        self.assertEqual(offered(), {})
        self.assertIsNone(self.take("trunk.1"))
        self.assertIn("refused by a train", self.call("status")[0])
        self.git.refs[branch] = self.git.commit(branch)
        self.assertIn(branch, offered())

    def test_only_the_reviewed_commit_reaches_the_trunk(self):
        """A commit that reaches the branch of a package after its review must not come into the trunk with the train. The train is told the reviewed commit."""
        self.begin()
        self.start("port-a")
        self.start("review-a")
        self.start("trunk")
        l = self.builder()
        k = l["ids"][0]
        self.to_review(l)
        self.review(k)
        with flow.change() as s:
            s["leases"] = {}
            s["packages"] = {k: s["packages"][k]}
        train = self.take("trunk.1")
        reviewed = flow.load()["packages"][k]["commit"]
        with flow.change() as s:
            self.assertIn(reviewed, flow.variables(s, train, False)["findings"])
        late = self.git.refs[l["branch"]] = self.git.commit(reviewed)
        tip = self.git.commit(train["base"], late)
        flow.write(flow.RUN / "verify" / f"{tip}.json", json.dumps({"passed": True}))
        out, code = self.finish(train, report("train", commit=tip, merged=[k]))
        self.assertEqual(code, 1)
        self.assertIn("no review has read", out)
        self.assertEqual(self.finish(train, report("train", commit=self.merge(train, [k]), merged=[k]))[1], 0, "the reviewed commit")

    def test_a_train_always_gets_its_orders(self):
        """A package that was once sent back keeps its old findings. A train of such a package must still be told what to merge and at which commit, so the text is rendered and read."""
        self.begin()
        self.start("trunk")
        self.git.refs["crt-port/wave-02"] = self.git.commit("crt-port/wave-02")
        k = plan.cfg["order"][0]
        with flow.change() as s:
            s["packages"] = {k: {"state": "accepted", "accepted": 1, "branch": "b", "base": self.base, "commit": s["trunk"], "round": 2, "files": [], "findings": [bad("OLD REVIEW FINDING")]}}
        train = self.take("trunk.1")
        text = flow.variables(flow.load(), train, False)["findings"]
        self.assertNotIn("OLD REVIEW FINDING", text)
        said = json.loads(text)
        self.assertEqual((said["first merge these"], said["merge these commits"]), (train["take"], {k: flow.load()["trunk"]}))

    def wait(self, run, *places):
        return json.loads(self.call("wait", run, *places)[0].splitlines()[-1])

    def test_wait(self):
        """One agent looks for all free places. Each place gets a task of its own that nobody else can take, and only tasks of its own track count."""
        self.begin()
        self.room = 38
        for name in ("port-a", "port-b", "review-a"):
            self.start(name)
        got = self.wait("port-a.1", 7, 3, *range(8, 15))
        names = got["next"].split(", ")
        self.assertEqual((got["state"], got["more"], len(names)), ("go", 8, 9), "8 builds and the captures")
        leases = flow.load()["leases"].values()
        self.assertEqual([flow.name_of(next(l for l in leases if l["place"] == p)) for p in (7, 3)], names[:2])
        self.assertEqual({l["role"] for l in leases}, {"build", "capture"})
        self.assertEqual(self.wait("port-a.1", 7, 3, 15)["next"], ", ".join(names[:2]), "an agent that died after it had reserved them loses nothing")
        self.assertEqual(json.loads(self.call("task", "port-b.1", 0)[0])["state"], "wait", "a place without a task does not hold an agent")
        for p in (7, 3):
            self.assertTrue(self.call("task", "port-a.1", p)[0].startswith("COMMON"))
        self.assertIn("Nothing is ready yet", self.call("wait", "review-a.1", 0, 1)[0])
        l = next(l for l in leases if l["role"] == "build")
        plan.cfg["flow"]["second_review"] = None
        self.to_review(l)
        self.assertEqual(self.wait("review-a.1", *range(16)), {"state": "go", "next": f"review:{l['ids'][0]}", "more": 0, "note": ""})
        for _ in range(flow.CALLS - 1):
            self.call("wait", "review-a.1", 1, 2)
        self.assertEqual(self.wait("review-a.1", 2, 1)["state"], "wait", "after some calls another agent goes on")
        self.assertEqual(self.wait("port-a.0", 1)["state"], "stop")

    def test_no_task_without_a_track(self):
        """When all tracks of a kind are dead, status and the waiting agents of the others say so. A review goes to the trunk meanwhile."""
        self.begin()
        for name in ("port-a", "review-a", "trunk"):
            self.start(name)
        with flow.change() as s:
            for k, state in zip(plan.cfg["order"], ("review", "fixing")):
                s["packages"][k] = {"state": state, "branch": "b", "base": self.base, "commit": self.base, "round": 0, "second": "done"}
        self.assertNotIn("NOBODY", self.call("status")[0])
        self.now += 1300
        self.assertEqual(self.take("trunk.1")["role"], "review")
        out = self.call("status")[0]
        self.assertIn(f"NOBODY TAKES fix:{plan.cfg['order'][1]}: start a port track", out)
        self.assertNotIn("NOBODY TAKES review", out)
        for _ in range(flow.CALLS - 1):
            self.call("wait", "trunk.1", 1)
        self.assertIn("no living track takes fix:", self.wait("trunk.1", 1)["note"])

    def test_nobody_ends_too_early(self):
        """A GPT finding that waits for its check can still become a repair. The port tracks stay until then, or nobody would make it."""
        self.begin()
        self.git.refs["crt-port/trunk"] = self.git.refs["crt-port/wave-02"]
        for name in ("port-a", "review-a"):
            self.start(name)
        with flow.change() as s:
            s["packages"] = {k: {"state": "merged", "merged": 1, "branch": "", "base": self.base, "commit": self.base, "gpt": "ok", "second": "done"} for k in plan.cfg["order"]}
            k = plan.cfg["order"][0]
            del s["packages"][k]["gpt"]
        self.assertEqual(self.wait("port-a.1", 0)["state"], "end")
        flow.write(ROOT / "gpt/out" / f"diff-{k}.md", "VERDICT: 1 problems")
        self.assertIn("Nothing", self.call("wait", "port-a.1", 0)[0])
        l = self.take("review-a.1")
        self.assertEqual(l["role"], "confirm")
        self.finish(l, report("confirm", confirmed=[bad("true")]))
        self.assertEqual(self.wait("port-a.1", 0)["next"], "fix:r-01")

    def hard(self):
        """Packages that opus_build "hard" gives to the review tracks: some of the plan, because only a few have briefs here."""
        for k in plan.cfg["order"]:
            flow.write(ROOT / "briefs" / f"{k}.md", "Deferred: read the source" if len(k) % 2 else "# Brief\nrules")
        return {k for k in plan.cfg["order"] if len(k) % 2 and (plan.pk[k]["risk"] == "high" or plan.pk[k]["size"] == "L")}

    def test_opus_build(self):
        """The owner can give the hard packages without a brief to the review tracks and back while they are in work: whoever has one ends it, and the next task goes by the new word."""
        hard = self.hard()
        self.begin()
        self.assertTrue(hard)
        self.assertEqual({flow.builder(k) for k in plan.pk}, {"port"})
        for name in ("port-a", "port-b", "review-a", "trunk"):
            self.start(name)
        k = next(k for k in hard if not flow.survey(flow.load())[k])
        with flow.change() as s:
            s["packages"][k] = {"state": "building", "branch": "b", "base": self.base, "round": 0, "tries": 0, "started": self.now}
        old = self.builder()
        self.assertEqual(old["ids"], [k])
        plan.cfg["flow"]["opus_build"] = "hard"
        self.assertEqual({k for k in plan.cfg["order"] if flow.builder(k) == "review"}, hard)
        self.assertEqual(self.take("port-a.1", old["place"])["token"], old["token"], "it stays with its agent")
        self.assertFalse([l for n in range(16) if (l := self.take("review-a.1", n)) and (l["role"], l["ids"]) == ("build", [k])])
        self.assertLessEqual(sum(l["role"] == "build" for l in flow.load()["leases"].values() if l["run"] == "review-a.1"), 8, "half of the places stay for reviews")
        self.to_review(old)
        with flow.change() as s:
            s["packages"][k] |= {"state": "fixing", "findings": []}
            s["leases"] = {}
        self.assertNotEqual((self.take("port-a.1", 5) or {"ids": []})["ids"], [k])
        self.assertIsNone(flow.take_fix(flow.load(), flow.machine()))
        fix = self.take("review-a.1", 3)
        self.assertEqual((fix["role"], fix["ids"]), ("fix", [k]))
        plan.cfg["flow"]["opus_build"] = "none"
        self.assertEqual(self.finish(fix, report("fix", status="partial"))[1], 0)
        with flow.change() as s:
            s["leases"] = {}
        self.assertNotIn(k, [k for n in range(16) if (l := self.take("review-a.1", n)) and l["role"] in ("build", "fix") for k in l["ids"]])
        fix = self.take("port-b.1", 3)
        self.assertEqual((fix["role"], fix["ids"]), ("fix", [k]))

    def test_hard_packages_get_a_lane(self):
        """The limit of building lanes counts for both kinds of track. A port place that ends a build leaves the lane to a hard package that comes first, unless no review track lives."""
        self.begin()
        self.room = 38
        plan.cfg["flow"]["opus_build"] = "hard"
        for name in ("port-a", "review-a"):
            self.start(name)
        ready = [k for k, why in flow.survey(flow.load()).items() if not why]
        self.hard()
        first = ready[0]
        plan.pk[first] |= {"risk": "high", "native_capture": "none"}
        self.addCleanup(self.load)
        flow.write(ROOT / "briefs" / f"{first}.md", "Deferred: x")
        others = [k for k in ready[1:] if k != first][:7]
        with flow.change() as s:
            for k in others:
                s["packages"][k] = {"state": "building", "branch": "b", "base": self.base, "round": 0, "tries": 0, "started": self.now}
                s["leases"][k] = {"token": k, "run": "port-a.1", "place": len(s["leases"]) + 20, "role": "build", "ids": [k], "lane": "", "at": self.now, "given": self.now, "tries": 1}
        m = flow.machine()
        self.assertEqual(flow.may_start(flow.load(), m), "")
        self.assertIsNone(flow.take_build(flow.load(), m))
        self.assertEqual(flow.take_hard(flow.load(), m)["ids"], [first])
        os.utime(flow.RUN / "seen/review-a.1", (1, 1))
        self.assertNotEqual((flow.take_build(flow.load(), m) or {"ids": [first]})["ids"], [first], "nobody waits for a dead track")

    def test_history(self):
        """status shows whether the work passes the reviews: ended tasks per role, and the reviews until the first acceptance, apart for packages with and without a brief."""
        self.begin()
        for name in ("port-a", "review-a"):
            self.start(name)
        for refused in (0, 2):
            l = self.builder()
            k = l["ids"][0]
            self.to_review(l)
            for _ in range(refused):
                self.review(k, accept=False, problems=[bad("x")])
                fix = next(l for n in range(30, 60) if (l := self.take("port-a.1", n)) and l["ids"] == [k])
                self.assertEqual(fix["role"], "fix")
                self.to_review(fix)
            if refused:
                self.assertIn(f"not accepted after 2 reviews or more: {k} (2)", self.call("status")[0])
            self.review(k)
            flow.write(ROOT / "briefs" / f"{k}.md", "a brief that came later changes nothing")
        out = self.call("progress")[0]
        for text in ("2 fix", "4 review", "2 build", "(2 of 4 reviews sent the package back)", "reviews until acceptance, port track, without a brief: 1 packages after 1, 1 packages after 3; mean 2.0"):
            self.assertIn(text, out)
        self.assertNotIn("not accepted after", out)

    def test_trunk_keeps_a_place(self):
        """Even when every place of the trunk could help with reviews, one stays free for the next train."""
        self.begin()
        self.start("trunk", "--places", "3")
        with flow.change() as s:
            for k in plan.cfg["order"][:9]:
                s["packages"][k] = {"state": "review", "branch": "b", "base": self.base, "commit": self.base, "round": 0}
        self.assertEqual([bool(self.take("trunk.1", n)) for n in range(3)], [True, True, False])
        with flow.change() as s:
            for k in plan.cfg["order"][4:9]:
                s["packages"][k] |= {"state": "accepted", "accepted": self.now}
        self.assertEqual(self.take("trunk.1", 2)["role"], "train")

    def test_progress(self):
        """58.1 % with nothing merged after wave 2, 100 % with the 500 points of the plan, and the points per hour lead to the forecast."""
        self.assertEqual(sum(flow.size(k) for k in plan.cfg["order"]), flow.START_LOAD)
        plan.cfg["flow"]["last_train"] = "2026-12-24T22:15+09:00"
        self.begin()
        self.assertIn("progress 58.1 % (0 of 500 points", self.call("progress")[0])
        self.now += 3600
        with flow.change() as s:
            s["packages"] = {k: {"state": "merged", "merged": self.now, "second": "done"} for k in plan.cfg["order"][:10]}
        load = sum(flow.size(k) for k in plan.cfg["order"][:10])
        out = self.call("progress")[0]
        self.assertIn(f"last 3 h: 10.0 packages and {load:.1f} points per hour", out)
        self.assertIn(f"expected at the deadline: {min(100, flow.percent(load + load * 27.25)):.0f} %", out)
        with flow.change() as s:
            s["packages"] = {k: {"state": "merged", "merged": self.now, "second": "done"} for k in plan.cfg["order"]}
        self.assertIn("progress 100.0 % (500 of 500 points, 272 packages)", self.call("progress")[0])
        self.call("status")
        self.call("startable")

    def test_notes_reach_the_package_they_name(self):
        """What an author leaves to another package, by its id in left_out or in the summary, is shown to the author of that one, and only to that one."""
        s = {"packages": {"veh-noise": {"state": "merged", "report": {"left_out": ["Imported speakers (b-vehicle-parts)."], "summary": "Horns work. veh-rack must add carried parts; b-vehicle-parts calls noise::play. Done."}},
                          "veh-rack": {"state": "building"}, "veh-rack-two": {"state": "todo", "report": {"left_out": None, "summary": None}}}}
        self.assertEqual([r["note"] for r in flow.handed(s, "veh-rack")], ["veh-rack must add carried parts;"])
        self.assertEqual(flow.handed(s, "b-vehicle-parts"), [{"from": "veh-noise", "state": "merged", "note": n} for n in ("Imported speakers (b-vehicle-parts).", "b-vehicle-parts calls noise::play.")])
        self.assertEqual([flow.handed(s, k) for k in ("veh-noise", "vehicle-parts", "veh-rack-two")], [[], [], []])

    def test_role_texts(self):
        """Every variable that a role text uses exists. An unknown one would reach the agents as "$name"."""
        flow.ROLES = HERE.parent / "roles"
        if not flow.ROLES.exists():
            self.skipTest("no role texts yet")
        self.begin()
        self.start("port-a")
        l = self.builder()
        with flow.change() as s:
            known = flow.variables(s, l, True)
        for path in flow.ROLES.glob("*.md"):
            with self.subTest(path.name):
                flow.string.Template(path.read_text()).substitute(known)

    def test_real_git(self):
        """One package from its branch to the trunk with real git, because the other tests use a false one."""
        repo = ROOT / "repo"
        repo.mkdir()
        flow.git, flow.REPO = REAL["git"], repo
        self.addCleanup(setattr, flow, "REPO", flow.HERE.parent.parent)
        run = lambda *words, at=repo: flow.git(*words, at=at)
        run("init", "-q", "-b", "rusty-twilight")
        for key, value in (("user.name", "t"), ("user.email", "t@t")):
            run("config", key, value)
        run("commit", "-q", "--allow-empty", "-m", "start")
        run("switch", "-q", "-c", "side")
        run("commit", "-q", "--allow-empty", "-m", "x")
        run("switch", "-q", "-c", "crt-port/wave-02", "rusty-twilight")
        run("merge", "-q", "--no-ff", "-m", "merge: b-corpses into port wave 02", "side")
        run("switch", "-q", "--detach")
        with contextlib.redirect_stdout(io.StringIO()) as out:
            flow.init("crt-port/wave-02", 3)
        self.assertIn("b-corpses", flow.load()["landed"])
        self.call("landed", *WAVE_2)
        self.start("port-a")
        self.start("review-a")
        self.start("trunk")
        l = self.builder()
        k = l["ids"][0]
        run("worktree", "add", "-q", "-b", l["branch"], l["lane"], l["base"])
        path = pathlib.Path(l["lane"])
        (path / "a").write_text("1")
        self.assertIn("uncommitted", self.finish(l, report("build"))[0])
        run("add", "a", at=path)
        run("commit", "-q", "-m", "a", at=path)
        head = run("rev-parse", "HEAD", at=path)
        flow.write(flow.RUN / "ready" / f"{k}.json", json.dumps({"commit": head, "passed": True}))
        self.assertEqual(self.finish(l, report("build"))[1], 0)
        self.review(k)
        with flow.change() as s:  # nobody else works, so the train need not wait for more packages
            s["leases"] = {}
            s["packages"] = {k: s["packages"][k]}
            self.assertEqual((s["packages"][k]["files"], s["packages"][k]["state"]), (["a"], "accepted"))
        train = self.take("trunk.1")
        run("worktree", "add", "-q", "-b", train["branch"], train["lane"], train["base"])
        run("merge", "-q", "--no-ff", "-m", "m", l["branch"], at=train["lane"])
        tip = run("rev-parse", "HEAD", at=train["lane"])
        self.assertIn("no green verify", self.finish(train, report("train", commit=tip, merged=[k]))[0])
        flow.write(flow.RUN / "verify" / f"{tip}.json", json.dumps({"passed": True}))
        self.assertEqual(self.finish(train, report("train", commit=tip, merged=[k]))[1], 0)
        self.assertEqual((run("rev-parse", flow.TRUNK), self.made, flow.load()["trunk"]), (tip, [tip], tip))

    # --- the whole run ---

    def work(self, l, luck):
        """The result of a simulated agent."""
        role, ids = l["role"], l["ids"]
        if role in ("build", "fix"):
            self.write_code(l)
            return report(role) if luck.random() > .03 else report(role, status="partial")
        if role in ("review", "second"):
            no = luck.random() < (.35 if role == "review" else .1)
            return report(role, accept=not no, problems=[bad("wrong")] if no else [bad("small", "minor")])
        if role == "confirm":
            return report(role, confirmed=[bad("true")]) if luck.random() < .3 else report(role, refuted=[{"finding": "x", "evidence": "y"}])
        if role == "train":
            if luck.random() < .1:
                return report(role, status="partial")
            out = {k for k in ids if luck.random() < .06}
            while late := {k for k in ids if k not in out and set(flow.entry(k).get("finish_after", [])) & out}:
                out |= late
            done = [k for k in ids if k not in out]
            return report(role, commit=self.merge(l, done), merged=done, rejected=[{"id": k, "reason": "red"} for k in sorted(out)])
        if role == "play":
            no = luck.random() < .3
            s = flow.load()
            return report(role, passed=not no, failures=[bad("fails", package=s["tasks"][ids[0]]["packages"][0])] if no else [])
        if role == "capture":
            return report(role, captures=[{"package": k, "passed": True, "path": "", "measured": "5"} for k in ids])
        return report(role)

    def invariants(self, s):
        """No two packages in work own one file or belong to a pair that must stay apart."""
        working = [k for k in flow.in_state(s, *flow.WORKING) if not k.startswith("r-")]
        owner = {}
        for k in working:
            for f in plan.writes(plan.pk[k]) - set(plan.pk[k].get("regions", {})):
                self.assertNotIn(f, owner, f"{k} and {owner.get(f)}")
                owner[f] = k
        for a, b in plan.cfg["apart"]:
            self.assertFalse(a in working and b in working, (a, b))
        tasks = [(l["role"], k) for l in s["leases"].values() for k in l["ids"]]
        self.assertEqual(len(tasks), len(set(tasks)), "each task has one agent")
        self.assertLessEqual(sum(l["role"] == "train" for l in s["leases"].values()), 1)

    def test_whole_plan(self):
        """Four tracks work through the real plan. Agents die at random, and once all die together. The owner changes opus_build twice. Each package merges exactly once and in order."""
        luck, minutes = random.Random(5), {"build": 60, "fix": 30, "review": 12, "train": 25, "capture": 30}
        self.room = 85
        hard = self.hard()
        self.begin()
        for k in list(plan.cfg["order"])[::3]:  # some briefs and changes have findings of the other model
            flow.write(ROOT / "gpt/out" / f"brief-{k}.md", "VERDICT: 2 problems")
            flow.write(ROOT / "gpt/out" / f"diff-{k}.md", "VERDICT: ok" if len(k) % 2 else "VERDICT: 3 problems")
        # As in crt-port-flow.js: of the places without a task ("parked") only one has an agent, which looks for all of them.
        beat, restarted, late, held, parked, looking, ended = [], False, None, {}, {}, set(), collections.Counter()
        steps, decided, done, agents = 0, set(), {}, collections.Counter()
        then = lambda wait, what, run, place: heapq.heappush(beat, (self.now + wait, luck.random(), what, run, place))

        def look(run):
            if parked[run] and run not in looking:
                looking.add(run)
                then(5, "look", run, parked[run].pop(0))

        def tracks():
            for a in json.loads(self.call("up")[0]):
                parked[a["run"]] = list(range(a["places"]))
                look(a["run"])

        def decide():  # the main session looks at the parked packages now and then
            waiting = sorted(flow.in_state(flow.load(), "parked"))
            for k in waiting:
                self.call("unpark", k)
            decided.update(waiting)
            return waiting

        def after(run, place, state):
            """What the script does with the answer of an agent."""
            if state == "go":
                then(5, "task", run, place)
            elif state == "wait":
                parked[run].append(place)
            else:
                self.assertEqual(state, "end")
                ended[run] += 1
                if ended[run] > 1:
                    parked[run].clear()
            look(run)
        tracks()
        while True:
            if not beat:
                if not decide():
                    break
                self.now += 1300  # until then "up" takes the tracks for living ones
                tracks()
            self.now, _, what, run, place = heapq.heappop(beat)
            hour = (self.now - 1798016400) / 3600
            if hour > 100:
                s = flow.load()
                self.fail(f"everybody waits: {[l for l in s['leases'].values()]} { {k: p for k, p in s['packages'].items() if p['state'] != 'merged'} } {flow.unserved(s, flow.machine())}"[:6000])
            plan.cfg["flow"]["opus_build"] = "hard" if 3 < hour < 12 or hour > 16 else "none"
            if not restarted and hour > 9:
                restarted = True
                late = next(l for l in held.values() if l["role"] == "build")
                for old in (beat, looking, held):
                    old.clear()
                self.assertEqual(self.call("up")[0], "[]\n", "all are alive")
                self.now += 1300
                tracks()
            elif what == "look":
                agents["look"] += luck.random() < .1  # one agent repeats the call ten times
                if luck.random() < .02:
                    then(30, "look", run, place)
                    continue
                out = self.call("wait", run, place, *parked[run])[0]
                if out.startswith("Nothing"):
                    then(260, "look", run, place)
                    continue
                got = json.loads(out)
                looking.remove(run)
                if got["state"] == "go":
                    self.assertEqual(len(got["next"].split(", ")), got["more"] + 1)
                for other in parked[run][:got["more"]]:
                    then(5, "task", run, other)
                del parked[run][:got["more"]]
                after(run, place, got["state"])
            elif what == "task":
                out, _ = self.call("task", run, place)
                new = flow.holds(flow.load(), run, place)
                if not new:
                    agents["for nothing"] += 1
                    after(run, place, json.loads(out)["state"])
                    continue
                kind = run.split("-")[0].split(".")[0]
                done[kind, new["role"]] = done.get((kind, new["role"]), 0) + 1
                if new["role"] in ("build", "fix") and kind != "port":
                    self.assertIn(new["ids"][0], hard)
                held[run, place] = new
                wait = 60 * minutes.get(new["role"], 10) * luck.uniform(.5, 2)
                if luck.random() > .02:  # its lane commands are signs of life; without them somebody else gets the task
                    os.utime(flow.RUN / "seen" / new["token"], (self.now + wait,) * 2)
                then(wait, "done", run, place)
            elif luck.random() < .04:  # the agent died, and another one asks for the same place
                then(200, "task", run, place)
            else:
                l = held.pop((run, place))
                got, code = self.finish(l, self.work(l, luck))
                self.assertEqual(code, 0, got)
                steps += 1
                if steps % 5 == 0:
                    self.invariants(flow.load())
                if steps % 200 == 0:
                    decide()
                after(run, place, got["state"])
        self.assertLess(agents["for nothing"], steps / 50, "every other agent has a task")
        self.assertLess(agents["look"], steps / 2)
        s = flow.load()
        self.assertEqual({role for kind, role in done if kind == "port"}, {"build", "fix", "capture"})
        self.assertEqual({role for kind, role in done if kind == "review"}, {"build", "fix", "review", "confirm", "settle", "second"})
        self.assertLessEqual({role for kind, role in done if kind == "trunk"}, {"train", "play", "review", "confirm", "settle", "second"})
        left = {k: p["state"] for k, p in s["packages"].items() if p["state"] != "merged"}
        self.assertEqual(left, {})
        events = [json.loads(line) for line in (flow.RUN / "events.jsonl").read_text().splitlines()]
        when = {}
        for n, e in enumerate(events):
            if e["what"] == "merged" and not e["id"].startswith("r-"):
                self.assertNotIn(e["id"], when, "merged twice")
                when[e["id"]] = n, e["commit"]
        need = lambda k: set(plan.pk[k]["needs"]) | set(plan.pk[k].get("finish_after", []))
        self.assertEqual({k for k in plan.cfg["order"] if k not in when}, {k for k in plan.cfg["order"] if need(k) & plan.status("hold")})
        for k, (n, commit) in when.items():
            for before in need(k) & set(plan.cfg["order"]):
                self.assertTrue(when[before][0] < n or when[before][1] == commit, f"{before} must merge before {k}")
        self.assertEqual(self.finish(late, report("build"))[0]["state"], "stop", "an agent of the run before the restart")
        self.assertEqual(self.call("up")[0], "[]\n", "nothing is left to start")
        self.assertFalse([r for r in self.git.refs if "release" in r], "no release is cut")
        print(f"\nsimulated: {len(when)} packages in {(self.now - 1798016400) / 3600:.0f} h, {len(decided)} were parked and decided, {steps} tasks, {dict(agents)} other agents, {s['dead']} died")


if __name__ == "__main__":
    unittest.main()
