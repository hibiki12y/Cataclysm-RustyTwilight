#!/usr/bin/env python3
"""Share the computer between lanes: run a command when its memory and its jobs are free, and stop it when the owner needs the memory.

Usage: jobs.py COMMAND [ARG...]     e.g. jobs.py cargo clippy --workspace, or jobs.py cmake --build DIR
The command gets its share as CARGO_BUILD_JOBS, CMAKE_BUILD_PARALLEL_LEVEL and CRT_JOBS. A command inside it runs directly.
Before the start the pool books the memory that commands of the same kind took before. A command that was stopped to give
memory back starts again by itself, at most 5 times; then the exit code is 75. All ends together with this process.
"""
import contextlib, ctypes, fcntl, json, os, pathlib, re, signal, statistics, subprocess, sys, threading, time

HERE = pathlib.Path(__file__).resolve().parent
TICK = .5           # seconds between two looks at the memory
STOPS = 5           # how often a stopped command starts again
SMALL, PASS = 4, 120  # a command that books less than 4 GiB may pass the first in the queue until that has waited 2 minutes, but never a train
SAMPLES, KEEP = 5, 30
CARGO = ("check", "check-ws", "clippy", "suite", "crate", "client", "release", "ws", "doc")
BN_GIB = 4          # one BN test process; these scripts start one for each job
BN_SCRIPTS = ("native-save-smoke.py", "capture-native.sh")
# GiB of each kind before there are SAMPLES peaks of it (measured in wave 2 and in seeded lanes)
FIRST = {"check": 1.5, "check-ws": 3.8, "suite": 4.5, "crate": 5.5, "client": 4.6, "release": 4.5, "ws": 6.8, "doc": 3.3, "clippy": 4.3, "cmake": 8, "bn": 6.8, "other:upgrade-history.sh": 3.5}
YOUNG = 90  # seconds in which a command still has its peak before it
OTHER, WIDE_WS = 2.5, 9.8  # everything else: of 223 scripts of the agents, 98 of 100 took at most 2.4; the tests of the workspace with more than 16 jobs
# GiB, GiB, GiB, jobs; command_limit: seconds after which a command is ended, because one that hangs keeps its share
LIMITS = {"reserve": 30, "shed": 22, "shed_all": 15, "cpus": 64, "command_limit": 2 * 3600, "meminfo": "/proc/meminfo"}


read = {}  # packages.json at its last change


def config():
    """The limits of policy.flow in packages.json as they are now. CRT_POOL (JSON) replaces them and "room" in tests."""
    path = HERE / "packages.json"
    stamp = path.stat().st_mtime_ns
    if read.get("stamp") != stamp:
        try:
            read.update(stamp=stamp, policy=json.loads(path.read_text())["policy"])
        except ValueError:  # somebody writes it at this moment
            if "policy" not in read:
                raise
    policy = read["policy"]
    cfg = LIMITS | {"room": policy["root"] + "/jobs"} | policy.get("flow", {}) | json.loads(os.environ.get("CRT_POOL", "{}"))
    return cfg | {"room": pathlib.Path(cfg["room"])}


def available_gib(cfg):
    return int(pathlib.Path(cfg["meminfo"]).read_text().split("MemAvailable:")[1].split()[0]) / 2**20


def tree_gib(pid):
    """Memory of a process and everything below it that nobody else can use."""
    total, todo = 0, [pid]
    while todo:
        path = pathlib.Path("/proc", str(todo.pop()))
        with contextlib.suppress(OSError, IndexError):
            total += int((path / "status").read_text().split("RssAnon:")[1].split()[0])
        with contextlib.suppress(OSError):
            for task in os.listdir(path / "task"):
                with contextlib.suppress(OSError):
                    todo += (path / "task" / task / "children").read_text().split()
    return total / 2**20


def replace(path, data):
    new = path.with_name(f".{path.name}.{os.getpid()}")
    new.write_text(json.dumps(data))
    new.replace(path)


