#!/usr/bin/env python3
"""Run the tests of the Rust workspace in many processes at the same time.

`cargo test` runs one test program after the other, so a single slow test keeps
the remaining cores idle. This script asks Cargo for the selected test
programs once and shares their tests out in small batches. Use the same profile
as `cargo test` to reuse the binaries. A name filter applies after the build.

    crates/scripts/test-parallel.py                    every test
    crates/scripts/test-parallel.py evolution zones    names with one of the words
    crates/scripts/test-parallel.py -p crt-core --test equipment
    crates/scripts/test-parallel.py --cargo-arg=--features=graphics
"""

import argparse
import concurrent.futures
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# A test program holds the whole catalog of BN, about 0.6 GB.
PROGRAM_MEMORY = 1 << 30
THREADS = 2
SUMMARY = re.compile(r"test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored")
FAILED = re.compile(r"^test (\S+) .*FAILED$", re.MULTILINE)


def idle_cores():
    """Measure for a second. The load average still counts the build."""
    def ticks():
        values = [int(n) for n in Path("/proc/stat").read_text().split("\n")[0].split()[1:9]]
        return values[3] + values[4], sum(values)

    idle, total = ticks()
    time.sleep(1)
    idle_after, total_after = ticks()
    share = (idle_after - idle) / max(1, total_after - total)
    return share * len(os.sched_getaffinity(0))


def workers():
    """The number of programs that fit the idle cores and the free memory."""
    cores = idle_cores()
    memory = re.search(r"MemAvailable:\s+(\d+)", Path("/proc/meminfo").read_text())
    # Leave a quarter of both to the other work on the computer.
    fit = min(cores / THREADS, int(memory[1]) * 1024 / PROGRAM_MEMORY)
    return max(1, int(fit * 3 / 4))


def build(options):
    """Compile the test programs and return each with its package folder."""
    command = ["cargo", "test", "--locked", "--no-run", *options]
    output = subprocess.run(
        [*command, "--message-format=json-render-diagnostics"],
        cwd=ROOT, stdout=subprocess.PIPE, text=True, check=False,
    )
    if output.returncode:
        sys.exit(output.returncode)
    messages = map(json.loads, output.stdout.splitlines())
    return [
        (message["executable"], Path(message["manifest_path"]).parent)
        for message in messages
        if message["reason"] == "compiler-artifact"
        and message["profile"]["test"]
        and message["executable"]
    ]


def environment(folder):
    return {"RUST_MIN_STACK": "8388608", **os.environ, "CARGO_MANIFEST_DIR": str(folder)}


def batches(program, folder, words, size, ignored=False):
    command = [program, "--list", "--format=terse"]
    if ignored:
        # Most programs contain no extended tests. Skip them before splitting the work.
        command.append("--ignored")
    listing = subprocess.run(
        command,
        cwd=folder, env=environment(folder), stdout=subprocess.PIPE, text=True, check=True,
    ).stdout.splitlines()
    names = [line[: -len(": test")] for line in listing if line.endswith(": test")]
    names = [name for name in names if not words or any(word in name for word in words)]
    # Neighbors in the list are often equally slow. Deal them out like cards.
    count = -(-len(names) // size)
    return [(program, folder, names[start::count]) for start in range(count)]


def run(batch, ignored):
    program, folder, names = batch
    start = time.monotonic()
    command = [program, "--exact", f"--test-threads={THREADS}", *names]
    result = subprocess.run(
        command + (["--ignored"] if ignored else []),
        cwd=folder, env=environment(folder), text=True, errors="replace",
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False,
    )
    return batch, result, time.monotonic() - start


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("words", nargs="*", help="run the tests with one of these words")
    parser.add_argument("--profile", default="test", help="Cargo profile (default: test)")
    parser.add_argument("-p", "--package", action="append", default=[],
                        help="build one package, repeat for more (default: whole workspace)")
    parser.add_argument("--lib", action="store_true", help="build library tests")
    parser.add_argument("--bin", action="append", default=[], help="build tests for this binary")
    parser.add_argument("--test", action="append", default=[], help="build this integration suite")
    parser.add_argument("--ignored", action="store_true", help="run only the ignored tests")
    parser.add_argument("--jobs", type=int, help="test programs at the same time")
    parser.add_argument("--batch", type=int, default=12, help="tests for one program")
    parser.add_argument("--cargo-arg", action="append", default=[], help="option for cargo")
    options = parser.parse_args()
    if options.batch < 1:
        parser.error("--batch must be positive")
    if options.jobs is not None and options.jobs < 0:
        parser.error("--jobs must be nonnegative (0 selects automatically)")

    packages = [f"--package={name}" for name in options.package] or ["--workspace"]
    targets = ["--lib"] if options.lib else []
    targets.extend(f"--bin={name}" for name in options.bin)
    targets.extend(f"--test={name}" for name in options.test)
    programs = build([*packages, *targets, f"--profile={options.profile}", *options.cargo_arg])
    jobs = options.jobs or workers()
    start = shown = time.monotonic()
    totals, failures, times = [0, 0, 0], [], []
    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        listed = pool.map(lambda p: batches(*p, options.words, options.batch, options.ignored), programs)
        work = [batch for group in listed for batch in group]
        print(f"{sum(len(b[2]) for b in work)} tests, {jobs} programs at a time", flush=True)
        futures = [pool.submit(run, batch, options.ignored) for batch in work]
        for done, future in enumerate(concurrent.futures.as_completed(futures), 1):
            (program, _, names), result, seconds = future.result()
            times.append((seconds, Path(program).name, names))
            summary = SUMMARY.search(result.stdout)
            if summary:
                totals = [a + int(b) for a, b in zip(totals, summary.groups())]
            if result.returncode or not summary:
                # A crash has no summary. Name the whole batch then.
                failures += FAILED.findall(result.stdout) or names
                print(result.stdout, flush=True)
            if time.monotonic() - shown > 10:
                shown = time.monotonic()
                print(f"{done}/{len(work)} batches, {shown - start:.0f} s", flush=True)
    for seconds, program, names in sorted(times, reverse=True)[:3]:
        print(f"slow: {seconds:.0f} s in {program}: {' '.join(names)}")
    passed, failed, ignored = totals
    print(f"{passed} passed, {failed} failed, {ignored} ignored in {time.monotonic() - start:.0f} s")
    for name in failures:
        print(f"FAILED {name}")
    return 1 if failures or not passed else 0


if __name__ == "__main__":
    sys.exit(main())
