#!/usr/bin/env python3
"""Generate BN saves, compare CRT imports and resume without the BN files.

Use a separate BN test binary from the revision in tests/data/bn/README.md.
On Linux, run just crt-check-saves --bn-tests /path/to/cata_test-tiles.
Repeat --case to select several scenarios.
Use --jobs N (-j N) to run N scenarios at once; the default fits CPUs and memory.
Use --list to count the scenarios and stages without BN and CRT.
All worlds and checkpoints live in fresh temporary directories.

Each NAME in tests/data/bn/native-captures.txt identifies the BN capture
[crt_native_NAME] and its scenario native_cases/NAME.py.
Helpers of several scenarios are in native_shared. A scenario defines:

STAGES          the names of the BN saves, in the order of the comparison
verify(stage)   compares one import with its BN save, see Stage
and, if it needs them:
resume(run)     plays on without the BN files, see Run
GFX = True      for a BN test that needs the gfx folder, such as every use_real_mapgen()
MAGICAL_NIGHTS = True   to load that mod in BN and in CRT
MODS            ids of other mods to load in BN and in CRT
SEED, SEEDS     the CRT seed as text, for all stages and by stage; the default is 317
avatar(stage)   the name of the survivor, for a world with more than one
KEYS            the CRT keys that follow the import, or keys(stage, source) to choose
more_maps(names)        chooses more map records from their names for stage.cells
prepare(stage, avatar)  changes the copy of a BN save before CRT reads it
"""

import argparse
import base64
import hashlib
import json
import os
import re
import shutil
import sqlite3
import subprocess
import sys
import threading
import traceback
import zlib
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from dataclasses import dataclass
from importlib import import_module
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from native_shared.common import ROOT, check, records, unpack

SCENARIOS = {
    path.stem: import_module(f"native_cases.{path.stem}")
    for path in sorted(Path(__file__).resolve().with_name("native_cases").glob("*.py"))
}
# The first CRT number of a body that BN left on the ground.
IMPORTED_BODY = 1 << 31


@dataclass
class Stage:
    """One BN save and the report of its import into CRT."""

    case: str
    name: str
    report: dict  # of CRT, after the import and the keys
    source: dict  # the .sav file of BN
    people: list  # the residents of BN's overmap
    cells: list  # the submaps of the survivor's map record and of more_maps
    world: Path  # the copy of the BN save, which CRT read
    raw: Path  # the BN saves of all stages
    slot: Path  # the CRT checkpoint
    play: Any  # play(slot, options, keys) runs CRT and returns its report

    @property
    def player(self):
        return self.source["player"]

    def master(self):
        return unpack((self.world / "master.gsav").read_bytes())


@dataclass
class Run:
    """The CRT checkpoints of all stages, after the BN files are gone."""

    case: str
    play: Any  # play(slot, options, keys) runs CRT and returns its report
    initial: dict  # the report of each stage
    expected: dict  # what verify returned for each stage
    folder: Path  # holds the checkpoints, by stage
    say: Any  # prints a line of progress


def say(text):
    print(text, flush=True)


def run(command, directory, env=None, *, timeout=900):
    result = subprocess.run(
        command,
        cwd=directory,
        env=env,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=timeout,
    )
    if result.returncode:
        detail = (result.stdout + result.stderr).decode(errors="replace")
        raise RuntimeError(f"{command!r} failed\n{detail}")
    return result.stdout


def generate(binary, root, case, scenario, timeout):
    # test_main removes --user-dir at startup. Never accept this path from the caller.
    home = root / case
    home.mkdir()
    (home / "data").symlink_to(
        (ROOT / "data").resolve(strict=True), target_is_directory=True
    )
    if getattr(scenario, "GFX", False):
        (home / "gfx").symlink_to(
            (ROOT / "data").resolve(strict=True).parent / "gfx",
            target_is_directory=True,
        )
    env = dict(
        os.environ,
        HOME=str(home),
        XDG_CONFIG_HOME=str(home / "config"),
        XDG_CACHE_HOME=str(home / "cache"),
        XDG_DATA_HOME=str(home / "share"),
        SDL_VIDEO_DRIVER="offscreen",
        SDL_AUDIODRIVER="dummy",
        CATA_TEST_COMPUTE_ACCELERATION="cpu",
    )
    user = home / "bn-test-user"
    command = [binary, f"[crt_native_{case}]", "-w", "NoTests", "--rng-seed", "42"]
    if getattr(scenario, "MAGICAL_NIGHTS", False):
        command.append("--mods=MagicalNights")
    if mods := getattr(scenario, "MODS", ()):
        command.append(f"--mods={','.join(mods)}")
    run([*command, f"--user-dir={user}"], home, env, timeout=timeout)
    return user


def hashes(folder):
    return {
        p.relative_to(folder): hashlib.sha256(p.read_bytes()).digest()
        for p in folder.rglob("*")
        if p.is_file()
    }


