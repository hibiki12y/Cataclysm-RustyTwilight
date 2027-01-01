#!/usr/bin/env python3
"""Deterministic random-key fuzz and save/reload smoke check for CRT.

Runs live terminal (`--mode pty`, default) or strict replay (`--mode replay`)
sessions across many deterministic seeds, mixing valid gameplay keys with edge
keys and verifying periodic save, reload, and re-save round-trips with zero
panics, zero crashes, and zero `.recovery.json` quarantine sidecars.

Examples:
  python3 crates/scripts/random-play-smoke.py --games 1000 -j 6
  python3 crates/scripts/random-play-smoke.py --binary target/debug/crt --games 1000 -j 6
  python3 crates/scripts/random-play-smoke.py --mode replay --games 200 -j 6
"""

from __future__ import annotations

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor, as_completed
import fcntl
import json
import os
from pathlib import Path
import pty
import random
import select
import shutil
import struct
import subprocess
import sys
import tempfile
import termios
import time

# Valid gameplay tokens for live PTY fuzzing (keep quit/save controlled explicitly).
PTY_MOVEMENT = ["h", "j", "k", "l", "y", "u", "b", "n", ".", "5"]
PTY_ACTIONS = list("egwWiIdEoOcCmsGzrRaAtTfFvVbBxX?;/\\<>!~")
PTY_ARROWS = ["\x1b[A", "\x1b[B", "\x1b[C", "\x1b[D"]
PTY_EDGE = list("012346789!@#$%^&*()-_=+[]{}|:'\",`~\t \r") + ["\x1b", "p", "q"]

# Balanced replay-safe actions and matched open/close pairs for strict --replay mode.
REPLAY_TOKENS = [
    ".",
    "5",
    "h",
    "j",
    "k",
    "l",
    "y",
    "u",
    "b",
    "n",
    "mm",
    "ii",
    "%%",
    "??",
    "@@",
]

# The scenario a plain `--campaign` start uses. Its profession list is a subset of all jobs.
DEFAULT_SCENARIO = "evacuee"


def load_professions(
    binary: Path, data_dir: Path, scenario: str = DEFAULT_SCENARIO
) -> list[str | None]:
    """Return `None` (the default job) and every profession that `scenario` permits.

    The game owns the scenario restrictions, so ask it instead of reading the JSON files.
    """
    try:
        proc = subprocess.run(
            [
                str(binary),
                "--data-dir",
                str(data_dir),
                "--list-professions",
                "--scenario",
                scenario,
            ],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=60,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise RuntimeError(f"cannot list professions for {scenario}: {exc}") from exc
    found = sorted({line.strip() for line in proc.stdout.splitlines() if line.strip()})
    if proc.returncode != 0 or not found:
        raise RuntimeError(
            f"cannot list professions for {scenario}: rc={proc.returncode}: {short_err(proc.stderr)}"
        )
    return [None] + found


def new_game_args(seed: int, profession: str | None) -> list[str]:
    """Arguments that start the campaign in the scenario whose professions were listed."""
    cmd = ["--campaign", "--freeform", "--scenario", DEFAULT_SCENARIO, "--seed", str(seed)]
    if profession is not None:
        cmd += ["--profession", profession]
    return cmd


def generate_pty_tokens(rng: random.Random, count: int) -> list[str]:
    """Mix valid movement/actions, ANSI arrows, and random edge keys."""
    out: list[str] = []
    for _ in range(count):
        roll = rng.random()
        if roll < 0.42:
            out.append(rng.choice(PTY_MOVEMENT))
        elif roll < 0.72:
            out.append(rng.choice(PTY_ACTIONS))
        elif roll < 0.80:
            out.append(rng.choice(PTY_ARROWS))
        else:
            out.append(rng.choice(PTY_EDGE))
    return out


def generate_replay_keys(rng: random.Random, count: int) -> str:
    """Build deterministic replay-safe movement and paired panel sequences."""
    out: list[str] = []
    while len("".join(out)) < count:
        out.append(rng.choice(REPLAY_TOKENS))
    return "".join(out)


def verify_checkpoint(path: Path) -> str | None:
    if not path.is_file() or path.stat().st_size == 0:
        return f"missing or empty save {path.name}"
    try:
        doc = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        return f"invalid JSON in {path.name}: {exc}"
    if not isinstance(doc, dict) or "game" not in doc or "checksum" not in doc:
        return f"missing game/checksum envelope in {path.name}"
    recovery = path.with_name(path.name + ".recovery.json")
    if recovery.exists():
        return f"unexpected quarantine sidecar {recovery.name}"
    return None


def short_err(text: str) -> str:
    lines = [line.strip() for line in text.splitlines() if line.strip()]
    return (lines[-1] if lines else "exit nonzero")[:180]


def has_crash_marker(text: str) -> bool:
    low = text.lower()
    return "panicked at" in low or "sigsegv" in low or "sigabrt" in low or "stack overflow" in low


def run_cmd(cmd: list[str], timeout: float) -> tuple[int, str]:
    try:
        proc = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout,
        )
        return proc.returncode, proc.stderr
    except subprocess.TimeoutExpired:
        return 124, "timeout"