@contextlib.contextmanager
def gate(room):
    """One process chooses at a time."""
    room.mkdir(parents=True, exist_ok=True)
    with open(room / "gate", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield


def alive(pid):
    try:
        return pathlib.Path("/proc", str(pid), "stat").read_text().rsplit(")", 1)[1].split()[0] != "Z"
    except OSError:
        return False


def running(room):
    """The commands that run now: {boss, at, kind, book, jobs, prio, use, tag}."""
    found = []
    for path in room.glob("run-*"):
        if not alive(path.name.removeprefix("run-")):
            path.unlink(missing_ok=True)  # its supervisor was killed, and the kernel ended the command with it
            continue
        with contextlib.suppress(OSError, ValueError):
            found.append(json.loads(path.read_text()))
    return found


def queue(room):
    """Waiting commands as (prio, since, pid), the first one first. The version before had no prio in the name."""
    found = []
    for path in room.glob("wait-*"):
        since, *prio, pid = path.name.split("-")[1:]
        if alive(pid):
            found.append((int(prio[0]) if prio else 1, float(since), int(pid)))
        else:
            path.unlink(missing_ok=True)
    return sorted(found)


def promised_gib(room):
    """What commands that the version before started in the last minute may still take. Needed only while versions change."""
    try:
        rows = [line.split() for line in (room / "promised").read_text().splitlines()]
    except OSError:
        return 0
    # It wrote 7 GiB for each start. Measured: most test builds take 3 to 5 GiB, and after some seconds MemAvailable shows a part of it.
    return sum(min(float(gib), 4) for at, gib in rows if 0 <= time.time() - float(at) < 30)


def sample(cfg):
    """The memory now. One line of it goes to samples.jsonl every 30 s, as long as any command runs or waits."""
    jobs = running(cfg["room"])
    row = {"at": round(time.time()), "available": round(available_gib(cfg), 2), "own": round(sum(j["use"] for j in jobs), 2),
           "running": len(jobs), "waiting": len(queue(cfg["room"]))}
    log = cfg["room"] / "samples.jsonl"
    log.parent.mkdir(parents=True, exist_ok=True)
    if not log.exists() or time.time() - log.stat().st_mtime >= 30:
        with open(log, "a") as out:
            out.write(json.dumps(row) + "\n")
    return row


def script_text(word):
    path = pathlib.Path(word)
    try:
        return path.read_text(errors="ignore") if path.is_file() and path.stat().st_size < 1 << 20 else ""
    except OSError:
        return ""


def kind_of(words):
    """Commands of one kind take about the same memory. A command without a kind is known by the name of its program."""
    if any(name in word or name in script_text(word) for word in words for name in BN_SCRIPTS):
        return "bn"
    line = " ".join(words)
    if "clippy" in line:
        return "clippy"
    if "cargo check" in line:
        return "check-ws" if re.search(r"--(workspace|all-targets|tests)\b", line) or not re.search(r" -p\b| --package\b", line) else "check"
    if "run-tests.py" in line or "cargo test" in line:
        if re.search(r" --doc\b", line):  # took .9 GiB; with the booking of the whole workspace it kept all others waiting
            return "doc"
        packages = set(re.findall(r"(?:-p|--package)[ =](\S+)", line))
        if not packages or "--workspace" in line:
            return "ws"
        if packages != {"crt-core"}:
            return "client"
        return "suite" if re.search(r" --(test|bin|lib|example)\b", line) else "crate"
    if "cargo build" in line:
        return "release" if "--release" in line else "client"
    if "cmake" in line:
        return "cmake"
    plain = r"env|timeout|nice|sh|bash|zsh|python3?|time|[\d.]+[smh]?|-\S*|\w+=\S*"
    return next((f"other:{pathlib.Path(w).name}" for w in line.split() if not re.fullmatch(plain, pathlib.Path(w).name) and "=" not in w), "other")


def booking(room, kind, jobs):
    """The upper quartile of the last peaks of this kind with as many jobs. A run that built nothing says nothing about a build."""
    peaks = []
    with contextlib.suppress(OSError), open(room / "peaks.jsonl", "rb") as log:
        log.seek(max(0, log.seek(0, 2) - (1 << 20)))
        for line in log.read().decode(errors="ignore").splitlines():
            with contextlib.suppress(ValueError, KeyError, TypeError):
                row = json.loads(line)
                # A build with an error ends early. After a finished build a red test changes nothing about the peak.
                if (row["kind"], row["jobs"]) == (kind, jobs) and (row["code"] == 0 or row.get("whole")) and row.get("built", True):
                    peaks.append(row["peak"])
    peaks = peaks[-KEEP:]
    seen = statistics.quantiles(peaks, n=4, method="inclusive")[2] if len(peaks) > 1 else sum(peaks)
    if len(peaks) >= SAMPLES:
        return max(seen, .3)
    first = WIDE_WS if kind == "ws" and jobs > 16 else max(FIRST["bn"], BN_GIB * jobs) if kind == "bn" else FIRST.get(kind, OTHER)
    return max(seen, first)


def least(room, kind, jobs, prio):
    """The smallest booking with which this command could start."""
    return booking(room, kind, 1 if kind == "bn" else jobs or (16 if prio == 0 else 4))


def hopeless(room, first, spare, now):
    """The first in the queue cannot start even when all our commands end: others hold the memory. Then its place must not stop the rest."""
    try:
        need = float(next(room.glob(f"wait-*-{first[2]}")).read_text())
    except (OSError, StopIteration, ValueError):  # a ticket of the version before says nothing
        return False
    return spare + sum(max(j["book"], j["use"]) for j in now) < need


def share(cfg, kind, jobs, prio, since):
    """(jobs, booked GiB) when the command may start now, else None. Call it with the gate locked."""
    room, now = cfg["room"], running(cfg["room"])
    used = sum(j["jobs"] for j in now)
    jobs = jobs or (16 if prio == 0 else 8 if used < cfg["cpus"] / 2 else 4)
    # What a running command will still take is its booking without what it uses now: MemAvailable already lacks the latter.
    # The peaks do not come together. Measured with 8 to 14 commands: in 2 minutes all of them together grow by at most 10 GiB in 95 of
    # 100 cases, half of what their bookings leave open. A build has its peak early, so a long run counts little. With less than 0.8 for
    # the young ones, many starts at once took too much of the reserve (test_owner_takes_memory).
    rest = lambda j: max(0, j["book"] - j["use"]) * (0.8 if time.time() - j["at"] < YOUNG else 0.25)
    spare = available_gib(cfg) - sum(map(rest, now)) - promised_gib(room) - cfg["reserve"]
    if kind == "bn":
        jobs = max(1, min(jobs, int(spare // BN_GIB)))
    book = booking(room, kind, jobs)
    first = queue(room)[0]
    passes = first[2] == os.getpid() or book < SMALL and first[0] and time.time() - first[1] < PASS or hopeless(room, first, spare, now)
    return (jobs, book) if passes and spare >= book and used + jobs <= cfg["cpus"] else None


def before_exec():
    # If all else fails, earlyoom must stop this command and not a long run of the owner.
    pathlib.Path("/proc/self/oom_score_adj").write_text("700")
    os.nice(10)
    ctypes.CDLL(None).prctl(1, signal.SIGKILL)  # PR_SET_PDEATHSIG


def boxed(cmd):
    """In its own process space, so that all programs of the command end with it. A command that brings its own bwrap must do the same."""
    return cmd if cmd[0] == "bwrap" else ["bwrap", "--unshare-pid", "--die-with-parent", "--dev-bind", "/", "/", "--proc", "/proc", "--", *cmd]


def too_much(cfg, mine):
    """Whether this command must give its memory back. Call it with the gate locked."""
    free = available_gib(cfg)
    if free >= cfg["shed"]:
        return False
    # One command after the other: the youngest has the least work to lose, and a train goes last.
    return free < cfg["shed_all"] or max(running(cfg["room"]), key=lambda j: (j["prio"], j["at"]))["boss"] == mine


def run(cmd, *, kind=None, jobs=None, prio=1, cwd=None, env=None, log=None, status=None, tag=""):
    """Run a command (list of words) under the pool and return its exit code; 75 when it was stopped too often to give memory back.

    kind, jobs: found from the command when None. prio: 0 for trains, play and the main session, 1 for all others.
    env: added to the present environment. log: file that gets stdout and stderr (appended). tag: free text for peaks.jsonl.
    status: JSON file, replaced at each change: {"state": "waiting", "position": 3} | {"state": "running", "jobs": 4, "since": time}
    | {"state": "done", "code": 0}. The command ends together with this process. Call it in the main thread.
    """
    cmd, kind, since, me = [str(w) for w in cmd], kind or kind_of(cmd), time.time(), os.getpid()
    room = config()["room"]
    room.mkdir(parents=True, exist_ok=True)
    ticket, mine, child, told = room / f"wait-{since:.3f}-{prio}-{me}", room / f"run-{me}", [], {}

    def tell(**state):
        if status and state != told:
            told.clear()
            told.update(state)
            replace(pathlib.Path(status), state)

    def end_child():
        for p in child:
            with contextlib.suppress(OSError):
                os.killpg(p.pid, signal.SIGKILL)
            p.wait()
        child.clear()
        mine.unlink(missing_ok=True)

    def quit_now(sig, _):
        end_child()
        ticket.unlink(missing_ok=True)
        tell(state="done", code=128 + sig)
        os._exit(128 + sig)

    if threading.current_thread() is threading.main_thread():
        for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
            if signal.getsignal(sig) != signal.SIG_IGN:  # nohup and "&" of a script switch some of them off
                signal.signal(sig, quit_now)
    out = open(log, "ab", buffering=0) if log else None

    def say(text):
        line = f"jobs.py: {text}\n"
        out.write(line.encode()) if out else print(line, end="", file=sys.stderr, flush=True)

    try:
        for stops in range(STOPS + 1):
            ticket.write_text(f"{least(room, kind, jobs, prio):.2f}")
            waited = False
            while True:
                cfg = config()
                with gate(room):
                    got = share(cfg, kind, jobs, prio, since)
                    if got:
                        n, book = got
                        extra = {**(env or {}), "CRT_JOBS": str(n), "CARGO_BUILD_JOBS": str(n), "CMAKE_BUILD_PARALLEL_LEVEL": str(n)}
                        start = time.time()
                        begun = out.seek(0, 2) if out else 0
                        p = subprocess.Popen(boxed(cmd), cwd=cwd, env=os.environ | extra, stdout=out, stderr=out and subprocess.STDOUT,
                                             start_new_session=True, preexec_fn=before_exec)
                        child.append(p)
                        row = {"boss": me, "at": start, "kind": kind, "book": round(book, 2), "jobs": n, "prio": prio, "use": 0, "tag": tag}
                        replace(mine, row)
                        ticket.unlink(missing_ok=True)
                        break
                    place = [pid for _, _, pid in queue(room)].index(me) + 1
                    sample(cfg)
                tell(state="waiting", position=place)
                if not waited:
                    say(f"{kind} waits for memory or jobs, position {place}")
                    waited = True
                time.sleep(2 * TICK)
            say(f"{n} jobs, {book:.1f} GiB booked for {kind}")
            tell(state="running", jobs=n, since=start)
            peak, stopped, late = 0, False, False
            while p.poll() is None and not stopped and not late:
                row["use"] = round(tree_gib(p.pid), 2)
                peak = max(peak, row["use"])
                replace(mine, row)
                cfg = config()
                if available_gib(cfg) < cfg["shed"]:
                    with gate(room):
                        stopped = too_much(cfg, me)
                        if stopped:
                            free, freed = available_gib(cfg), row["use"] / 2
                            end_child()
                            until = time.time() + 1.5  # the kernel shows the memory as free a little later; else others would stop too
                            time.sleep(.2)
                            while available_gib(cfg) < free + freed and time.time() < until:
                                time.sleep(.05)
                        sample(cfg)
                else:
                    sample(cfg)
                if not stopped and time.time() - start > cfg["command_limit"]:
                    late = True
                    end_child()
                    say(f"ended after {cfg['command_limit'] / 60:.0f} minutes, the limit of one command")
                with contextlib.suppress(subprocess.TimeoutExpired):
                    if not stopped and not late:
                        p.wait(TICK)
            if not stopped:
                end_child()
                code = 124 if late else p.returncode if p.returncode >= 0 else 128 - p.returncode
                built = {}
                if out and kind in CARGO:
                    with open(log, "rb") as f:
                        f.seek(begun)
                        text = f.read()
                    built = {"built": bool(re.search(rb"^\s*(Compiling|Checking) ", text, re.M)), "whole": bool(re.search(rb"^\s*Finished \S", text, re.M))}
                with open(room / "peaks.jsonl", "a") as f:
                    f.write(json.dumps({"kind": kind, "jobs": n, "peak": peak, "book": row["book"], "seconds": round(time.time() - start), "at": round(start),
                                        "code": code if late else p.returncode, **built, "tag": tag, "cwd": str(cwd or os.getcwd()), "cmd": " ".join(cmd)[-200:]}) + "\n")
                tell(state="done", code=code)
                return code
            say(f"stopped to give memory back, {peak:.1f} GiB" + ("" if stops == STOPS else "; it starts again by itself"))
        tell(state="done", code=75)
        return 75
    finally:
        end_child()
        ticket.unlink(missing_ok=True)
        if out:
            out.close()


def own_target():
    """Stop when a lane is about to build into the directory of another lane, for example after sourcing its settings."""
    lane = lambda path: re.search(r"/(lane-\d+|repair-\d+|integration(?:-(?:\d+|b)(?=[-/]|$))?)(?=[-/]|$)", path or "")
    here, target = lane(os.getcwd()), lane(os.environ.get("CARGO_TARGET_DIR"))
    if here and target and here[1] != target[1]:
        sys.exit(f"jobs.py: this is {here[1]}, but CARGO_TARGET_DIR belongs to {target[1]}. "
                 f"Keep scripts and logs in {here[1]}-tmp: all agents share one scratchpad directory.")


if __name__ == "__main__":
    if len(sys.argv) < 2 or sys.argv[1] in ("-h", "--help"):
        sys.exit(__doc__)
    own_target()
    if os.environ.get("CRT_JOBS"):  # the command around this one holds a share
        os.execvp(sys.argv[1], sys.argv[1:])
    sys.exit(run(sys.argv[1:], tag=os.environ.get("CRT_TAG", "")))