def copy_world(source, target, scenario):
    """Checkpoint only a disposable copy. Never discard an outstanding WAL."""
    shutil.copytree(source, target)
    path = target / "map.sqlite3"
    check(path.is_file(), f"no map database in {source}")
    with closing(sqlite3.connect(path)) as db:
        original = records(db)
        check(
            db.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()[0] == 0,
            "SQLite checkpoint failed",
        )
    with closing(
        sqlite3.connect(path.as_uri() + "?mode=ro&immutable=1", uri=True)
    ) as db:
        check(
            db.execute("PRAGMA quick_check").fetchall() == [("ok",)]
            and records(db) == original,
            "map database changed during checkpoint",
        )

        def read(key):
            row = db.execute(
                "SELECT compression,data FROM files WHERE path=?", (key,)
            ).fetchone()
            check(row, f"no {key} in {source}")
            codec, data = row
            check(codec in (None, "", "zlib"), f"unsupported compression {codec}")
            return unpack(zlib.decompress(data) if codec == "zlib" else data)

        cells = read("maps/3.3.0/100.100.0.map")
        if more_maps := getattr(scenario, "more_maps", None):
            names = db.execute("SELECT path FROM files WHERE path GLOB 'maps/*.0.map'")
            for name in more_maps([name for (name,) in names.fetchall()]):
                cells.extend(read(name))
        return read("o.0.0")["npcs"], cells


def count_bodies(report, slot):
    """List an imported body as BN does, as an item. CRT makes it a corpse.

    The report names only the bodies in sight, and the smoke of a blast can hide
    them. So read them from the checkpoint.
    """
    if "item_instances" not in report:
        return report
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    zones = (world.get("lifecycle") or {}).get("zones", {})
    for found in zones.get(report["active_zone"], {}).get("bodies", []):
        # A body that rose or was used up has no remains.
        body = found.get("remains")
        if body and body["slot"] >= IMPORTED_BODY:
            at = body["position"]
            row = {
                "instance": body["slot"],
                "id": "corpse",
                "position": [at["x"], at["y"]],
                "count": 1,
                "equipped": False,
            }
            report["item_instances"].append(row)
    return report


def compare(case, args, folder, say):
    scenario = SCENARIOS[case]

    def play(slot, start, keys):
        command = [args.crt, "--data-dir", ROOT / "data/json", *start]
        report = run([*command, "--replay", keys, "--save", slot], folder)
        return count_bodies(json.loads(report), folder / slot)

    initial = {}
    expected = {}
    with TemporaryDirectory(dir=folder) as tmp:
        root = Path(tmp)
        say(f"Generating BN {case} saves")
        raw = generate(args.bn_tests, root, case, scenario, args.bn_timeout)
        for stage in scenario.STAGES:
            # A stage can have the name of its case, which is a folder in root.
            source, copied = raw / stage, root / "copies" / stage
            before = hashes(source)
            people, cells = copy_world(source, copied, scenario)
            pattern = "*.sav"
            if whose := getattr(scenario, "avatar", None):
                pattern = f"#{base64.b64encode(whose(stage).encode()).decode()}.sav"
            (avatar,) = copied.glob(pattern)
            if prepare := getattr(scenario, "prepare", None):
                prepare(stage, avatar)
            source_save = unpack(avatar.read_bytes())
            closed = hashes(copied)
            seed = getattr(scenario, "SEEDS", {}).get(stage)
            seed = seed or getattr(scenario, "SEED", "317")
            start = ["--import-bn-world", avatar, "--seed", seed]
            if getattr(scenario, "MAGICAL_NIGHTS", False):
                start.append("--magical-nights")
            if mods := getattr(scenario, "MODS", ()):
                start += ["--mods", ",".join(mods)]
            keys = getattr(scenario, "KEYS", "")
            if choose := getattr(scenario, "keys", None):
                keys = choose(stage, source_save)
            report = play(stage, start, keys)
            check(
                before == hashes(source) and closed == hashes(copied),
                f"{stage} input modified",
            )
            check(
                report["bn_import"]["current_position"]
                == source_save["player"]["abs_pos"]
                and report["elapsed_moves"] == 0,
                f"{stage} start",
            )
            expected[stage] = scenario.verify(
                Stage(
                    case=case,
                    name=stage,
                    report=report,
                    source=source_save,
                    people=people,
                    cells=cells,
                    world=copied,
                    raw=raw,
                    slot=folder / stage,
                    play=play,
                )
            )
            initial[stage] = report
            say(f"Verified {stage} against BN")

    # All source files have now been removed, including the original WAL copies.
    # A stage can be called "resumed" and a subsequent command may
    # write "reopened". Keep round trips outside both sets of names.
    with TemporaryDirectory(dir=folder) as restored:
        for stage, report in initial.items():
            target = Path(restored) / stage
            replay = play(target, ["--load", stage], "")
            check(
                replay == report
                and (folder / stage).read_bytes() == target.read_bytes(),
                f"{stage} resume changed the checkpoint",
            )
    if resume := getattr(scenario, "resume", None):
        resume(
            Run(
                case=case,
                play=play,
                initial=initial,
                expected=expected,
                folder=folder,
                say=say,
            )
        )
    say(f"Verified {case} resumes after deleting all BN inputs")