def verify_reload(args: argparse.Namespace, src: Path, dst: Path) -> str | None:
    err = verify_checkpoint(src)
    if err is not None:
        return err
    rc, stderr = run_cmd(
        [
            str(args.binary),
            "--data-dir",
            str(args.data_dir),
            "--load",
            str(src),
            "--replay",
            "",
            "--save",
            str(dst),
        ],
        args.timeout,
    )
    if rc != 0:
        return f"reload:rc={rc}:{short_err(stderr)}"
    if has_crash_marker(stderr):
        return f"reload:crash:{short_err(stderr)}"
    return verify_checkpoint(dst)


def run_pty_session(
    args: argparse.Namespace,
    seed: int,
    profession: str | None,
    save_path: Path,
    load_path: Path | None,
    tokens: list[str],
    check_interval: int,
) -> tuple[int, str, bool]:
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
    cmd = [
        str(args.binary),
        "--data-dir",
        str(args.data_dir),
    ]
    if load_path is not None:
        cmd += ["--load", str(load_path)]
    else:
        cmd += new_game_args(seed, profession)
    cmd += ["--save", str(save_path)]

    proc = subprocess.Popen(
        cmd,
        stdin=slave,
        stdout=slave,
        stderr=subprocess.PIPE,
        close_fds=True,
    )
    os.close(slave)

    def drain(timeout: float, marker: bytes | None = None) -> bytes:
        chunks = bytearray()
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            wait = max(0.0, end - time.monotonic())
            ready, _, _ = select.select([master], [], [], wait)
            if not ready:
                break
            try:
                data = os.read(master, 65536)
            except OSError:
                break
            if not data:
                break
            chunks.extend(data)
            if marker is not None and marker in chunks:
                break
        return bytes(chunks)

    def send(payload: str, pause: float = 0.002) -> bool:
        if proc.poll() is not None:
            return False
        try:
            os.write(master, payload.encode("utf-8"))
        except OSError:
            return False
        drain(pause)
        return True

    save_seen = False
    try:
        # Wait for the first rendered screen frame (usually ~150-300 ms).
        drain(min(args.timeout, 12.0), marker=b"RUSTY")
        for idx, token in enumerate(tokens, start=1):
            if not send(token, 0.002):
                break
            if check_interval > 0 and idx % check_interval == 0:
                if not send("P", 0.015):
                    break
                if save_path.is_file():
                    save_seen = True

        # Trigger a final manual save + clean exit (Ctrl-C is always safe in CRT).
        for closing in ("\x1b", "\x1b", "\x1b", "\x1b", "P", "Q"):
            if not send(closing, 0.02):
                break
        if proc.poll() is None:
            send("\x03", 0.02)
        # Keep draining master while waiting so CRT never blocks writing ANSI to a full PTY.
        wait_end = time.monotonic() + args.timeout
        while proc.poll() is None and time.monotonic() < wait_end:
            ready, _, _ = select.select([master], [], [], 0.05)
            if ready:
                try:
                    if not os.read(master, 65536):
                        break
                except OSError:
                    break
        # A closed terminal can precede the exit status, so reap within the deadline.
        try:
            rc = proc.wait(timeout=max(0.0, wait_end - time.monotonic()))
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=2.0)
            rc = 124
        stderr = proc.stderr.read().decode("utf-8", "replace") if proc.stderr else ""
        return rc, stderr, save_seen or save_path.is_file()
    finally:
        os.close(master)
        if proc.stderr is not None:
            proc.stderr.close()


