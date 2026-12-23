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
WAVE_2 = sorted(plan.status("todo") - set(plan.cfg["order"]))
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
        if cmd == "for-each-ref":
            return "\n".join(r for r in self.refs if r.startswith("crt-port/release-"))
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
             "check": "not_run failures", "capture": "captures", "settle": "changed open", "docs": ""}
    same = {"fix": "build", "second": "review", "play": "check"}
    return {"status": "complete", "summary": "", "commit": "", "tests": "", "text_ko": "", "gpt": "missing", "accept": True, "passed": True} | {k: [] for k in lists[same.get(role, role)].split()} | more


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
        for role in "COMMON build fix review second confirm train capture settle docs play check-tests check-saves check-diff".split():
            (flow.ROLES / f"{role}.md").write_text(f"{role} $id $x\n")
        plan.load()
        self.load, plan.load = plan.load, lambda: None  # so that a test can change the policy
        plan.cfg["flow"] |= {"models": {"port": "sonnet"}, "opus_build": "none", "width_max": 48, "last_cut": None, "last_start": None, "last_train": None}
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
        s, start = flow.load(), l["base"]
        if l.get("cut"):
            self.git.refs[l["cut"]["branch"]] = start
            start = self.git.commit(start)
        tip = self.git.commit(start, *l["take"].values(), *(s["packages"][k]["commit"] for k in ids))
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
        self.assertIn("VERDICT", (ROOT / "gpt/in" / f"diff-{k}.md").read_text())
        review = self.take("review-a.1")
        self.assertEqual((review["role"], review["ids"]), ("review", [k]))
        self.assertIn("exactly when", self.finish(review, report("review", problems=[bad("x")]))[0])
        got, _ = self.finish(review, report("review", accept=False, problems=[bad("x")]))
        self.assertNotIn("fix", got["next"], "a review track never repairs")
        fix = self.take("port-a.1", 15)
        self.assertEqual((fix["role"], fix["ids"]), ("fix", [k]))

    def test_late_findings(self):
        """An answer of the other model after the review gets its own check. A true finding sends an accepted package back and makes a repair of a merged one."""
        self.begin()
        self.start("port-a")
        self.start("review-a")
        self.start("trunk")
        packages = {}
        for state in ("accepted", "merged"):
            l = self.builder()
            packages[state] = l["ids"][0]
            self.to_review(l)
            self.review(l["ids"][0])
        train = self.take("trunk.1") or self.fail("no train")
        self.finish(train, report("train", commit=self.merge(train, [packages["merged"]]), merged=[packages["merged"]],
                                  rejected=[{"id": k, "reason": "red"} for k in train["ids"] if k != packages["merged"]]) if len(train["ids"]) > 1 else report("train", status="partial"))
        with flow.change() as s:
            s["packages"][packages["accepted"]] |= {"state": "accepted", "accepted": self.now}
            s["packages"][packages["merged"]] |= {"state": "merged", "merged": self.now}
        for k in packages.values():
            flow.write(ROOT / "gpt/out" / f"diff-{k}.md", "VERDICT: 1 problems\n")
        for _ in packages:
            l = next(l for n in range(20, 40) if (l := self.take("review-a.1", n)) and l["role"] == "confirm")
            self.assertEqual((l["branch"], l["base"]), ("", flow.load()["packages"][l["ids"][0]]["commit"]))
            self.finish(l, report("confirm", confirmed=[bad("true"), bad("little", "minor")]))
        s = flow.load()
        self.assertEqual(s["packages"][packages["accepted"]]["state"], "fixing")
        self.assertEqual(s["packages"][packages["merged"]]["state"], "merged")
        self.assertEqual([p["title"] for k, p in s["packages"].items() if k.startswith("r-")], [f"{packages['merged']}: GPT finding, confirmed"])
        self.assertEqual(len(s["minor"]), 2)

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
        """Near the deadline no new package starts that could not merge any more, the last hour for a cut makes one release, and then no train runs."""
        plan.cfg["flow"] |= {"last_cut": "2026-12-24T19:30+09:00", "last_start": "2026-12-24T21:00+09:00", "last_train": "2026-12-24T22:15+09:00"}
        self.begin()
        when = lambda text: flow.datetime.datetime.fromisoformat(f"2026-12-24T{text}+09:00").timestamp()
        may = lambda text: flow.may_start(flow.load(), flow.machine() | {"now": when(text)})
        self.assertEqual(may("19:00"), "")
        self.assertIn("last train", may("19:30"))
        with flow.change() as s:
            s["packages"] = {f"x{i}": {"state": "accepted", "started": 1, "accepted": 1200} for i in range(3)}
        self.assertEqual(may("20:50"), "", "packages take 20 minutes here")
        self.assertIn("last train", may("21:01"))
        with flow.change() as s:
            s["packages"] = {plan.cfg["order"][0]: {"state": "merged", "merged": 1}}
        cut = lambda text: flow.cut_due(flow.load(), flow.machine() | {"now": when(text)})
        self.assertIsNone(cut("19:00"))
        self.assertEqual((cut("19:31")["version"], cut("19:31")["gates"]), ("0.210.0", ["F_SITE_WORK"]))
        with flow.change() as s:
            s["last_cut"] = True
        self.assertIsNone(cut("20:00"))

    def test_release(self):
        """A cut happens while other packages are in work. Failures become repairs on the release branch, the failed checks run again, then the documents follow."""
        self.begin()
        plan.cfg["flow"]["release_min"] = 2
        self.start("port-a")
        self.start("review-a")
        self.start("trunk")
        for k in plan.cfg["order"][:2]:
            with flow.change() as s:
                s["packages"][k] = {"state": "merged", "merged": self.now, "branch": "", "base": self.base, "commit": s["trunk"], "round": 1, "files": [], "report": report("build")}
        inwork = self.builder()
        train = self.take("trunk.1")
        self.assertEqual((train["role"], train["cut"]["release"], train["cut"]["branch"], train["cut"]["ids"]), ("train", 3, "crt-port/release-3", sorted(plan.cfg["order"][:2])))
        got, _ = self.finish(train, report("train", commit=self.merge(train, [])))
        s = flow.load()
        self.assertEqual((s["wave"], s["release"]["round"], got["next"]), (4, 0, "check:release-3-tests"))
        self.assertEqual(s["packages"][inwork["ids"][0]]["state"], "building")
        first = [self.take("trunk.1", n) for n in range(6)]
        self.assertEqual({l["ids"][0] for l in first}, {f"release-3-{x}" for x in ("tests", "saves", "diff-1", "diff-2", "diff-3", "diff-4")})
        self.assertEqual({l["base"] for l in first}, {s["release"] and self.git.refs["crt-port/release-3"]})
        for l in first:
            no = l["ids"][0].endswith("saves")
            self.finish(l, report("check", passed=not no, failures=[bad("lost", package="unknown")] if no else [bad("ugly", "minor", package="unknown")]))
        self.assertFalse([l for l in flow.load()["leases"].values() if l["ids"] == ["r-01"]], "the trunk does not repair")
        l = self.take("port-a.1", 9)
        self.assertEqual(l["ids"], ["r-01"])
        self.assertEqual((l["role"], l["base"]), ("fix", self.git.refs["crt-port/release-3"]))
        self.to_review(l)
        old = self.git.refs["crt-port/release-3"]
        self.review("r-01")
        self.assertIn(old, self.git.above[self.git.refs["crt-port/release-3"]] - {self.git.refs["crt-port/release-3"]}, "the repair is on the release branch")
        s = flow.load()
        self.assertEqual({k for k, t in s["tasks"].items() if t["round"] == 1}, {"release-3-saves-again-1", "release-3-tests-again-1"} | ({"release-3-play-again-1"} if len(s["tasks"]) > 8 else set()))
        while flow.load()["release"]:
            open_ = [l for l in flow.load()["leases"].values() if l["role"] in ("check", "play", "docs")] or [l for n in range(11) if (l := self.take("trunk.1", n)) and l["role"] in ("check", "play", "docs")]
            self.assertTrue(open_)
            for l in open_:
                self.finish(l, report(l["role"]))
        s = flow.load()
        self.assertEqual((s["releases"][0]["open"], sorted(flow.in_state(s, "released") - {"r-01"})), ([], sorted(plan.cfg["order"][:2])))
        self.assertIn("crt-port/release-3", flow.ahead(), "the next train takes the repair into the trunk")

    def test_a_parked_repair_does_not_hold_the_release(self):
        """When the last repair of a release is parked, the checks go on without it. A parked repair of an old release comes back to the trunk, not to the release of that hour."""
        self.begin()
        self.git.refs["crt-port/release-3"] = self.git.commit("crt-port/trunk")
        with flow.change() as s:
            s["release"] = {"n": 3, "version": "", "branch": "crt-port/release-3", "ids": [], "base": self.base, "round": 0, "state": "checks", "open": []}
            s["tasks"]["release-3-tests"] = {"role": "check", "part": "tests", "release": 3, "round": 0, "result": {"passed": False, "failures": [bad("x")], "not_run": []}}
            k = flow.add_repair(s, "x", [bad("x")], 3)
        self.call("park", k, "too hard")
        s = flow.load()
        self.assertEqual((s["release"]["round"], [n for n, t in s["tasks"].items() if "result" not in t]), (1, ["release-3-tests-again-1"]))
        p = s["packages"][k]
        self.assertTrue(flow.of_release(s, p))
        self.assertFalse(flow.of_release(s | {"release": s["release"] | {"n": 4}}, p))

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
        """A train that refuses a release branch must not get it again at once: the run would never end. A new commit on the branch or the trunk offers it again."""
        self.begin()
        self.start("trunk")
        self.git.refs["crt-port/release-3"] = self.git.commit("crt-port/trunk")
        self.now += 3600
        train = self.take("trunk.1")
        self.assertIn("crt-port/release-3", train["take"])
        self.finish(train, report("train", commit=train["base"], merged=[], rejected=[{"id": b, "reason": "red"} for b in train["take"]]))
        self.now += 3600
        offered = lambda: flow.offered(flow.load(), flow.machine())
        self.assertEqual(offered(), {})
        self.assertIsNone(self.take("trunk.1"))
        self.assertIn("refused by a train", self.call("status")[0])
        self.git.refs["crt-port/release-3"] = self.git.commit("crt-port/release-3")
        self.assertIn("crt-port/release-3", offered())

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

    def released(self, n=3, ids=(), files=()):
        """A release in its checks, with a branch of its own. The packages are merged."""
        self.git.refs[f"crt-port/release-{n}"] = self.git.commit("crt-port/trunk")
        with flow.change() as s:
            s["release"] = {"n": n, "version": "0.210.0", "branch": f"crt-port/release-{n}", "ids": list(ids), "base": self.base, "round": 0, "state": "checks", "open": []}
            for k in ids:
                s["packages"][k] = {"state": "merged", "merged": 1, "release": n, "branch": "", "base": self.base, "commit": s["trunk"], "files": list(files)}

    def test_a_blocked_repair_does_not_hold_the_release(self):
        """Every way in which a repair ends without a result must let the release go on: blocked, too many reviews and too many partial tries."""
        self.begin()
        for way in ("blocked", "rounds", "partial"):
            with self.subTest(way):
                self.released()
                with flow.change() as s:
                    s["tasks"] = {"release-3-tests": {"role": "check", "part": "tests", "release": 3, "round": 2, "result": {"passed": False, "failures": [], "not_run": []}}}
                    s["release"]["round"], s["packages"], s["leases"] = 2, {}, {}
                    k = flow.add_repair(s, "x", [bad("x")], 3)
                    p = s["packages"][k]
                    l = {"ids": [k], "role": "fix", "token": "t", "lane": ""}
                    if way == "blocked":
                        flow.after_build(s, l, report("fix", status="blocked"))
                    elif way == "partial":
                        for _ in range(3):
                            flow.after_build(s, l, report("fix", status="partial"))
                    else:
                        p |= {"state": "review", "round": 4}
                        flow.after_review(s, l | {"role": "review"}, report("review", accept=False, problems=[bad("y")]))
                    self.assertEqual(s["release"]["state"], "docs")
                    self.assertIn(k, s["release"]["open"][0]["what"])

    def test_the_play_is_part_of_the_release(self):
        """A release is not ready before its packages were played. What nobody could play is in its open points, in status and in the text for the documents."""
        self.begin()
        self.start("trunk")
        a, b = plan.cfg["order"][:2]
        self.released(ids=[a, b])
        with flow.change() as s:
            s["tasks"] = {"play-1-1": {"role": "play", "commit": s["trunk"], "packages": [a]},
                          "release-3-tests": {"role": "check", "part": "tests", "release": 3, "round": 0, "commit": s["trunk"], "packages": [a, b], "result": {"passed": True, "failures": [], "not_run": []}}}
            flow.advance_release(s)
            self.assertEqual(s["release"]["state"], "checks", "the play has not run")
            s["leases"]["t"] = {"role": "play", "ids": ["play-1-1"], "token": "t"}
            flow.give_up(s, s["leases"]["t"])
            self.assertEqual(s["release"]["state"], "docs")
            self.assertIn("play-1-1: three agents died", s["release"]["open"][0]["what"])
            text = flow.variables(s, {"role": "docs", "ids": ["release-3-docs"], "tries": 1, "token": "t", "lane": "", "base": self.base, "branch": ""}, False)["findings"]
        self.assertIn("play-1-1: three agents died", text)
        self.assertEqual(json.loads(text)["not played, because they change no file of the client"], [b])
        out = self.call("status")[0]
        self.assertIn("not played: play-1-1: three agents died", out)
        self.assertIn("open in 0.210.0 (1): not run: play-1-1", out)

    def test_a_step_of_an_earlier_round_stays_open(self):
        """A later round repeats only what failed. What another part could not run in an earlier round is still not run."""
        self.begin()
        self.released()
        with flow.change() as s:
            row = lambda part, round_, passed, *not_run: {"role": "check", "part": part, "release": 3, "round": round_, "result": {"passed": passed, "failures": [] if passed else [bad("x")], "not_run": list(not_run)}}
            s["tasks"] = {"a": row("saves", 0, True, "native saves"), "b": row("diff-1", 0, False, "old"), "c": row("diff-1", 1, True)}
            s["release"]["round"] = 1
            flow.advance_release(s)
            self.assertEqual([x["what"] for x in s["release"]["open"]], ["not run: native saves"])

    def test_a_known_fault_does_not_slip_into_a_release(self):
        """A confirmed blocker of a merged package delays the cut until its repair is merged. At the last hour the release is cut anyway and lists it."""
        plan.cfg["flow"] |= {"last_cut": "2026-12-24T19:30+09:00", "release_min": 1}
        self.begin()
        k = plan.cfg["order"][0]
        when = lambda text: flow.datetime.datetime.fromisoformat(f"2026-12-24T{text}+09:00").timestamp()
        with flow.change() as s:
            s["packages"] = {k: {"state": "merged", "merged": 1, "branch": "", "base": self.base, "commit": s["trunk"], "files": []}}
            flow.found(s, k, [bad("a stored value is refused")], "GPT finding, confirmed")
        cut = lambda text: flow.cut_due(flow.load(), flow.machine() | {"now": when(text)})
        self.assertIsNone(cut("10:00"))
        self.assertEqual(cut("19:31")["ids"], [k])
        self.released(ids=[k])
        with flow.change() as s:
            s["tasks"] = {}
            flow.advance_release(s)
            self.assertIn("a stored value is refused", s["release"]["open"][0]["what"])
            self.assertIn("r-01", s["release"]["open"][0]["what"])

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
            s["packages"] = {k: {"state": "released", "merged": 1, "branch": "", "base": self.base, "commit": self.base, "gpt": "ok", "second": "done"} for k in plan.cfg["order"]}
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
            s["packages"] = {k: {"state": "released", "merged": self.now} for k in plan.cfg["order"]}
        self.assertIn("progress 100.0 % (500 of 500 points, 272 packages); release-checked 100.0 %", self.call("progress")[0])
        self.call("status")
        self.call("startable")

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
            return report(role, confirmed=[bad("true")] if luck.random() < .3 else [])
        if role == "train":
            if luck.random() < .1:
                return report(role, status="partial")
            out = {k for k in ids if luck.random() < .06}
            while late := {k for k in ids if k not in out and set(flow.entry(k).get("finish_after", [])) & out}:
                out |= late
            done = [k for k in ids if k not in out]
            return report(role, commit=self.merge(l, done), merged=done, rejected=[{"id": k, "reason": "red"} for k in sorted(out)])
        if role in ("check", "play"):
            no = luck.random() < .3
            s = flow.load()
            return report(role, passed=not no, failures=[bad("fails", package=(s["tasks"][ids[0]].get("packages") or ["unknown"])[0])] if no else [])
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
        luck, minutes = random.Random(5), {"build": 60, "fix": 30, "review": 12, "train": 25, "check": 40, "capture": 30}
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
                self.fail(f"everybody waits: {[l for l in s['leases'].values()]} { {k: p for k, p in s['packages'].items() if p['state'] not in ('merged', 'released')} } {s['release']} {flow.unserved(s, flow.machine())}"[:6000])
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
        self.assertLessEqual({role for kind, role in done if kind == "trunk"}, {"train", "check", "play", "docs", "review", "confirm", "settle", "second"})
        left = {k: p["state"] for k, p in s["packages"].items() if p["state"] not in ("merged", "released")}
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
        self.assertGreaterEqual(len(s["releases"]), 2)
        self.assertEqual(self.call("up")[0], "[]\n", "nothing is left to start")
        self.assertEqual(len({json.dumps(r["ids"]) for r in s["releases"]}), len(s["releases"]))
        shipped = [k for r in s["releases"] for k in r["ids"]]
        self.assertEqual(len(shipped), len(set(shipped)), "each package is in one release")
        print(f"\nsimulated: {len(when)} packages in {(self.now - 1798016400) / 3600:.0f} h, {len(decided)} were parked and decided, {steps} tasks, {dict(agents)} other agents, {s['dead']} died, {len(s['releases'])} releases")


if __name__ == "__main__":
    unittest.main()
