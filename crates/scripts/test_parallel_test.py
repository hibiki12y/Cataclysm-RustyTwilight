#!/usr/bin/env python3
"""Check Cargo and libtest selection without compiling the workspace."""

import contextlib
import importlib.util
import io
from pathlib import Path
import sys
import unittest
from unittest import mock

SCRIPT = Path(__file__).with_name("test-parallel.py")
spec = importlib.util.spec_from_file_location("test_parallel", SCRIPT)
runner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(runner)


class Selection(unittest.TestCase):
    def command(self, *args):
        # Stop at the true Cargo invocation, before any compiler can start.
        with mock.patch.object(sys, "argv", [str(SCRIPT), *args]), \
                mock.patch.object(runner.subprocess, "run", side_effect=StopIteration) as run:
            with self.assertRaises(StopIteration):
                runner.main()
            run.assert_called_once()
            return run.call_args.args[0]

    def test_name_filter_keeps_the_default_cargo_test_profile(self):
        command = self.command("furniture")
        self.assertEqual(command[:4], ["cargo", "test", "--locked", "--no-run"])
        self.assertIn("--workspace", command)
        self.assertIn("--profile=test", command)
        self.assertNotIn("furniture", command)

    def test_only_the_selected_package_and_suite_are_built(self):
        command = self.command("-p", "crt-core", "--test", "equipment", "pickup")
        self.assertNotIn("--workspace", command)
        self.assertIn("--package=crt-core", command)
        self.assertIn("--test=equipment", command)
        self.assertNotIn("pickup", command)

    def test_one_suite_can_reuse_the_workspace_feature_set(self):
        command = self.command("--test", "equipment")
        self.assertIn("--workspace", command)
        self.assertIn("--test=equipment", command)
        self.assertFalse(any(arg.startswith("--package=") for arg in command))

    def test_explicit_packages_and_cargo_flags_survive(self):
        command = self.command("--package", "crt-core", "-p", "crt-kernel", "--lib",
                               "--profile", "release", "--cargo-arg=--all-features")
        self.assertNotIn("--workspace", command)
        for arg in ("--package=crt-core", "--package=crt-kernel", "--lib",
                    "--profile=release", "--all-features"):
            self.assertIn(arg, command)

    def test_client_binary_does_not_select_the_integration_suite(self):
        command = self.command("-p", "cataclysm-rusty-twilight", "--bin", "crt")
        self.assertIn("--bin=crt", command)
        self.assertNotIn("--workspace", command)

    def test_bad_batch_sizes_fail_before_cargo(self):
        for option in ("--batch=0", "--batch=-1", "--jobs=-1"):
            with self.subTest(option=option), contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as error:
                    self.command(option)
                self.assertEqual(error.exception.code, 2)


class Discovery(unittest.TestCase):
    def test_ignored_only_skips_empty_programs_before_creating_batches(self):
        """An ordinary suite must not spawn hundreds of empty extended runs."""
        calls = []

        def libtest(args, **kwargs):
            if "--list" in args:
                tests = [] if "--ignored" in args else ["ordinary"]
                if args[0] == "mixed":
                    tests.append("extended")
                return mock.Mock(stdout="".join(f"{name}: test\n" for name in tests))
            calls.append(args)
            return mock.Mock(returncode=0, stdout="test result: ok. 1 passed; 0 failed; 0 ignored")

        programs = [("regular", SCRIPT.parent), ("mixed", SCRIPT.parent)]
        for flags, expected in [([], 3), (["--ignored"], 1)]:
            with self.subTest(flags=flags), contextlib.redirect_stdout(io.StringIO()), \
                    mock.patch.object(sys, "argv", [str(SCRIPT), "--batch=1", "--jobs=1", *flags]), \
                    mock.patch.object(runner, "build", return_value=programs), \
                    mock.patch.object(runner.subprocess, "run", side_effect=libtest):
                calls.clear()
                self.assertEqual(runner.main(), 0)
                self.assertEqual(len(calls), expected)
                self.assertEqual(sum("extended" in args for args in calls), 1)
                self.assertTrue(all(("--ignored" in args) == bool(flags) for args in calls))


if __name__ == "__main__":
    unittest.main()
