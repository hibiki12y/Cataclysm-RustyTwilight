#!/usr/bin/env python3
"""Build the workspace tests once and run them in parallel processes.
Executables with many tests are split into shards, and every listed test runs exactly once.
An ignored (extended) test can take minutes, so each gets a process and the whole --timeout for itself.

Usage: run-tests.py [--timeout S] [cargo test selection] [FILTER...] [-- --ignored | --include-ignored]
  run-tests.py                                             the whole workspace
  run-tests.py -p cataclysm-rusty-twilight --bin crt campaign::weather   only tests whose path contains the text
  run-tests.py -p crt-core --test death                    a file in tests/, also when a suite in tests/suites/ holds it
  run-tests.py --release -- --ignored                      the extended tests of CI
Run it in the root of a checkout. The exit code is 1 when a build or a test fails, or when nothing matches.
"""
import argparse, atexit, concurrent.futures as cf, json, os, pathlib, re, shutil, subprocess, sys, tempfile, time

sys.dont_write_bytecode = True
import jobs

if not os.environ.get("CRT_JOBS") and not {"-h", "--help"} & set(sys.argv[1:]):  # under the pool: it measures, stops and repeats this run
    os.execv(sys.executable, [sys.executable, "-B", jobs.__file__, sys.executable, "-B", os.path.abspath(__file__), *sys.argv[1:]])

ap = argparse.ArgumentParser()
ap.add_argument("-j", type=int, help="least number of processes, two test threads each; more run when jobs.py grants a larger share")
ap.add_argument("--timeout", type=int, default=900)
opt, given = ap.parse_known_args(sys.argv[1:sys.argv.index("--")] if "--" in sys.argv else None)
which = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
if set(which) - {"--ignored", "--include-ignored"}:
    ap.error(f"after -- only --ignored or --include-ignored is supported, not {which}")

VALUE = {"-p", "--package", "--test", "--bin", "--example", "--bench", "--features", "-F", "--exclude", "--target",
         "--target-dir", "--manifest-path", "--profile", "--config", "--color", "-Z"}
def suite_of(name):
    """Name the executable that holds tests/NAME.rs. Suites list files as: #[path = "../NAME.rs"]"""
    for path in pathlib.Path("crates").glob("*/tests/suites/*.rs"):
        if f'"../{name}.rs"' in path.read_text():
            return path.stem
select, filters, only, whole = [], [], {}, set()
row = iter(given)
for arg in row:
    if arg.startswith("--test="):
        arg, value = arg.split("=", 1)
    elif arg in VALUE:
        value = next(row, None) or ap.error(f"{arg} needs a value")
    else:
        (select if arg.startswith("-") else filters).append(arg)
        continue
    if arg == "--test":
        suite = suite_of(value)
        if suite:
            only.setdefault(suite, []).append(value + "::")
            value = suite
        else:
            whole.add(value)
    select += [arg, value]
