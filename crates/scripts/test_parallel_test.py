#!/usr/bin/env python3
"""Check Cargo selection before starting an expensive build."""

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


if __name__ == "__main__":
    unittest.main()