def default_jobs():
    """Use up to 16 CPUs, with about 3 GB of available memory per BN generator."""
    jobs = min(os.cpu_count() or 1, 16)
    try:
        with open("/proc/meminfo", encoding="ascii") as meminfo:
            for line in meminfo:
                if line.startswith("MemAvailable:"):
                    return max(1, min(jobs, int(line.split()[1]) // (3 * 1024**2)))
    except (OSError, ValueError):
        pass
    return jobs


def positive(text):
    jobs = int(text)
    if jobs < 1:
        raise argparse.ArgumentTypeError("must be at least 1")
    return jobs


def compare_all(cases, args, jobs):
    """Run cases concurrently, each in its own folder, and print them in case order.

    After a failure, cases that have not started are skipped; running cases finish
    and every failure is reported.
    """
    stop = threading.Event()

    def job(case):
        if stop.is_set():
            return None
        lines = []
        try:
            with TemporaryDirectory(prefix="crt-native-") as tmp:
                compare(case, args, Path(tmp).resolve(), lines.append)
        except Exception:
            stop.set()
            return lines, traceback.format_exc()
        return lines, None

    failed = []
    skipped = []
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        futures = [pool.submit(job, case) for case in cases]
        try:
            for case, future in zip(cases, futures):
                outcome = future.result()
                if outcome is None:
                    skipped.append(case)
                    continue
                lines, error = outcome
                for line in lines:
                    print(line, flush=True)
                if error:
                    failed.append(case)
                    print(f"{case} failed:\n{error}", file=sys.stderr, flush=True)
        except BaseException:
            stop.set()
            raise
    if failed:
        message = (
            f"Failed {len(failed)} of {len(cases)} BN scenarios: {', '.join(failed)}"
        )
        if skipped:
            message += (
                f"\nSkipped {len(skipped)} after the failure: {', '.join(skipped)}"
            )
        sys.exit(message)


def check_captures():
    """Every native capture needs a scenario here, or nobody imports its saves."""
    manifest = ROOT / "tests/data/bn/native-captures.txt"
    names = manifest.read_text("utf-8").splitlines()
    check(names, f"empty capture list: {manifest.name}")
    captures = set()
    for name in names:
        check(re.fullmatch(r"[a-z][a-z0-9_]*", name), f"invalid capture: {name!r}")
        check(name not in captures, f"duplicate capture: {name}")
        captures.add(name)
    check(
        captures == set(SCENARIOS),
        f"captures and scenarios differ: {sorted(captures ^ set(SCENARIOS))}",
    )
    for case, scenario in SCENARIOS.items():
        stages = getattr(scenario, "STAGES", ())
        check(
            isinstance(stages, tuple)
            and stages
            and len(set(stages)) == len(stages)
            and callable(getattr(scenario, "verify", None)),
            f"native_cases/{case}.py needs different STAGES and verify(stage)",
        )


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--bn-tests", type=Path)
    parser.add_argument(
        "--bn-timeout", type=positive, default=900, metavar="SECONDS",
        help="time limit per BN capture, in seconds (default 900)",
    )
    parser.add_argument("--crt", type=Path, default=ROOT / "target/release/crt")
    parser.add_argument("--case", action="append", choices=SCENARIOS)
    parser.add_argument("-j", "--jobs", type=positive, default=default_jobs())
    parser.add_argument("--list", action="store_true", help="only list the scenarios")
    args = parser.parse_args()
    check_captures()
    cases = args.case or list(SCENARIOS)
    stages = sum(len(SCENARIOS[case].STAGES) for case in cases)
    if args.list:
        for case in cases:
            print(f"{case}: {' '.join(SCENARIOS[case].STAGES)}")
        print(f"{len(cases)} BN scenarios and {stages} save stages.")
        return
    if not args.bn_tests:
        parser.error("--bn-tests is required")
    args.bn_tests = args.bn_tests.resolve(strict=True)
    args.crt = args.crt.resolve(strict=True)
    jobs = min(args.jobs, len(cases))
    if jobs == 1:
        for case in cases:
            with TemporaryDirectory(prefix="crt-native-") as tmp:
                compare(case, args, Path(tmp).resolve(), say)
    else:
        compare_all(cases, args, jobs)
    print(f"Verified {len(cases)} BN scenarios and {stages} save stages.")


if __name__ == "__main__":
    main()
