#!/usr/bin/env python3
"""Build the workspace tests once and run them in parallel processes.
Executables with many tests are split into shards, and every listed test runs exactly once.

Usage: run-tests.py [-j N] [--timeout S] [cargo test selection, e.g. -p crt-core --test death]
Run it in the root of a checkout. The exit code is 1 when a build or a test fails.
"""
import argparse, concurrent.futures as cf, json, os, pathlib, re, subprocess, sys, time

sys.dont_write_bytecode = True
import jobs

ap = argparse.ArgumentParser()
ap.add_argument("-j", type=int, help="least number of processes, two test threads each; more run when jobs.py grants a larger share")
ap.add_argument("--timeout", type=int, default=900)
opt, select = ap.parse_known_args()
share = jobs.take()
os.nice(5)
opt.j = max(opt.j or 4, share // 2)
start = time.time()
build = subprocess.run(
    ["cargo", "test", "--locked", "--no-run", "--message-format=json", *(select or ["--workspace"])],
    stdout=subprocess.PIPE, text=True)
if build.returncode:
    for line in build.stdout.splitlines():
        msg = json.loads(line).get("message") if line.startswith("{") else None
        if isinstance(msg, dict) and msg.get("level") == "error":
            print(msg["rendered"])
    sys.exit(1)
bins = []
for line in build.stdout.splitlines():
    row = json.loads(line) if line.startswith("{") else {}
    if row.get("reason") == "compiler-artifact" and row.get("executable") and row["profile"]["test"]:
        bins.append((row["target"]["name"], row["executable"], str(pathlib.Path(row["manifest_path"]).parent)))
print(f"build {time.time() - start:.0f}s, {len(bins)} test executables", flush=True)

# Seconds per test of each executable in earlier runs. Slow executables get smaller shards and start first.
SHARD, SECONDS = 24, 20
PACE = pathlib.Path(json.loads((jobs.HERE / "packages.json").read_text())["policy"]["root"]) / "jobs" / "pace.json"
try:
    pace = json.loads(PACE.read_text())
except (OSError, ValueError):
    pace = {}

def shards(item):
    name, exe, cwd = item
    listed = subprocess.run([exe, "--list", "--format", "terse"], cwd=cwd, text=True, check=True, stdout=subprocess.PIPE).stdout
    tests = [l[:-len(": test")] for l in listed.splitlines() if l.endswith(": test")]
    size = min(SHARD, max(2, int(SECONDS / pace[name]))) if pace.get(name) else SHARD
    parts = max(1, -(-len(tests) // size))
    return [(name, exe, cwd, tests[i::parts]) for i in range(parts)] if tests else []

def run(item):
    name, exe, cwd, tests = item
    t = time.time()
    env = {**os.environ, "CARGO_MANIFEST_DIR": cwd}
    try:
        p = subprocess.run([exe, "--test-threads=2", "--exact", *tests], cwd=cwd, env=env, text=True, timeout=opt.timeout,
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        ran = sum(int(n) for n in re.findall(r"^running (\d+) tests?$", p.stdout, re.M)[:1])
        if not p.returncode and ran != len(tests):
            return name, 1, f"ran {ran} of {len(tests)} listed tests\n{p.stdout}", time.time() - t
        return name, p.returncode, p.stdout, time.time() - t
    except subprocess.TimeoutExpired as e:
        return name, 124, f"timed out after {opt.timeout}s\n{e.stdout or ''}", time.time() - t

t = time.time(); failed = 0; slow = []; spent = {}
with cf.ThreadPoolExecutor(opt.j) as pool:
    work = sorted((w for part in pool.map(shards, bins) for w in part), key=lambda w: -len(w[3]) * pace.get(w[0], 1))
    total = sum(len(w[3]) for w in work)
    for (name, _, _, tests), (_, code, out, took) in zip(work, pool.map(run, work)):
        slow.append((took, name))
        if not code:
            spent.setdefault(name, []).append(took / len(tests))
        if code:
            failed += 1
            print(f"FAILED {name} (exit {code})\n{str(out)[-6000:]}")
print(f"tests {time.time() - t:.0f}s, {total} tests in {len(work)} processes, failed processes: {failed}; slowest:",
      ", ".join(f"{n} {s:.0f}s" for s, n in sorted(slow, reverse=True)[:5]))
if spent:
    new = PACE.with_suffix(f".{os.getpid()}")
    new.write_text(json.dumps(pace | {k: round(sum(v) / len(v), 3) for k, v in spent.items()}))
    new.replace(PACE)  # atomic, because other lanes read it
sys.exit(bool(failed))
