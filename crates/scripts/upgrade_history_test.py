#!/usr/bin/env python3
"""Test upgrade-history.sh without building a release.

Each test makes a small repository with two releases. Stand-ins for cargo and
python3 come first in PATH: cargo writes an empty client, and python3 records
the arguments that upgrade-smoke.py would get.
"""

import importlib.util
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().with_name("upgrade-history.sh")


def upgrade_smoke():
    path = SCRIPT.with_name("upgrade-smoke.py")
    spec = importlib.util.spec_from_file_location("upgrade_smoke", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module
CARGO = """#!/usr/bin/env bash
while (($#)); do
    if [[ $1 == --manifest-path ]]; then cp "$2" "$RECORD/manifest"; fi
    if [[ $1 == --target-dir ]]; then mkdir -p "$2/release" && : >"$2/release/crt"; fi
    shift
done
"""
PYTHON = """#!/usr/bin/env bash
printf '%s\\n' "$@" >"$RECORD/arguments"
"""
CLIENT = """#!/usr/bin/env bash
echo "Cataclysm: Rusty Twilight 0.101.0"
"""


class UpgradeHistory(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        self.repo = self.root / "repo"
        for name in ("crates/crt/lib.rs", "crates/crt-core/lib.rs", "Cargo.lock"):
            self.write(self.repo / name, "")
        self.write(self.repo / "data/names/en.json", "[]")
        self.write(self.root / "bin/cargo", CARGO)
        self.write(self.root / "bin/python3", PYTHON)
        self.write(self.root / "crt", CLIENT)
        self.env = {
            **os.environ,
            "PATH": f"{self.root / 'bin'}:{os.environ['PATH']}",
            "RECORD": str(self.root),
            "TMPDIR": str(self.root),
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_CONFIG_NOSYSTEM": "1",
        }
        self.git("init", "--quiet")
        self.release("0.100.0", "bump")
        self.release("0.100.0", "late fix")
        self.release("0.101.0", "bump")

    def write(self, path, text):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        path.chmod(0o755)

    def git(self, *args):
        identity = ("-c", "user.name=test", "-c", "user.email=test@example.invalid")
        subprocess.run(
            ["git", *identity, *args], cwd=self.repo, env=self.env, check=True
        )

    def release(self, version, note):
        manifest = f'version = "{version}"\n# {note}\n'
        self.write(self.repo / "Cargo.toml", manifest)
        self.git("add", ".")
        self.git("commit", "--quiet", "-m", f"{version} {note}")

    def run_script(self, *args):
        return subprocess.run(
            ["bash", str(SCRIPT), *args],
            cwd=self.repo,
            env=self.env,
            capture_output=True,
            text=True,
        )

    def options(self, *args):
        """Run the script and return what follows the two clients."""
        result = self.run_script(*args)
        self.assertEqual(result.returncode, 0, result.stderr)
        arguments = (self.root / "arguments").read_text().splitlines()
        self.assertEqual(arguments[2], str(self.root / "crt"))
        self.assertEqual(arguments[3:5], ["--data-dir", "data/json"])
        return arguments[5:]

    def test_builds_the_last_commit_before_the_bump(self):
        """A fix after the bump to 0.100.0 belongs to that release, so its manifest is built."""
        self.assertEqual(self.options(str(self.root / "crt")), [])
        manifest = (self.root / "manifest").read_text()
        self.assertEqual(manifest, 'version = "0.100.0"\n# late fix\n')

    def test_builds_a_release_that_was_merged_after_the_bump(self):
        """The release got a fix after this branch had already bumped the version, and the
        branch merged it later. The release is that fix, not the commit before the bump.
        """
        self.git("reset", "--quiet", "--hard", "HEAD~1")
        self.git("branch", "released")
        self.release("0.101.0", "bump")
        self.git("checkout", "--quiet", "released")
        self.release("0.100.0", "fix of the release")
        self.git("checkout", "--quiet", "-")
        # The manifests conflict: the merge keeps the new version.
        self.git("merge", "--quiet", "--no-ff", "-X", "ours", "released")
        self.assertEqual(self.options(str(self.root / "crt")), [])
        manifest = (self.root / "manifest").read_text()
        self.assertEqual(manifest, 'version = "0.100.0"\n# fix of the release\n')

    def test_passes_the_number_of_jobs(self):
        """Every spelling of --jobs, before or after the client and commit, reaches the smoke test."""
        crt = str(self.root / "crt")
        for args in (
            ("--jobs", "3", crt),
            (crt, "--jobs", "3"),
            (crt, "HEAD", "-j", "3"),
            ("--jobs=3", crt, "HEAD"),
        ):
            with self.subTest(args=args):
                self.assertEqual(self.options(*args), ["--jobs", "3"])

    def test_refuses_wrong_options_before_the_build(self):
        """A typing error must not cost the build of a release, so cargo never starts."""
        crt = str(self.root / "crt")
        for args in (
            (crt, "--jobs"),
            (crt, "--jobs", "0"),
            (crt, "--jobs", "many"),
            (crt, "--job", "3"),
            (crt, "HEAD", "3"),
        ):
            with self.subTest(args=args):
                self.assertEqual(self.run_script(*args).returncode, 2)
                self.assertFalse((self.root / "manifest").exists())

    def test_allows_only_the_new_spell_count_of_0_208(self):
        """The smoke test expects 184 spells where 0.208.0 reported 180.

        It rewrites the old report before the comparison. Another number or
        another release must stay as it is, so that the comparison fails.
        """
        recount = upgrade_smoke().recount_spells
        for release, old, expected in ((208, 180, 184), (208, 179, 179), (207, 180, 180)):
            with self.subTest(release=release, old=old):
                report = {"powers": {"magic": {"arcana": {"supported": old}}}}
                counted = recount(report, release)["powers"]["magic"]["arcana"]
                self.assertEqual(counted, {"supported": expected})
        self.assertEqual(recount({"hp": 1}, 208), {"hp": 1})


if __name__ == "__main__":
    unittest.main()
