#!/usr/bin/env python3
"""Test upgrade-history.sh without building a release.

Each test makes a small repository with two releases. Stand-ins for cargo and
python3 come first in PATH: cargo writes an empty client, and python3 records
the arguments that upgrade-smoke.py would get.
"""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().with_name("upgrade-history.sh")
CARGO = """#!/usr/bin/env bash
while (($#)); do
    if [[ $1 == --manifest-path ]]; then cp "$2" "$RECORD/manifest"; fi
    if [[ $1 == --target-dir ]]; then mkdir -p "$2/release" && : >"$2/release/crt"; fi
    shift
done
"""
PYTHON = """#!/usr/bin/env bash
set -eu
cp "$7/core.json" "$RECORD/old-data"
test -f "$7/../names/en.json" && test -f "$7/../mods/default.json" || exit 1
if [[ -d "$7/../../crates" ]]; then touch "$RECORD/exported-source"; fi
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
        for name in ("names/en.json", "json/core.json", "mods/default.json"):
            self.write(self.repo / "data" / name, "[]")
        self.write(self.root / "bin/cargo", CARGO)
        self.write(self.root / "bin/python3", PYTHON)
        self.write(self.root / "crt", CLIENT)
        # The fixtures create, switch and reset branches. Never inherit a
        # caller's repository, index, hooks configuration or object paths.
        outside_git = {
            name: value for name, value in os.environ.items() if not name.startswith("GIT_")
        }
        self.env = {
            **outside_git,
            "PATH": f"{self.root / 'bin'}:{os.environ['PATH']}",
            "RECORD": str(self.root),
            "TMPDIR": str(self.root),
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_EDITOR": "false",  # Any unexpected prompt must fail the test.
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
        self.assertEqual(arguments[5], "--previous-data-dir")
        # The old client reads the data of its own release, from the exported tree.
        self.assertTrue(arguments[6].endswith("/data/json"))
        self.assertNotEqual(arguments[6], arguments[4])
        return arguments[7:]

    def test_builds_the_last_commit_before_the_bump(self):
        """A fix after the bump to 0.100.0 belongs to that release, so its manifest is built."""
        self.assertEqual(self.options(str(self.root / "crt")), [])
        manifest = (self.root / "manifest").read_text()
        self.assertEqual(manifest, 'version = "0.100.0"\n# late fix\n')

    def wave(self):
        """Fork a branch `wave` that bumps the version before the release is ready.

        The branch `released` stays on 0.100.0 and gets one more fix, which the wave merges
        after its bump. The commit before the bump was therefore never released.
        """
        self.git("reset", "--quiet", "--hard", "HEAD~1")
        self.git("branch", "--quiet", "-M", "released")
        self.git("checkout", "--quiet", "-b", "wave")
        self.release("0.101.0", "bump")
        self.git("checkout", "--quiet", "released")
        self.release("0.100.0", "fix of the release")
        self.git("checkout", "--quiet", "wave")
        # The manifests conflict: the merge keeps the new version.
        self.git("merge", "--quiet", "--no-edit", "--no-ff", "-X", "ours", "released")
        self.release("0.101.0", "work of the wave")

    def built(self, *args):
        """The note of the release that the script builds."""
        self.assertEqual(self.options(str(self.root / "crt"), *args), [])
        version, note = (self.root / "manifest").read_text().splitlines()
        self.assertEqual(version, 'version = "0.100.0"')
        return note

    def test_builds_a_release_that_was_merged_after_the_bump(self):
        """On a wave branch the release is the merged fix, not the commit before the bump."""
        self.wave()
        self.assertEqual(self.built(), "# fix of the release")

    def test_builds_the_release_for_a_pull_request(self):
        """The workflow checks out a merge of the pull request and names the head of the wave.

        The base has a commit that the wave does not know yet. The saves of the release that
        the wave contains are compared, whatever is checked out.
        """
        self.wave()
        self.git("checkout", "--quiet", "released")
        self.release("0.100.0", "later work on the base")
        self.git("checkout", "--quiet", "--detach")
        self.git("merge", "--quiet", "--no-edit", "--no-ff", "-X", "theirs", "wave")
        self.assertEqual(self.built("wave"), "# fix of the release")

    def test_builds_the_release_after_the_wave_was_merged(self):
        """Once the main line has merged the wave, its last commit before that is the release.

        It is the same after further commits, and after a fast-forward merge without a merge
        commit of its own.
        """
        self.wave()
        self.git("checkout", "--quiet", "released")
        self.git("checkout", "--quiet", "-b", "fast")
        self.git("merge", "--quiet", "--ff-only", "wave")
        self.assertEqual(self.built(), "# fix of the release")
        self.git("checkout", "--quiet", "released")
        self.release("0.100.0", "last fix of the release")
        self.git("merge", "--quiet", "--no-edit", "--no-ff", "-X", "theirs", "wave")
        self.assertEqual(self.built(), "# last fix of the release")
        self.release("0.101.0", "fix after the merge")
        self.assertEqual(self.built(), "# last fix of the release")

    def test_builds_the_commit_that_the_gates_name(self):
        """A rule merged before the bump has the old version, but no release has it.

        Its saves would name the wave of the old release and follow the new rule, so the
        comparison would fail. The gates name the last commit of the release instead.
        """
        self.git("reset", "--quiet", "--hard", "HEAD~1")
        head = ["git", "rev-parse", "HEAD"]
        ended = subprocess.check_output(head, cwd=self.repo, env=self.env, text=True).strip()
        self.release("0.100.0", "new rule")
        gates = self.repo / "crates/crt-core/src/world/gates.rs"
        self.write(gates, f"// Release 0.100.0 ended at {ended}.\n")
        self.release("0.101.0", "bump")
        self.assertEqual(self.built(), "# late fix")
        self.write(gates, f"// Release 0.100.0 ended at {'0' * 40}.\n")
        self.release("0.101.0", "wrong commit")
        self.assertEqual(self.run_script(str(self.root / "crt")).returncode, 1)

    def test_reuses_a_previous_client_with_its_own_data(self):
        """The release client needs its old data but neither a source export nor cargo."""
        saved = self.root / "old client"
        self.write(saved, CLIENT.replace("0.101.0", "0.100.0"))
        self.write(self.repo / "data/json/core.json", '[{"id": "new"}]')
        self.release("0.101.0", "data after the bump")
        self.assertEqual(self.options(
            str(self.root / "crt"), "--previous-client", str(saved), "HEAD~2", "-j", "2"
        ), ["--jobs", "2"])
        self.assertEqual((self.root / "arguments").read_text().splitlines()[1], str(saved))
        self.assertEqual((self.root / "old-data").read_text(), "[]")
        self.assertFalse((self.root / "manifest").exists())
        self.assertFalse((self.root / "exported-source").exists())

    def test_refuses_a_wrong_previous_client_without_building(self):
        """Even the right version at the wrong revision must not stand in for a release."""
        current = str(self.root / "crt")
        saved = self.root / "old-client"
        self.write(saved, CLIENT.replace("0.101.0", "0.100.0"))
        for pair, reason in (
            ((str(saved), "HEAD~2"), "does not match"),
            ((current, "HEAD~1"), "expected 0.100.0"),
            ((str(saved),), "needs a path and revision"),
            ((str(saved), "HEAD~1", "--previous-client", current, "HEAD"), "only once"),
        ):
            with self.subTest(pair=pair):
                result = self.run_script(current, "--previous-client", *pair)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(reason, result.stderr)
                self.assertFalse((self.root / "manifest").exists())
                self.assertFalse((self.root / "arguments").exists())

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


if __name__ == "__main__":
    unittest.main()