jobs.own_target()
share = int(os.environ["CRT_JOBS"])
opt.j = max(opt.j or 4, share if which == ["--ignored"] else share // 2)  # an extended test uses one thread
start = time.time()
build = subprocess.run(
    ["cargo", "test", "--locked", "--no-run", "--message-format=json", *(select if {a.split("=")[0] for a in select} & {"-p", "--package", "--workspace", "--manifest-path"} else ["--workspace", *select])],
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

# Seconds per test of each executable, and of each extended test, in earlier runs.
# Slow executables get smaller shards and start first. An extended test without a time starts before all others.
SHARD, SECONDS = 24, 20
PACE = jobs.config()["room"] / "pace.json"
try:
    pace = json.loads(PACE.read_text())
except (OSError, ValueError):
    pace = {}

def shards(item):
    name, exe, cwd = item
    def listed(*flags):
        out = subprocess.run([exe, "--list", "--format", "terse", *flags], cwd=cwd, text=True, check=True, stdout=subprocess.PIPE).stdout
        return [l[:-len(": test")] for l in out.splitlines() if l.endswith(": test")]
    tests = listed(*which)
    if name in only and name not in whole:
        tests = [t for t in tests if t.startswith(tuple(only[name]))]
    if filters:
        tests = [t for t in tests if any(f in t for f in filters)]
    extended = set(listed("--ignored")) if which else set()
    alone = [(f"{name} {t}", exe, cwd, [t]) for t in tests if t in extended]
    tests = [t for t in tests if t not in extended]
    size = min(SHARD, max(2, int(SECONDS / pace[name]))) if pace.get(name) else SHARD
    parts = max(1, -(-len(tests) // size))
    return alone + ([(name, exe, cwd, tests[i::parts]) for i in range(parts)] if tests else [])

def run(item):
    name, exe, cwd, tests = item
    t = time.time()
    env = {**os.environ, "CARGO_MANIFEST_DIR": cwd}
    try:
        p = subprocess.run([exe, "--test-threads=2", "--exact", *which, *tests], cwd=cwd, env=env, text=True, timeout=opt.timeout,
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        ran = sum(int(n) for n in re.findall(r"^running (\d+) tests?$", p.stdout, re.M)[:1])
        if not p.returncode and ran != len(tests):
            return name, 1, f"ran {ran} of {len(tests)} listed tests\n{p.stdout}", time.time() - t
        return name, p.returncode, p.stdout, time.time() - t
    except subprocess.TimeoutExpired as e:
        return name, 124, f"timed out after {opt.timeout}s\n{e.stdout or ''}", time.time() - t

# Tests name their directories by the number of their process. Each command of a lane has its own process space, so the numbers come
# again, and what a stopped run left behind would make the next one fail. So each run gets a directory of its own.
os.environ["TMPDIR"] = own = tempfile.mkdtemp(prefix="tests-")
atexit.register(shutil.rmtree, own, ignore_errors=True)
t = begun = time.time(); failed = ignored = 0; slow = []; spent = {}
with cf.ThreadPoolExecutor(opt.j) as pool:
    work = sorted((w for part in pool.map(shards, bins) for w in part), key=lambda w: -len(w[3]) * pace.get(w[0], opt.timeout if " " in w[0] else 1))
    total = sum(len(w[3]) for w in work)
    for (name, _, _, tests), (_, code, out, took) in zip(work, pool.map(run, work)):
        slow.append((took, name))
        ignored += sum(int(n) for n in re.findall(r"^test result: .*?(\d+) ignored", str(out), re.M)[-1:])
        if not code:
            spent.setdefault(name, []).append(took / len(tests))
        if code:
            failed += 1
            print(f"FAILED {name} (exit {code})\n{str(out)[-6000:]}")
if not total:
    sys.exit(f"no test matches {filters or select}")
print(f"tests {time.time() - t:.0f}s, {total - ignored} tests ({ignored} more ignored) in {len(work)} processes, failed processes: {failed}; slowest:",
      ", ".join(f"{n} {s:.0f}s" for s, n in sorted(slow, reverse=True)[:5]))
if spent:
    new = PACE.with_suffix(f".{time.time_ns()}")  # not the pid: each lane has its own pid namespace
    new.write_text(json.dumps(pace | {k: round(sum(v) / len(v), 3) for k, v in spent.items()}))
    new.replace(PACE)  # atomic, because other lanes read it
if not failed and os.environ.get("CARGO_TARGET_DIR"):  # copies of the game data that green tests leave in the target directory, up to 1 GiB
    for path in pathlib.Path(os.environ["CARGO_TARGET_DIR"], "tmp").glob("*"):
        if path.lstat().st_mtime >= begun:
            shutil.rmtree(path, ignore_errors=True) if path.is_dir() and not path.is_symlink() else path.unlink(missing_ok=True)
sys.exit(bool(failed))