def run_one_pty(
    index: int,
    args: argparse.Namespace,
    professions: list[str | None],
    root_tmp: Path,
) -> tuple[int, str | None, str]:
    rng = random.Random(f"{args.seed_base}:{index}")
    seed = rng.randrange(1, 2**32)
    profession = rng.choice(professions) if args.random_professions else None
    meta = f"seed={seed} prof={profession}"
    game_dir = root_tmp / f"g{index:05d}"
    game_dir.mkdir(parents=True, exist_ok=True)
    keep = False
    try:
        tokens = generate_pty_tokens(rng, args.steps)
        s0 = game_dir / "s0.json"
        s0_check = game_dir / "s0.check.json"
        rc, stderr, _ = run_pty_session(
            args, seed, profession, s0, None, tokens, args.save_every
        )
        if rc != 0:
            keep = True
            return index, f"pty:rc={rc}:{short_err(stderr)}", meta
        if has_crash_marker(stderr):
            keep = True
            return index, f"pty:crash:{short_err(stderr)}", meta
        if s0.with_name(s0.name + ".recovery.json").exists():
            keep = True
            return index, "pty:unexpected_quarantine", meta
        if not s0.is_file():
            # Ensure even sessions that stayed in a modal save via a clean fallback check.
            rc2, stderr2 = run_cmd(
                [
                    str(args.binary),
                    "--data-dir",
                    str(args.data_dir),
                    *new_game_args(seed, None),
                    "--replay",
                    ".",
                    "--save",
                    str(s0),
                ],
                args.timeout,
            )
            if rc2 != 0:
                keep = True
                return index, f"fallback_save:rc={rc2}:{short_err(stderr2)}", meta
        err = verify_reload(args, s0, s0_check)
        if err is not None:
            keep = True
            return index, err, meta
        return index, None, meta
    finally:
        if keep and args.keep_failures:
            dest = Path(args.keep_failures) / f"g{index:05d}"
            dest.parent.mkdir(parents=True, exist_ok=True)
            if dest.exists():
                shutil.rmtree(dest)
            shutil.move(str(game_dir), str(dest))
        else:
            shutil.rmtree(game_dir, ignore_errors=True)


