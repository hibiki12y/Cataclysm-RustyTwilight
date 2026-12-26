#!/usr/bin/env python3
"""Test how native-save-smoke.py finds its scenarios, without BN and CRT.

Each test copies the scripts and the BN capture list into a new folder and asks the
copy for its list, which also checks the scenarios.
"""

import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = "crates/scripts"
CAPTURES = "tests/data/bn/native-captures.txt"
SCENARIO = 'STAGES = ("before", "after")\n\n\ndef verify(stage):\n    pass\n'


class NativeCases(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        ignore = shutil.ignore_patterns("__pycache__")
        for name in (f"{SCRIPTS}/native_cases", f"{SCRIPTS}/native_shared"):
            shutil.copytree(ROOT / name, self.root / name, ignore=ignore)
        self.manifest = self.root / CAPTURES
        self.manifest.parent.mkdir(parents=True)
        shutil.copy(ROOT / CAPTURES, self.manifest)
        shutil.copy(ROOT / ".gitattributes", self.root)
        script = f"{SCRIPTS}/native-save-smoke.py"
        shutil.copy(ROOT / script, self.root / script)

    def add(self, name, capture=True, scenario=SCENARIO):
        if capture:
            with self.manifest.open("a", encoding="utf-8") as out:
                out.write(f"{name}\n")
        if scenario:
            path = self.root / SCRIPTS / f"native_cases/{name}.py"
            path.write_text(scenario, "utf-8")

    def list(self, *args):
        script = self.root / SCRIPTS / "native-save-smoke.py"
        command = [sys.executable, "-B", script, "--list", *args]
        return subprocess.run(command, capture_output=True, text=True)

    def count(self):
        """The numbers of scenarios and stages in the last line."""
        result = self.list()
        self.assertEqual(result.returncode, 0, result.stderr)
        return tuple(map(int, re.findall(r"\d+", result.stdout.splitlines()[-1])))

    def refused(self, reason):
        result = self.list()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(reason, result.stderr)

    def test_new_scenario_is_discovered(self):
        """The script counts both the scenario and its stages."""
        scenarios, stages = self.count()
        files = list((self.root / SCRIPTS / "native_cases").glob("*.py"))
        self.assertEqual(scenarios, len(files))
        self.add("fresh")
        self.assertEqual(self.count(), (scenarios + 1, stages + 2))

    def test_capture_timeout_is_positive(self):
        """Slow non-optimized BN builds may need longer, but a limit is required."""
        self.assertEqual(self.list("--bn-timeout", "3600").returncode, 0)
        for value in ("0", "-1", "forever"):
            self.assertEqual(self.list("--bn-timeout", value).returncode, 2)

    def test_capture_and_scenario_need_each_other(self):
        """A save that nobody imports is an error, and so is a scenario without saves."""
        self.add("forgotten", scenario=None)
        self.refused("captures and scenarios differ: ['forgotten']")
        self.add("forgotten", capture=False)
        self.count()
        self.add("invented", capture=False)
        self.refused("captures and scenarios differ: ['invented']")

    def test_incomplete_scenarios_are_refused(self):
        """A scenario that compares nothing must not count as verified."""
        self.add("empty", scenario=None)
        for text in (
            "",
            'STAGES = ("before",)\n',
            SCENARIO.replace('"before", "after"', ""),
            SCENARIO.replace("after", "before"),
        ):
            self.add("empty", capture=False, scenario=text or "\n")
            self.refused("native_cases/empty.py needs")

    def test_invalid_capture_lists_are_refused(self):
        """A damaged manifest must fail even when its set of names looks complete."""
        original = self.manifest.read_text("utf-8")
        for text, error in (
            ("", "empty capture list"),
            (original + "\n", "invalid capture"),
            (original + "bad-name\n", "invalid capture"),
            (original + original, "duplicate capture"),
        ):
            with self.subTest(error=error):
                self.manifest.write_text(text, "utf-8")
                self.refused(error)

    def test_two_branches_with_new_scenarios_merge(self):
        """Two packages of the port that each add one scenario must not conflict."""
        scenarios, stages = self.count()

        def git(*words):
            names = ("AUTHOR", "COMMITTER")
            who = {
                f"GIT_{n}_{k}": "crt@localhost"
                for n in names
                for k in ("NAME", "EMAIL")
            }
            outside = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
            plain = {"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
            subprocess.run(
                ["git", *words],
                cwd=self.root,
                env=dict(outside, **who, **plain),
                check=True,
                capture_output=True,
            )

        git("init", "--initial-branch=main")
        git("add", ".")
        git("commit", "--message=base")
        for name in ("one", "two"):
            git("switch", "--create", name, "main")
            self.add(name)
            git("add", ".")
            git("commit", f"--message={name}")
        git("merge", "--no-edit", "one")
        self.assertEqual(self.count(), (scenarios + 2, stages + 4))


if __name__ == "__main__":
    unittest.main()
