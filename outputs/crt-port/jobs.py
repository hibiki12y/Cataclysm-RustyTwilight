#!/usr/bin/env python3
"""Share the computer between lanes: run a command with as many jobs as are free now.

Usage: jobs.py COMMAND [ARG...]     e.g. jobs.py cargo clippy --workspace, or jobs.py cmake --build DIR
The command gets its share as CARGO_BUILD_JOBS, CMAKE_BUILD_PARALLEL_LEVEL and CRT_JOBS.
All lanes draw from the pool "jobs_total" in packages.json. The kernel frees the share when the command ends or is killed.
"""
import fcntl, json, os, pathlib, re, sys, time

HERE = pathlib.Path(__file__).resolve().parent
STEP = 4            # jobs in one slot
LEAST, MOST = 12, 32  # most of the time of a build goes into one large crate, so more jobs than this stay idle
WAIT = 180          # seconds to wait for a share before starting with the least
# MemAvailable does not show what a command that has just started will use: count GROWTH GiB for each start in the last SETTLE seconds.
# Measured: a test build of one crate takes up to 7 GiB, cargo check of one crate 1 GiB. So a check may use a part of the reserve.
GROWTH, SETTLE = 7, 60
CHECK_GROWTH, CHECK_RESERVE = 2, 20
BN_GIB = 4          # one BN test process; these scripts start one for each job
BN_SCRIPTS = ("native-save-smoke.py", "capture-native.sh")


def runs_bn():
    """Does the command start BN test processes, by its own words or in a script that it names?"""
    def text(word):
        path = pathlib.Path(word)
        try:
            return path.read_text(errors="ignore") if path.is_file() and path.stat().st_size < 1 << 20 else ""
        except OSError:
            return ""
    return any(name in word or name in text(word) for word in sys.argv[1:] for name in BN_SCRIPTS)


def available_gib():
    text = pathlib.Path("/proc/meminfo").read_text()
    return int(text.split("MemAvailable:")[1].split()[0]) / 2**20


def promised_gib(room, add=0):
    """Memory that commands started in the last SETTLE seconds may still take. "add" records one more. Call it with the gate locked."""
    log = room / "promised"
    now = time.time()
    recent = []
    for line in log.read_text().splitlines() if log.exists() else []:
        at, gib = map(float, line.split())
        if 0 <= now - at < SETTLE:
            recent.append((at, int(gib)))
    if add:
        log.write_text("".join(f"{at} {gib}\n" for at, gib in recent + [(now, add)]))
    return sum(gib for _, gib in recent)


def is_first(room, ticket):
    """Whether no living process has waited longer. Without this the start is a matter of luck. Call it with the gate locked."""
    for other in sorted(room.glob("wait-*")):
        if other == ticket:
            break
        if pathlib.Path("/proc", other.name.rsplit("-", 1)[1]).exists():
            return False
        other.unlink(missing_ok=True)
    return True


def is_small_check():
    words = sys.argv[1:]
    return words[:2] == ["cargo", "check"] and "-p" in words and not {"--workspace", "--all-targets", "--tests"} & set(words)


def own_target():
    """Stop when a lane is about to build into the directory of another lane, for example after sourcing its settings."""
    lane = lambda path: re.search(r"/(lane-\d+|repair-\d+|integration(?:-(?:\d+|b)(?=[-/]|$))?)(?=[-/]|$)", path or "")
    here, target = lane(os.getcwd()), lane(os.environ.get("CARGO_TARGET_DIR"))
    if here and target and here[1] != target[1]:
        sys.exit(f"jobs.py: this is {here[1]}, but CARGO_TARGET_DIR belongs to {target[1]}. "
                 f"Keep scripts and logs in {here[1]}-tmp: all agents share one scratchpad directory.")


def take():
    """Lock slots and return the number of jobs. The locks stay open for this process and its children."""
    own_target()
    if os.environ.get("CRT_JOBS"):
        return int(os.environ["CRT_JOBS"])
    cfg = json.loads((HERE / "packages.json").read_text())["policy"]
    room = pathlib.Path(cfg["root"]) / "jobs"
    room.mkdir(parents=True, exist_ok=True)
    start, told = time.time(), False
    small, bn = is_small_check(), runs_bn()
    ticket = room / f"wait-{start:.3f}-{os.getpid()}"
    ticket.touch()
    reserve = min(CHECK_RESERVE, cfg["memory_reserve_gib"]) if small else cfg["memory_reserve_gib"]
    while True:
        with open(room / "gate", "w") as gate:  # one process chooses at a time
            fcntl.flock(gate, fcntl.LOCK_EX)
            free = []
            for i in range(cfg["jobs_total"] // STEP):
                fd = os.open(room / f"slot-{i:02}", os.O_CREAT | os.O_RDWR, 0o600)
                try:
                    fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    free.append(fd)
                except BlockingIOError:
                    os.close(fd)
            # Leave half of the rest for the next lane.
            want = min(max(len(free) // 2, LEAST // STEP), MOST // STEP)
            waited = time.time() - start
            spare = available_gib() - promised_gib(room) - reserve
            # A lack of jobs only slows a build down, but a lack of memory kills programs of the user: never start without memory.
            if spare > 0 and free and (len(free) >= want or waited > WAIT) and (small or is_first(room, ticket)):
                for fd in free[want:]:
                    os.close(fd)
                for fd in free[:want]:
                    os.set_inheritable(fd, True)
                jobs = max(min(len(free), want) * STEP, LEAST)
                growth = CHECK_GROWTH if small else GROWTH
                if bn:
                    jobs = max(min(jobs, int(spare // BN_GIB)), 1)
                    growth = max(growth, jobs * BN_GIB)
                ticket.unlink(missing_ok=True)
                promised_gib(room, add=growth)
                break
            for fd in free:
                os.close(fd)
        if not told:
            print(f"jobs.py: waiting for a share ({len(free) * STEP} jobs, {available_gib():.0f} GiB free, {promised_gib(room)} GiB promised)", file=sys.stderr, flush=True)
            told = True
        time.sleep(2)
    # Builds can be repeated. If memory runs out all the same, earlyoom must stop them and not a long run of the user.
    pathlib.Path("/proc/self/oom_score_adj").write_text("700")
    os.environ.update(CRT_JOBS=str(jobs), CARGO_BUILD_JOBS=str(jobs), CMAKE_BUILD_PARALLEL_LEVEL=str(jobs))
    print(f"jobs.py: {jobs} jobs", file=sys.stderr, flush=True)
    return jobs


def run(cmd, *, kind=None, jobs=None, prio=1, cwd=None, env=None, log=None, status=None, tag=""):
    """Run a command (list of words) under the pool and return its exit code; 75 when it was stopped 5 times to give memory back.

    kind, jobs: found from the command when None. prio: 0 for trains and release checks, 1 for all others.
    env: added to the present environment. log: file that gets stdout and stderr (appended). tag: free text for peaks.jsonl.
    status: JSON file, replaced at each change: {"state": "waiting", "position": 3} | {"state": "running", "jobs": 4, "since": time}
    | {"state": "done", "code": 0}. The command runs in bwrap, so it ends together with this process.
    """
    raise NotImplementedError("stub")


if __name__ == "__main__":
    if len(sys.argv) < 2 or sys.argv[1] in ("-h", "--help"):
        sys.exit(__doc__)
    take()
    os.nice(5)  # keep the user's own programs responsive
    os.execvp(sys.argv[1], sys.argv[1:])
