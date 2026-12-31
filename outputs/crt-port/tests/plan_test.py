#!/usr/bin/env python3
"""Tests of plan.py on copies of the real packages.json. No builds, no git."""
import contextlib, copy, io, json, pathlib, sys, tempfile, unittest
from unittest.mock import patch

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import plan

REAL = json.loads(plan.DATA.read_text())
A, B, C = REAL["policy"]["order"][:3]


class Plan(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.addCleanup(setattr, plan, "DATA", plan.DATA)
        plan.DATA = pathlib.Path(temp.name) / "packages.json"
        self.use(lambda pk, policy: None)

    def use(self, change):
        """Load the real plan with a change."""
        new = copy.deepcopy(REAL)
        change(new["packages"], new["policy"])
        plan.DATA.write_text(json.dumps(new))
        plan.load()

    def call(self, *words):
        argv, sys.argv = sys.argv, ["plan.py", *words]
        try:
            with contextlib.redirect_stdout(io.StringIO()) as out:
                plan.main()
        finally:
            sys.argv = argv
        return out.getvalue()

    def pair(self, a=None, b=None, policy=None):
        """The clashes of A with B when they have only these fields."""
        empty = {"exclusive_files": [], "new_files": [], "seam_files": [], "regions": {}}
        def change(pk, cfg):
            pk[A] |= empty | (a or {})
            pk[B] |= empty | (b or {})
            pk[C] |= empty | (b or {})
            cfg |= {"apart": []} | (policy or {})
        self.use(change)
        both = plan.conflicts(A, [B]), plan.conflicts(B, [A])
        self.assertEqual(bool(both[0]), bool(both[1]), "a clash has no direction")
        return both[0]

    def test_mistakes_of_the_plan(self):
        """check names each kind of mistake that would stop the run or give one file two authors. The real plan has none."""
        self.assertEqual(plan.graph_errors(), [])

        def duplicate_file(pk, policy):
            # Only packages still in progress can conflict over a new file.
            for k in (A, B):
                pk[k]["status"] = "todo"
                pk[k]["new_files"].append("x.rs")

        cases = {
            "needs unknown package nobody": lambda pk, policy: pk[A]["needs"].append("nobody"),
            "policy.apart names unknown package nobody": lambda pk, policy: policy["apart"].append([A, "nobody"]),
            f"policy.order names {A} 2 times": lambda pk, policy: policy["order"].append(A),
            "cycle over needs and finish_after": lambda pk, policy: (pk[A].update(needs=[B]), pk[B].update(needs=[], finish_after=[A])),
            "has regions in x.rs": lambda pk, policy: pk[A].setdefault("regions", {}).update({"x.rs": ["f"]}),
            "opus_build is none or hard, not Hard": lambda pk, policy: policy["flow"].update(opus_build="Hard"),
            "names the unknown track ports": lambda pk, policy: policy["flow"].update(models={"ports": "sonnet"}),
            "policy.flow.releases must be false": lambda pk, policy: policy["flow"].update(releases=True),
            "both create x.rs": duplicate_file,
        }
        for text, change in cases.items():
            with self.subTest(text):
                self.use(change)
                self.assertIn(text, "\n".join(plan.graph_errors()))

    def test_conflicts(self):
        """Two packages are apart when one owns a file that the other changes. In a file with regions only the same function counts."""
        f = "a.rs"
        self.assertEqual(self.pair(), [])
        self.assertTrue(self.pair({"exclusive_files": [f]}, {"exclusive_files": [f]}))
        self.assertTrue(self.pair({"exclusive_files": [f]}, {"seam_files": [f]}))
        self.assertTrue(self.pair({"new_files": [f]}, {"exclusive_files": [f]}))
        self.assertEqual(self.pair({"seam_files": [f]}, {"seam_files": [f]}), [])
        area = lambda *names: {"exclusive_files": [f], "regions": {f: list(names)}}
        self.assertEqual(self.pair(area("one"), area("two")), [])
        self.assertTrue(self.pair(area("one", "both"), area("two", "both")))
        self.assertEqual(self.pair(area("+LIST"), area("+LIST")), [])
        self.assertTrue(self.pair(area("one"), {"exclusive_files": [f]}), "the other one changes the whole file")
        self.assertTrue(self.pair(policy={"apart": [[A, B]]}))

    def test_users_of_a_hook(self):
        """A file with hooks takes only a few packages at the same time, a file with plain registration lines many."""
        self.pair({"seam_files": ["a.rs"]}, {"seam_files": ["a.rs"]}, {"hook_files": ["a.rs"], "hook_users": 2})
        self.assertEqual(plan.conflicts(A, [B]), [])
        self.assertEqual(plan.conflicts(A, [B, C]), ["2 packages use a.rs"])
        plan.cfg["hook_files"] = []
        self.assertEqual(plan.conflicts(A, [B, C]), [])

    def test_survey(self):
        """A package starts when its needs are merged and what it must wait for at the end is at least on its way."""
        def change(pk, policy):
            policy["order"] = [B, A, C]
            for k in (A, B, C):
                pk[k] |= {"status": "todo", "needs": [], "finish_after": [], "exclusive_files": [], "new_files": [], "seam_files": [], "regions": {}}
            pk[A]["needs"], pk[C]["finish_after"] = [B], [A]
            policy["apart"] = []
        self.use(change)
        self.assertEqual(plan.survey(set(), set()), {B: [], A: [f"needs {B}"], C: [f"finishes after {A}"]})
        self.assertEqual(plan.startable({B}, set()), [A, C])
        self.assertEqual(plan.startable({B}, {A}), [C])
        self.assertEqual(plan.startable({B}, set(), {A}), [], "nothing ends after a package that was stopped")

    def test_old_workflow(self):
        """The waves of crt-port-wave.js still get the same arguments, and done changes only the status and the number of the wave."""
        # The completed plan has no next wave. Use the temporary plan and a fixed disk budget.
        def reopen(pk, policy):
            for k in (A, B):
                pk[k]["status"] = "todo"
        self.use(reopen)
        with patch.object(plan, "lanes", return_value=(3, 100)):
            args = json.loads(self.call("args", "--lanes", "3"))
        self.assertEqual(set(args), {"wave", "repo", "root", "branch", "lanes", "packages"})
        self.assertEqual(set(args["packages"][0]) - {"carry"}, {"id", "title", "size", "native_capture", "risk", "owns_integrator_files"})
        self.call("done", A, B)
        now = json.loads(plan.DATA.read_text())
        self.assertEqual(now["merged_waves"], REAL["merged_waves"] + 1)
        self.assertEqual([now["packages"][k]["status"] for k in (A, B)], ["done", "done"])
        for k in (A, B):
            now["packages"][k]["status"] = REAL["packages"][k]["status"]
        self.assertEqual(now | {"merged_waves": REAL["merged_waves"]}, REAL)
        with self.assertRaises(SystemExit):
            self.call("done", "nobody")

    def test_gate(self):
        """The gate of a package has its name. The guard of the lanes and the roles use this function."""
        self.assertEqual(plan.gate_name("f-site-work"), "F_SITE_WORK")


if __name__ == "__main__":
    unittest.main()