def run_one_replay(
    index: int,
    args: argparse.Namespace,
    professions: list[str | None],
    root_tmp: Path,
) -> tuple[int, str | None, str]:
    rng = random.Random(f"{args.seed_base}:{index}")
    seed = rng.randrange(1, 2**32)
    profession = rng.choice(professions) if args.random_professions else None
    meta = f"seed={seed} prof={profession}"
    cycles = max(1, (args.steps + args.save_every - 1) // args.save_every)

    game_dir = root_tmp / f"g{index:05d}"
    game_dir.mkdir(parents=True, exist_ok=True)
    keep = False
    try:
        prev_save: Path | None = None
        for cycle in range(cycles):
            chunk_len = min(args.save_every, args.steps - cycle * args.save_every)
            keys = generate_replay_keys(rng, max(1, chunk_len))
            key_file = game_dir / f"keys{cycle}.txt"
            key_file.write_text(keys, encoding="utf-8")
            next_save = game_dir / f"s{cycle}.json"
            if prev_save is None:
                cmd = [
                    str(args.binary),
                    "--data-dir",
                    str(args.data_dir),
                    *new_game_args(seed, profession),
                ]
                cmd += ["--replay-file", str(key_file), "--save", str(next_save)]
            else:
                cmd = [
                    str(args.binary),
                    "--data-dir",
                    str(args.data_dir),
                    "--load",
                    str(prev_save),
                    "--replay-file",
                    str(key_file),
                    "--save",
                    str(next_save),
                ]
            rc, stderr = run_cmd(cmd, args.timeout)
            if rc != 0:
                keep = True
                return index, f"cycle{cycle}:rc={rc}:{short_err(stderr)}", meta
            if has_crash_marker(stderr):
                keep = True
                return index, f"cycle{cycle}:crash:{short_err(stderr)}", meta
            err = verify_checkpoint(next_save)
            if err is not None:
                keep = True
                return index, f"cycle{cycle}:{err}", meta
            prev_save = next_save

        assert prev_save is not None
        err = verify_reload(args, prev_save, game_dir / "final.json")
        if err is not None:
            keep = True
            return index, err, meta
        return index, None, meta
    finally:
        if keep and args.keep_failures:
            dest = Path(args.keep_failures) / f"g{index:05d}"
            dest.parent.mkdir(parents=True, exist_ok=True)
            if dest.exists():
                shutil.rmtree(dest)
            shutil.move(str(game_dir), str(dest))
        else:
            shutil.rmtree(game_dir, ignore_errors=True)


def default_binary(repo_root: Path) -> Path:
    for rel in ("target/release/crt", "target/debug/crt"):
        candidate = repo_root / rel
        if candidate.is_file():
            return candidate
    return repo_root / "target/debug/crt"


def parse_args() -> argparse.Namespace:
    repo_root = Path(__file__).resolve().parents[2]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=default_binary(repo_root))
    parser.add_argument("--data-dir", type=Path, default=repo_root / "data/json")
    parser.add_argument("--mode", choices=("pty", "replay"), default="pty")
    parser.add_argument("--games", type=int, default=1000)
    parser.add_argument("-j", "--jobs", type=int, default=6)
    parser.add_argument("--steps", type=int, default=60)
    parser.add_argument("--save-every", type=int, default=20)
    parser.add_argument("--seed-base", type=int, default=1)
    parser.add_argument("--timeout", type=float, default=90.0)
    parser.add_argument("--random-professions", action="store_true")
    parser.add_argument("--keep-failures", type=Path, default=None)
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    if not args.binary.is_file():
        print(f"error: crt binary not found: {args.binary}", file=sys.stderr)
        return 2
    if not args.data_dir.is_dir():
        print(f"error: data dir not found: {args.data_dir}", file=sys.stderr)
        return 2
    if args.games < 1 or args.jobs < 1 or args.steps < 1 or args.save_every < 1:
        print(
            "error: --games, --jobs, --steps, and --save-every must be >= 1",
            file=sys.stderr,
        )
        return 2

    try:
        professions = (
            load_professions(args.binary, args.data_dir) if args.random_professions else [None]
        )
    except RuntimeError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    worker = run_one_pty if args.mode == "pty" else run_one_replay
    started = time.monotonic()
    failures: list[tuple[int, str, str]] = []
    reasons: Counter[str] = Counter()

    with tempfile.TemporaryDirectory(prefix="crt-random-play-") as tmp:
        root_tmp = Path(tmp)
        with ThreadPoolExecutor(max_workers=args.jobs) as pool:
            futures = [
                pool.submit(worker, i, args, professions, root_tmp)
                for i in range(args.games)
            ]
            done = 0
            for fut in as_completed(futures):
                idx, err, meta = fut.result()
                done += 1
                if err is not None:
                    failures.append((idx, err, meta))
                    reasons[err] += 1
                if done % 100 == 0 or done == args.games:
                    elapsed = time.monotonic() - started
                    print(
                        f"progress: {done}/{args.games} "
                        f"passed={done - len(failures)} failed={len(failures)} "
                        f"elapsed={elapsed:.1f}s",
                        flush=True,
                    )

    elapsed = time.monotonic() - started
    passed = args.games - len(failures)
    print(
        f"summary ({args.mode}): {passed}/{args.games} passed, "
        f"{len(failures)} failed in {elapsed:.1f}s"
    )
    if reasons:
        print("failures by reason:")
        for reason, count in reasons.most_common(20):
            print(f"  {count:4d}  {reason}")
        for idx, err, meta in sorted(failures)[:15]:
            print(f"  sample game={idx} ({meta}): {err}")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
