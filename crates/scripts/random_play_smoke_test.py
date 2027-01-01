#!/usr/bin/env python3
"""Check random-play-smoke.py against a fake `crt` binary, without building the game."""

import argparse
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import stat
import sys
import tempfile
import textwrap
import unittest

SCRIPT = Path(__file__).with_name("random-play-smoke.py")
spec = importlib.util.spec_from_file_location("random_play_smoke", SCRIPT)
smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke)

# A stand-in for the client. `evacuee` permits only the jobs in `allowed`, as the engine does.
# `mode` says how a PTY session ends: `linger` closes the terminal and exits 0 a moment later,
# `fail` does the same with status 3 and `hang` closes it and never exits in time.
FAKE = textwrap.dedent(
    """\
    #!/usr/bin/env python3
    import json, os, sys, time
    argv = sys.argv[1:]
    here = os.path.dirname(os.path.abspath(__file__))
    cfg = json.load(open(os.path.join(here, "fake.json")))
    def opt(name):
        return argv[argv.index(name) + 1] if name in argv else None
    if "--list-professions" in argv:
        assert opt("--scenario") == "evacuee", argv
        print("\\n".join(cfg["allowed"]))
        sys.exit(0)
    job = opt("--profession")
    if "--campaign" in argv and job is not None:
        if job not in cfg["allowed"] or job in cfg.get("broken", []):
            sys.stderr.write(f"Error: {opt('--scenario') or 'evacuee'} does not permit {job}\\n")
            sys.exit(1)
    if "--save" in argv:
        with open(opt("--save"), "w") as out:
            json.dump({"game": {}, "checksum": 1}, out)
    if cfg.get("mode"):
        os.close(0)
        os.close(1)
        time.sleep(cfg.get("linger", 1.0))
        sys.exit(3 if cfg["mode"] == "fail" else 0)
    """
)


class Workspace:
    """A temporary data directory and fake binary, configured by `fake.json`."""

    def __init__(self, **cfg):
        self.tmp = tempfile.TemporaryDirectory(prefix="random-play-smoke-test-")
        root = Path(self.tmp.name)
        self.data = root / "data"
        self.data.mkdir()
        jobs = ("survivor", "unemployed", "archaeologist_scen", "tankmod_driver")
        rows = [{"type": "profession", "id": i} for i in jobs]
        (self.data / "professions.json").write_text(json.dumps(rows))
        self.binary = root / "crt"
        self.binary.write_text(FAKE)
        self.binary.chmod(self.binary.stat().st_mode | stat.S_IXUSR)
        self.cfg = {"allowed": ["survivor", "unemployed"], **cfg}
        (root / "fake.json").write_text(json.dumps(self.cfg))

    def close(self):
        self.tmp.cleanup()


class RandomPlaySmoke(unittest.TestCase):
    def setUp(self):
        self.work = None

    def tearDown(self):
        if self.work is not None:
            self.work.close()

    def run_main(self, *extra):
        argv = ["random-play-smoke.py", "--binary", str(self.work.binary)]
        argv += ["--data-dir", str(self.work.data), *extra]
        out, err = io.StringIO(), io.StringIO()
        old = sys.argv
        sys.argv = argv
        try:
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                code = smoke.main()
        finally:
            sys.argv = old
        return code, out.getvalue() + err.getvalue()

    def test_random_professions_only_pick_jobs_the_scenario_permits(self):
        """Sixteen replay games with seed base 24 start the campaign in `evacuee` with random
        professions, as the issue's sample does. A fake client lists and enforces the
        restriction of `archaeologist_scen` and `tankmod_driver`, which the data files also
        contain, so the old sampling of every job id failed half of the games."""
        self.work = Workspace()
        code, text = self.run_main(
            "--mode", "replay", "--games", "16", "-j", "2", "--steps", "20",
            "--seed-base", "24", "--random-professions", "--timeout", "30",
        )  # fmt: skip
        self.assertEqual(code, 0, text)
        self.assertNotIn("does not permit", text)

    def test_unexpected_startup_failure_of_a_permitted_job_still_fails(self):
        """A job the game lists but then refuses is a real defect and must stay a failure."""
        self.work = Workspace(broken=["survivor", "unemployed"])
        code, text = self.run_main(
            "--mode", "replay", "--games", "6", "--steps", "20", "--seed-base", "24",
            "--random-professions", "--timeout", "30",
        )  # fmt: skip
        self.assertEqual(code, 1, text)
        self.assertIn("does not permit", text)

    def test_failed_profession_listing_stops_the_run(self):
        """Without a list of permitted jobs the run must not guess: it exits with status 2."""
        self.work = Workspace(allowed=[])
        code, text = self.run_main("--games", "1", "--random-professions")
        self.assertEqual(code, 2, text)
        self.assertIn("cannot list professions", text)

    def session(self, **cfg):
        self.work = Workspace(**cfg)
        args = argparse.Namespace(
            binary=self.work.binary, data_dir=self.work.data, timeout=cfg.pop("timeout", 20.0)
        )
        save = Path(self.work.tmp.name) / "s0.json"
        return smoke.run_pty_session(args, 7, None, save, None, ["."], 20)

    def test_pty_closing_before_a_successful_exit_is_not_a_timeout(self):
        """The fake closes its terminal, then exits 0 a second later, well inside the
        deadline. The runner must reap it with status 0 instead of reporting 124."""
        rc, _, saved = self.session(mode="linger")
        self.assertEqual(rc, 0)
        self.assertTrue(saved)

    def test_pty_closing_before_a_failed_exit_keeps_the_status(self):
        """A genuine nonzero status after the terminal closed is reported as it is."""
        rc, _, _ = self.session(mode="fail")
        self.assertEqual(rc, 3)

    def test_pty_process_that_outlives_the_deadline_is_a_timeout(self):
        """Only a process that is still running when the deadline passes gets 124."""
        self.work = Workspace(mode="hang", linger=30.0)
        args = argparse.Namespace(binary=self.work.binary, data_dir=self.work.data, timeout=1.0)
        save = Path(self.work.tmp.name) / "s0.json"
        rc, _, _ = smoke.run_pty_session(args, 7, None, save, None, ["."], 20)
        self.assertEqual(rc, 124)


if __name__ == "__main__":
    unittest.main()
