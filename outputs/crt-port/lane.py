#!/usr/bin/env python3
"""The checkout of a task and every build in it. Usage: lane.py TOKEN COMMAND [ARG...]

open                  create or refresh the checkout of the task and say what is in it
check [ARGS]          cargo check; without ARGS the whole workspace. Fastest while you write: check -p crt-core
test [SELECTION]      run-tests.py, for example: test -p crt-core --test reach, or: test -p crt-core --lib world::rules
clippy [ARGS]         clippy with warnings as errors
clippy-old            all findings of clippy 1.75 in one list. It fails for none of them; verify does
client [ARGS]         build the client; it is then $CARGO_TARGET_DIR/debug/crt inside "sh". With --release: release/crt
sh SCRIPT             any other command in the checkout, for example a script that plays the client
ready [SEL [, SEL]..] the last check of a package on its clean commit: fmt, gates, clippy and all tests of both crates. Give a selection
                      only for tests outside them (--features, --ignored). A change of an existing save fixture needs --fixture-reason TEXT in front
verify                the check of a train: everything in ready for the whole workspace, clients, clippy 1.75
full                  all tests, for the checks of the main session: 1.75 without incremental data, extended tests, doc tests, features, clippy
bn [--in CHECKOUT] build [TARGET] | capture NAME CASE... | sh SCRIPT     the C++ side, in ROOT/integration or CHECKOUT
more                  go on following the command that runs
stop                  end the command that runs
log [STEP [REGEX]]    the end of a log, or its lines that match

A call lasts at most about four minutes. The work itself goes on, and "more" shows the rest. The last line of the output is
DONE code=N, RUNNING N s or WAITING position N.
"""
import collections, contextlib, ctypes, fcntl, functools, json, os, pathlib, re, shutil, signal, subprocess, sys, time

sys.dont_write_bytecode = True
import flow, jobs

HERE = pathlib.Path(__file__).resolve().parent
ROOT = pathlib.Path(flow.ROOT)
REPO = pathlib.Path(os.environ.get("CRT_FLOW_REPO", HERE.parent.parent))
RUN, SEEDS, TRUNK = ROOT / "run", ROOT / "seed", ROOT / "trunk"
VIEW, VIEW_TARGET = ROOT / "view", ROOT / "view-target"  # every lane is seen at this path while it builds
MAIN = "crt-port/trunk"
GATES, RULES = "crates/crt-core/src/world/gates.rs", "crates/crt-core/src/world/rules.rs"
CLIENT = "cataclysm-rusty-twilight"
WAIT = float(os.environ.get("CRT_LANE_WAIT", 250))
SHOW = 7600  # bytes of a log in one answer
GENERATIONS = 2
BUILDS = {"check", "test", "clippy", "clippy-old", "client", "sh", "ready", "verify", "full", "bn"}


# --- small tools ---

def git(where, *words, ok=False):
    """Output of a git command; None when it failed and ok is set."""
    p = subprocess.run(["git", "-C", str(where), *map(str, words)], text=True, capture_output=True)
    if p.returncode and not ok:
        sys.exit(f"git {' '.join(map(str, words))}: {p.stderr.strip()}")
    return None if p.returncode else p.stdout.rstrip("\n")


def write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    new = path.with_name(f".{path.name}.{os.getpid()}")
    new.write_text(json.dumps(data, indent=1) + "\n")
    new.replace(path)


def read(path):
    try:
        return json.loads(path.read_text())
    except (OSError, ValueError):
        return None


@contextlib.contextmanager
def locked(name, shared=False):
    RUN.mkdir(parents=True, exist_ok=True)
    with open(RUN / f"{name}.lock", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_SH if shared else fcntl.LOCK_EX)
        yield


def beside(lane, suffix):
    """Build output and temporary files lie beside the checkout: lanes/ID.target, lanes/ID.tmp."""
    return lane.with_name(f"{lane.name}.{suffix}")


def names(where, *words):
    """File names that a git command prints with -z."""
    return [f for f in git(where, *words).split("\0") if f]


def clean(lane):
    return not git(lane, "status", "--porcelain")


# --- lanes and seeds ---

def open_lane(lease):
    """Create the checkout, or bring it to the branch of the task. Uncommitted work and own commits always stay."""
    lane, branch, base = pathlib.Path(lease["lane"]), lease.get("branch"), lease["base"]
    with locked("git"):
        if not lane.exists():
            lane.parent.mkdir(parents=True, exist_ok=True)
            known = branch and git(REPO, "rev-parse", "--verify", "-q", f"refs/heads/{branch}", ok=True)
            git(REPO, "worktree", "add", *([str(lane), branch] if known else ["-b", branch, str(lane), base] if branch else ["--detach", str(lane), base]))
        elif clean(lane):
            if branch and git(lane, "branch", "--show-current") != branch:
                known = git(lane, "rev-parse", "--verify", "-q", f"refs/heads/{branch}", ok=True)
                git(lane, "switch", *([branch] if known else ["-c", branch, base]))
            if not branch:
                git(lane, "switch", "--detach", base)
            elif git(lane, "merge-base", "--is-ancestor", "HEAD", base, ok=True) is not None:
                git(lane, "merge", "--ff-only", "-q", base)  # nothing of its own yet: start from the newest state
    beside(lane, "tmp").mkdir(exist_ok=True)
    ahead = git(lane, "log", "--oneline", "-30", f"{base}..HEAD")
    print(f"checkout: {lane}\nbranch:   {git(lane, 'branch', '--show-current') or 'detached'}\nbase:     {base}\n"
          f"temporary files: {beside(lane, 'tmp')}\ncommits since the base:\n{ahead or '(none)'}\n"
          f"uncommitted:\n{git(lane, 'status', '--short') or '(nothing)'}")


def members(checkout):
    return {m[1] for f in checkout.glob("crates/*/Cargo.toml") if (m := re.search(r'^name = "(.+)"', f.read_text(), re.M))}


def clone(source, dest, own):
    """A target directory without a second copy of its large files.

    Hard links only for files that rustc replaces by renaming. Small files that cargo writes in place are copied. Programs
    of our own crates (own) are left out, because the linker writes into them: each lane links those that it needs."""
    def walk(src, dst, part):
        dst.mkdir()
        with os.scandir(src) as entries:
            for e in entries:
                to = dst / e.name
                if not part and e.name == "tmp":  # what tests left behind: up to 54,000 files
                    to.mkdir()
                elif e.is_symlink():
                    to.symlink_to(os.readlink(e.path))
                elif e.is_dir():
                    walk(e.path, to, part + (e.name,))
                elif part[1:2] == ("incremental",) or e.name.endswith((".rlib", ".rmeta", ".so")):
                    os.link(e.path, to)
                elif os.access(e.path, os.X_OK):
                    if part[1:2] == ("build",) and part[2:3] and part[2] not in own:
                        os.link(e.path, to)  # a build script of a dependency
                else:
                    shutil.copy2(e.path, to)
    walk(source, dest, ())


def make_seed(commit):
    """Keep the build of the verified trunk for new lanes. Takes some seconds; no train may start before it ends."""
    if git(TRUNK, "rev-parse", "HEAD") != commit or not clean(TRUNK):
        raise RuntimeError(f"{TRUNK} is not a clean checkout of {commit}")
    if not (read(RUN / "verify" / f"{commit}.json") or {}).get("passed"):
        raise RuntimeError(f"{commit} has no green verify")
    dest, new = SEEDS / commit, SEEDS / f".{commit}"
    with locked("seed"):
        SEEDS.mkdir(parents=True, exist_ok=True)
        if not dest.exists():
            shutil.rmtree(new, ignore_errors=True)
            clone(beside(TRUNK, "target"), new, members(TRUNK))
            # Part of the build output can be older than this commit (a check in the middle of a merge). Cargo compares times,
            # so a lane needs the times of the trunk: one old date for all files would make cargo take old output for new.
            write(new / "times.json", {f: (TRUNK / f).lstat().st_mtime_ns for f in names(TRUNK, "ls-files", "-z")})
            new.rename(dest)
        for old in sorted(SEEDS.glob("[0-9a-f]*"), key=lambda p: (p / "times.json").stat().st_mtime)[:-GENERATIONS]:
            shutil.rmtree(old)
    return dest


def warm(lane):
    """Give a lane without build output that of the nearest seed. Its commits and uncommitted work stay as they are."""
    target = beside(lane, "target")
    with locked("seed", shared=True):
        if target.exists():
            return
        differs = lambda seed: names(lane, "diff", "-z", "--name-only", "--no-renames", seed.name)
        seeds = [(len(files), seed, files) for seed in SEEDS.glob("[0-9a-f]*") if (files := differs(seed)) is not None]
        if not seeds:
            print("no seed yet: this build starts from nothing", flush=True)
            target.mkdir(parents=True)
            return
        _, seed, files = min(seeds, key=lambda s: s[:2])
        # The times go back, so output of other builds of this lane could look newer than changed files.
        for other in lane.parent.glob(f"{lane.name}.target-*"):
            shutil.rmtree(other)
        new = beside(lane, f"seeding-{os.getpid()}")
        clone(seed, new, set())
        times, now = json.loads((new / "times.json").read_text()), time.time_ns()
        for f in {*files, *names(lane, "ls-files", "-z", "--others", "--exclude-standard")}:
            times[f] = now  # not what the seed was built from: cargo must build it
        for f in names(lane, "ls-files", "-z", "--cached", "--others", "--exclude-standard"):
            with contextlib.suppress(FileNotFoundError):
                os.utime(lane / f, ns=(now, times.get(f, now)), follow_symlinks=False)
        (new / "times.json").unlink()
        new.rename(target)
        print(f"build output taken from the seed {seed.name[:10]}", flush=True)


def works(lane):
    """Working directories of the commands of a lane that still run."""
    return [w for w in (RUN / "work").glob(f"{lane.name}@*") if alive(w)]


def evict(lane):
    """Delete the build output of a lane; the next command takes a seed again. False when a command runs there."""
    lane = pathlib.Path(lane)
    if works(lane):
        return False
    for path in lane.parent.glob(f"{lane.name}.target*"):
        gone = path.with_name(f".gone-{path.name}")
        shutil.rmtree(gone, ignore_errors=True)
        path.rename(gone)
        shutil.rmtree(gone)
    return True


def drop(lane):
    """Remove a lane whose commits are all in the trunk, or a detached one. Returns "" or the reason why it stays."""
    lane = pathlib.Path(lane)
    if lane.exists():
        if works(lane):
            return "a command runs in it"
        if not clean(lane):
            return "it has uncommitted work"
        if git(lane, "branch", "--show-current") and git(lane, "merge-base", "--is-ancestor", "HEAD", MAIN, ok=True) is None:
            return f"it has commits that are not in {MAIN}"
        with locked("git"):
            git(REPO, "worktree", "remove", lane)
    evict(lane)
    shutil.rmtree(beside(lane, "tmp"), ignore_errors=True)
    for work in (RUN / "work").glob(f"{lane.name}@*"):
        shutil.rmtree(work)
    return ""


# --- the gates of new rules ---

GATE = re.compile(r"^(pub(?:\(\w+\))? const )([A-Z0-9_]+)(: u16 = )(OPEN|\d+);", re.M)
ROW = re.compile(r'\("([\d.]+)", (\d+)\)')
TABLE = re.compile(r"const RELEASES: &\[\(&str, u16\)\] = &\[(.*?)\];", re.S)
gates_of = lambda text: {m[2]: m[4] for m in GATE.finditer(text or "")}
releases_of = lambda text: ROW.findall(m[1]) if (m := TABLE.search(text or "")) else []

# Where code names a wave: a number, or a constant in any path.
NUMBER = r"\d+(?:_?u16)?"
VALUE = rf"({NUMBER}|(?:\w+::)*[A-Z][A-Z0-9_]+)(?![\w:(])"
POSITIONS = (("{0}({1})", rf"\b(in_wave|reaches)\(\s*{VALUE}"),
             ("wave: {0}", rf"(?:\bwave:|\.wave\s*=(?!=))\s*{VALUE}"),
             ("fn wave {0}", rf"\bfn\s+wave\s*\([^)]*\)\s*->\s*u16\s*\{{\s*{VALUE}\s*\}}"),
             ("{0}", r"(?<!const )\b(FIRST_DOSE)\b"))  # the wave of every imported effect
PLAYED = re.compile(r"\bconst\s+PLAYED\b[^=]*=\s*&?\[(.*?)\];", re.S)  # catalog/status.rs: rows (id, wave)
# catalog/magic/coverage.rs: the wave from which a spell effect is cast
SINCE = re.compile(r"^([ \t]*)(?:pub(?:\([^)]*\))? )?fn since\b[^{;]*Option<u16>\s*\{(.*?)^\1\}", re.M | re.S)
# A module or function for tests only, on one line or up to the brace at the indentation of its attribute.
TEST_ITEM = re.compile(r"^([ \t]*)#\[cfg\((?:test|all\(test\b[^\n]*\))\)\]\s*?(?:\n\1#\[[^\n]*\])*\s+(?:pub(?:\([^)]*\))? )?(?:mod|(?:const |async )?fn) \w+[^{;]*"
                       r"\{(?:[^\n]*\}$|\n.*?^\1\})", re.M | re.S)


def wave_uses(text, gates, number, package, asked):
    """{use: count} of the places in one file that name a wave otherwise than through gates.rs, outside its test code.

    number says whether a number is wrong here, asked whether the code asks a wave with a constant of this name."""
    text = TEST_ITEM.sub("", re.sub(r"//.*", "", text))

    def wrong(value):
        if value[0].isdigit():
            n = int(re.match(r"\d+", value)[0])
            return str(n) if number(n) else None
        *path, name = value.split("::")
        gated = "gates" in path or not path and (name in gates or re.search(rf"\bconst\s+{name}\s*:\s*u16\s*=\s*(?:\w+::)*gates::\w+\s*;", text))
        return None if gated or not package else value  # a train brings the end of wave 2 with its own constants

    found = collections.Counter()
    for form, pattern in POSITIONS:
        for m in re.finditer(pattern, text):
            *head, value = m.groups()
            value = value if form == "{0}" and package else None if form == "{0}" else wrong(value)
            if value:
                found[form.format(*head, value)] += 1
    for body in PLAYED.findall(text):
        for row, value in re.findall(rf'\(\s*("[^"]*")\s*,\s*{VALUE}', body):
            if value := wrong(value):
                found[f"PLAYED ({row}, {value})"] += 1
    for _, body in SINCE.findall(text):
        for value in re.findall(rf"\bSome\(\s*{VALUE}", body):
            if value := wrong(value):
                found[f"since Some({value})"] += 1
    for name, value in re.findall(rf"\bconst\s+(\w+)\s*:\s*u16\s*=\s*({NUMBER})\s*;", text):
        if (value := wrong(value)) and asked(name):
            found[f"const {name}: u16 = {value}"] += 1
    return found


def unread(lane, ref):
    """BN captures whose saves no scenario reads, and scenarios without a capture. native-save-smoke.py refuses to start with one of them."""
    manifest = git(lane, "show", f"{ref}:tests/data/bn/native-captures.txt", ok=True)
    if manifest is None:  # Older port branches keep the captures in their BN checkout.
        tags = git(lane, "grep", "-hE", r"\[crt_native_", ref, "--", "tests/rusty_twilight/*.cpp", ok=True)
        captures = set(re.findall(r"\[crt_native_(\w+)\]", tags or ""))
    else:
        captures = set(manifest.splitlines())
    scenarios = {pathlib.Path(f).stem for f in names(lane, "ls-tree", "-z", "--name-only", ref, "crates/scripts/native_cases/") if f.endswith(".py")}
    return captures ^ scenarios


def guard(lane, base, package=True):
    """What a change must not do to the rules of released games. Returns the errors and the changed save fixtures.

    A train (package=False) also brings the end of wave 2, which writes its wave as a number and with its own constants."""
    base = git(lane, "merge-base", base, "HEAD")
    taken = git(lane, "merge-base", MAIN, "HEAD", ok=True)
    if taken and git(lane, "merge-base", "--is-ancestor", base, taken, ok=True) is not None:
        base = taken  # the branch took over a newer trunk: the changes of other packages are not its own
    old, new = ([git(lane, "show", f"{ref}:{f}", ok=True) for f in (GATES, RULES)] for ref in (base, "HEAD"))
    was, now, errors = gates_of(old[0]), gates_of(new[0]), []
    wave = was.get("OPEN", "")
    for name, value in was.items():
        if now.get(name) != value:
            errors.append(f"{GATES}: {name} was {value} and is {now.get(name, 'gone')}. Only a release changes gates, and this run cuts none.")
    errors += [f"{GATES}: the new gate {name} must be OPEN" for name, value in now.items() if name not in was and was and value != "OPEN"]
    before, after = releases_of(old[1]), releases_of(new[1])
    if after != before:
        errors.append(f"{RULES}: RELEASES changed. Only a release changes it, and this run cuts none.")
    # Rules must not name a wave by number or by an old constant, in a call, a table row or a constant: the open wave moves on with the next release.
    number = lambda n: package or n >= int(wave or 0)

    @functools.cache
    def asked(name):
        """Whether the code asks a wave with this constant."""
        return git(lane, "grep", "-qE", rf"((in_wave|reaches)\(|\bwave:\s*)(\w+::)*{name}\b", "HEAD", "--", "crates", ok=True) is not None

    def uses_in(ref, file):
        text = git(lane, "show", f"{ref}:{file}", ok=True) or ""
        found = wave_uses(text, was, number, package, asked) if "/tests" not in file else collections.Counter()
        found["gates::OPEN"] += len(re.findall(r"\bgates::(?:\{[^}]*)?\bOPEN\b", text))
        if package:
            found.update(f"gate {n}" for n in re.findall(r"\b[A-Z][A-Z0-9_]+\b", text) if n != "OPEN" and was.get(n, "OPEN") != "OPEN")
        return found

    # Whole files are compared, so that a call over several lines counts and code that only moved does not.
    uses, where = collections.Counter(), {}
    for file in names(lane, "diff", "-z", "--name-only", "--no-renames", base, "HEAD", "--", "crates"):
        if file.endswith(".rs") and file != GATES:
            before, after = uses_in(base, file), uses_in("HEAD", file)
            uses.update(after)
            uses.subtract(before)
            where |= {use: file for use in after if after[use] > before[use]}
    for use, n in uses.items():
        if n > 0:
            errors.append(f"{where[use]}: new use of {use}. A new rule asks in_wave(gates::ITS_NAME) with a gate that is OPEN"
                          + (f"; {use[5:]} belongs to a released wave, so add a new gate" if use.startswith("gate ") else ""))
    fixtures = [f for f in names(lane, "diff", "-z", "--name-only", "--no-renames", "--diff-filter=MD", base, "HEAD", "--", "crates") if "/fixtures/" in f]
    for case in sorted(unread(lane, "HEAD") - unread(lane, base)):
        errors.append(f"BN capture [crt_native_{case}] requires matching entries in tests/data/bn/native-captures.txt "
                      f"and crates/scripts/native_cases/{case}.py (STAGES and verify). Check both against the external BN capture.")
    return errors, fixtures


# --- commands ---

def environment(lane, tools, incremental=True):
    """The settings of every build. They are fixed here, because another value would rebuild everything."""
    system = os.environ["PATH"].split(":")
    first = {"stable": ROOT / "tools/stable/bin", "old": ROOT / "tools/root/usr/bin"}[tools]
    kept = {k: v for k, v in os.environ.items() if not k.startswith(("CARGO_", "RUST")) or k in ("CARGO_HOME", "RUSTUP_HOME")}
    return kept | {"PATH": ":".join([str(first), *(p for p in system if not p.startswith(str(ROOT / "tools")))]), "TMPDIR": str(beside(lane, "tmp")),
                   "CARGO_TARGET_DIR": str(VIEW_TARGET), "CARGO_PROFILE_DEV_DEBUG": "0", "CARGO_PROFILE_DEV_OPT_LEVEL": "1", "CARGO_INCREMENTAL": str(int(incremental)),
                   "CARGO_TERM_COLOR": "never", "TERM": "dumb", "RUSTFLAGS": "-C link-arg=-fuse-ld=mold -D warnings", "PYTHONDONTWRITEBYTECODE": "1"}


def step(name, *words, target="target", tools="stable", incremental=True):
    return {"name": name, "words": list(words), "target": target, "tools": tools, "incremental": incremental}


def chains(command, args):
    """The steps of a command. Chains run at the same time, the steps of a chain one after the other."""
    tests = lambda *more: ["python3", "-B", HERE / "run-tests.py", *more]
    warnings = ["--", "-D", "warnings"]
    clippy = ["cargo", "clippy", "--workspace", "--all-targets", "--locked"]
    everything = ["--workspace", "--all-targets", "--all-features"]
    fmt = lambda tools: step(f"fmt-{tools}", "cargo", "fmt", "--all", "--", "--check", tools=tools)
    features = ["-p", CLIENT, "--features", "graphics,lua"]
    if command == "check":
        return [[step("check", "cargo", "check", "--locked", *(args or everything))]]
    if command == "test":
        return [[step("test", *tests(*args))]]
    if command == "clippy":
        return [[step("clippy", "cargo", "clippy", "--locked", *(args or everything), *([] if "--" in args else warnings))]]
    if command == "clippy-old":
        # As errors, those of crt-core would hide the ones of its tests and of the client, and each of them would cost a train one more verify.
        return [[step("clippy-old", *clippy, "--", "--cap-lints", "warn", target="target-clippy-old", tools="old")]]
    if command == "client":
        release = "--release" in args
        given = [w for w in args if w != "--release"] or ["--features", "lua,bn-sqlite" if release else "graphics,lua"]
        return [[step("client", "cargo", "build", "--locked", "-p", CLIENT, "--bin", "crt", *given, *["--release"] * release, incremental=not release)]]
    if command == "sh":
        return [[step("sh", "bash", "-c", " ".join(args))]]
    if command == "ready":
        parts, selections = [[]], []
        for word in args:
            parts.append([]) if word == "," else parts[-1].append(word)
        # Authors chose too few tests in half of the first packages, so nobody chooses. In parts, a build needs less memory at once.
        selections = [["-p", "crt-core", "--lib"], ["-p", "crt-core", "--test", "*"], ["-p", CLIENT],
                      *(p for p in parts if {"--features", "--all-features", "--ignored", "--include-ignored"} & set(p))]
        return [[fmt("stable"), step("guard"), step("clippy", *clippy, "--all-features", *warnings),
                 *(step(f"test-{i}", *tests(*s)) for i, s in enumerate(selections, 1))]]
    if command == "verify":
        # clippy with all features and check run here so that the seed holds their output for every lane.
        return [[fmt("stable"), fmt("old"), step("guard"), step("tests", *tests()), step("client-tests", *tests(*features)),
                 step("clippy", *clippy, "--all-features", *warnings), step("check", "cargo", "check", "--locked", *everything),
                 step("check-core", "cargo", "check", "--locked", "-p", "crt-core")],
                [step("clippy-old", *clippy, *warnings, target="target-clippy-old", tools="old")]]
    if command == "full":
        plain = dict(target="target-old", tools="old", incremental=False)
        return [[fmt("stable"), fmt("old"), step("tests-old", *tests(), **plain), step("doc-tests", "cargo", "test", "--workspace", "--locked", "--doc", **plain)],
                [step("extended", *tests("--release", "--", "--ignored"), target="target-extended", incremental=False)],
                [step("client-tests", *tests(*features)), step("clippy", *clippy, "--all-features", *warnings)],
                [step("clippy-old", *clippy, *warnings, target="target-clippy-old", tools="old")]]
    where, args = (ROOT / args[1], args[2:]) if args[:1] == ["--in"] else (ROOT / "integration", args)
    line = {"build": ["bash", "-c", 'JOBS=$CRT_JOBS exec "$@"', "cmake", ROOT / "build-native.sh", *args[1:]],
            "capture": ["bash", ROOT / "capture-native.sh", *args[1:]], "sh": ["bash", "-c", " ".join(args[1:])]}.get((args or [""])[0])
    if not line:
        sys.exit("bn needs build, capture or sh")
    return [[step("bn", *line) | {"bn": str(where)}]]


def run_step(spec, s):
    """One step in the view of its lane, under the pool. Returns the exit code."""
    lane, work = pathlib.Path(spec["lane"]), pathlib.Path(spec["work"])
    log = work / f"{s['name']}.log"
    if s["name"] == "guard":
        errors, fixtures = guard(lane, spec["base"], spec["command"] == "ready")
        if fixtures and spec["command"] == "ready" and not spec["reason"]:
            errors.append(f"changed save fixtures: {', '.join(fixtures)}. Released saves must stay as they are; if this change is right, use --fixture-reason TEXT")
        write(work / "fixtures.json", fixtures)
        log.write_text("".join(f"error: {e}\n" for e in errors) or "the gates are right\n")
        return int(bool(errors))
    words, env = [str(w) for w in s["words"]], environment(lane, s["tools"], s["incremental"])
    options = dict(kind=jobs.kind_of(words), prio=spec["prio"], log=str(log), status=str(work / f"{s['name']}.json"), tag=spec["token"])
    os.environ.clear()
    os.environ.update(env)
    beside(lane, "tmp").mkdir(parents=True, exist_ok=True)
    if "bn" in s:
        os.environ.update(INTEGRATION=pathlib.Path(s["bn"]).name)
        return jobs.run(words, cwd=s["bn"], jobs=8 if options["kind"] == "cmake" else None, **options)
    if s["name"].startswith("fmt-"):  # a second of work: it need not wait for a share
        with open(log, "w") as out:
            return subprocess.run(words, cwd=lane, stdout=out, stderr=subprocess.STDOUT).returncode
    target = beside(lane, s["target"])
    for path in (target, VIEW, VIEW_TARGET):
        path.mkdir(parents=True, exist_ok=True)
    # git writes the path of a checkout anew when this file is a day old, and it would write the path of the view
    os.utime(git(lane, "rev-parse", "--path-format=absolute", "--git-path", "gitdir"))
    box = ["bwrap", "--unshare-pid", "--die-with-parent", "--dev-bind", "/", "/", "--proc", "/proc",
           "--bind", lane, VIEW, "--bind", target, VIEW_TARGET, "--chdir", VIEW, "--"]
    return jobs.run([str(w) for w in box] + words, cwd=str(lane), **options)


def run_chain(spec, chain):
    for s in chain:
        start = time.time()
        try:
            code = run_step(spec, s)
        except (Exception, SystemExit) as e:
            with open(pathlib.Path(spec["work"]) / f"{s['name']}.log", "a") as log:
                log.write(f"error: lane.py: {e}\n")
            code = 1
        write(pathlib.Path(spec["work"]) / f"{s['name']}.done", {"step": s["name"], "code": code, "seconds": round(time.time() - start)})


def worker(work):
    """Runs detached from the call that started it. The pool wants one process for each command that runs at the same time."""
    spec, children = read(work / "spec.json"), []
    lane = pathlib.Path(spec["lane"])
    if spec["command"] != "bn":
        warm(lane)  # before the chains, because it deletes the other build output of the lane
    for chain in spec["chains"][1:]:
        pid = os.fork()
        if not pid:
            ctypes.CDLL(None).prctl(1, signal.SIGTERM)  # end with the worker
            run_chain(spec, chain)
            os._exit(0)
        children.append(pid)
    run_chain(spec, spec["chains"][0])
    for pid in children:
        os.waitpid(pid, 0)
    steps = [read(work / f"{s['name']}.done") or {"step": s["name"], "code": 1, "seconds": 0} for c in spec["chains"] for s in c]
    code, note = next((s["code"] for s in steps if s["code"]), 0), ""
    if spec["command"] in ("ready", "verify", "full"):
        if git(lane, "rev-parse", "HEAD") != spec["commit"] or not clean(lane):
            code, note = 1, "the checkout changed while the command ran: commit and repeat it"
        name = spec["id"] if spec["command"] == "ready" else spec["commit"]
        write(RUN / spec["command"] / f"{name}.json", {"commit": spec["commit"], "passed": not code, "steps": steps, "selection": spec["args"],
                                                       "fixtures": read(work / "fixtures.json") or [], "fixture_reason": spec["reason"], "note": note})
    write(work / "done.json", {"code": code, "note": note})


def born(pid):
    """The start time of a process, or "" when it has ended. The command line would be empty for a moment after the start."""
    try:
        state, *rest = pathlib.Path("/proc", str(pid), "stat").read_text().rpartition(")")[2].split()
    except OSError:
        return ""
    return "" if state in "ZX" else rest[18]


def alive(work):
    """Whether the worker of this directory still runs. Its number may belong to another process after some time."""
    spec = read(work / "pid.json")
    return bool(spec and not (work / "done.json").exists() and spec["born"] and born(spec["pid"]) == spec["born"])


def begin(lease, command, args):
    """Start the command detached, unless the same one runs already."""
    work = work_dir(lease)
    lane = pathlib.Path(lease["lane"]) if lease.get("lane") else None
    with locked("begin"):
        if alive(work):
            running = read(work / "spec.json")
            if (running["command"], running["args"]) != (command, args):
                print(f"NOT STARTED: \"{running['command']} {' '.join(running['args'])}\" still runs here. It is shown below; wait for it with more, or end it with stop.")
            return work
        if command != "bn" and (not lane or not lane.exists()):
            sys.exit("no checkout yet: run the command open first" if lane else "this task has no checkout")
        free = shutil.disk_usage(ROOT).free / 2**30
        least = json.loads((HERE / "packages.json").read_text())["policy"].get("flow", {}).get("disk_stop", 40)
        if free < least:
            sys.exit(f"only {free:.0f} GiB are free on the disk, and no build starts below {least}. Do work without a build and try again later.")
        reason = ""
        if args[:1] == ["--fixture-reason"]:
            reason, args = args[1], args[2:]
        plan = chains(command, args)
        commit = git(lane, "rev-parse", "HEAD") if lane and command != "bn" else ""
        if command in ("ready", "verify", "full"):
            if not clean(lane):
                sys.exit(f"{command} checks a commit, but the checkout has uncommitted changes:\n{git(lane, 'status', '--short')}")
            if command != "ready" and (read(RUN / command / f"{commit}.json") or {}).get("passed"):
                print(f"{command} is green already for {commit}\nDONE code=0")
                sys.exit(0)
        shutil.rmtree(work, ignore_errors=True)
        work.mkdir(parents=True)
        write(work / "spec.json", {"token": lease["token"], "id": (lease.get("ids") or [lease["role"]])[0], "lane": str(lane or RUN / "none"), "base": lease.get("base"), "work": str(work),
                                   "command": command, "args": args, "reason": reason, "commit": commit, "prio": 0 if lease["role"] in ("train", "play", "main") else 1,
                                   "chains": [[s | {"words": [str(w) for w in s["words"]]} for s in c] for c in plan]})
        with open(work / "worker.log", "w") as log:
            p = subprocess.Popen([sys.executable, "-B", __file__, "_work", str(work)], stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True, cwd=ROOT)
        write(work / "pid.json", {"pid": p.pid, "born": born(p.pid)})
    return work


def work_dir(lease):
    """Each task has one command at a time. The next agent of the same task finds it here."""
    lane = pathlib.Path(lease["lane"]).name if lease.get("lane") else "none"
    return RUN / "work" / f"{lane}@{lease['role']}-{'-'.join(lease.get('ids') or [])}"[:200]


ERROR = re.compile(r"^(error|FAILED |fatal|Traceback|Diff in |ninja: error|CMake Error)|panicked at|^test .* FAILED|: error:|^\w*Error:")


def digest(log, room):
    """The first errors of a log, then its end."""
    lines = [l[:400] for l in log.read_text(errors="replace").splitlines()] if log.exists() else []
    lines = [l for l in lines if not re.match(r"error: (could not compile|aborting due)", l)]
    shown, i = [], 0
    while i < len(lines) and len(shown) < 200:
        length = 14 if ERROR.search(lines[i]) else 0  # an error with its place and its hint
        shown += lines[i:i + length]
        i += length or 1
    cut = lambda text, size: text.encode()[:size].decode(errors="ignore")
    head = cut("\n".join(["--- errors", *shown]), room * 2 // 3) + "\n--- end of the log\n" if shown else ""
    tail, left = [], room - len(head.encode())
    for line in reversed(lines):
        left -= len(line.encode()) + 1
        if left < 0:
            break
        tail.append(line)
    return head + "\n".join(tail[::-1])


def report(work, code=None, note=""):
    spec = read(work / "spec.json")
    steps = [s["name"] for c in spec["chains"] for s in c]
    ended = {n: read(work / f"{n}.done") for n in steps}
    states = {n: read(work / f"{n}.json") or {} for n in steps}
    failed = [n for n in steps if ended[n] and ended[n]["code"]]
    active = [n for n in steps if not ended[n] and (states[n] or (work / f"{n}.log").exists())]
    show = failed or active or steps[-1:]
    for n in show:
        print(f"== {n}\n{digest(work / f'{n}.log', SHOW // len(show))}")
    if code is not None and (work / "worker.log").stat().st_size:
        print((work / "worker.log").read_text()[-1000:])
    print("steps: " + ", ".join(f"{n} {('ok' if not ended[n]['code'] else 'FAILED') + ' %d s' % ended[n]['seconds'] if ended[n] else states[n].get('state', 'not started')}" for n in steps))
    print(f"full logs: {work}/STEP.log")
    if code is not None:
        print(f"{note + chr(10) if note else ''}DONE code={code}")
    elif active and all(states[n].get("state") == "waiting" for n in active):
        print(f"WAITING position {min(states[n]['position'] for n in active)} (call more)")
    else:
        print(f"RUNNING {time.time() - (work / 'spec.json').stat().st_mtime:.0f} s (call more)")


def follow(work):
    end = time.monotonic() + WAIT
    while alive(work) and time.monotonic() < end:
        time.sleep(.3)
    done = read(work / "done.json")
    if done:
        report(work, done["code"], done["note"])
        return done["code"]
    if alive(work):
        report(work)
        return 0
    report(work, 137, "the command was ended from outside")
    return 137


def stop(work):
    if alive(work):
        pid = read(work / "pid.json")["pid"]
        for sig in (signal.SIGTERM, signal.SIGKILL):
            with contextlib.suppress(ProcessLookupError):
                os.killpg(pid, sig)
            end = time.monotonic() + 5
            while alive(work) and time.monotonic() < end:
                time.sleep(.1)
    print("nothing runs any more")


def remind(lease):
    """The check of the other model can come after the review. The author learns it here, and not from the next review."""
    if lease["role"] == "fix":
        k = lease["ids"][0]
        path = ROOT / "gpt/out" / f"diff-{k}.md"
        if path.exists() and not flow.load()["packages"][k].get("gpt"):
            print(f"NOTE: the last reviewer did not know the GPT check {path}. Check its findings too, and repair those that are right before \"ready\".")


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "_work":
        return worker(pathlib.Path(sys.argv[2]))
    if len(sys.argv) < 3 or {"-h", "--help"} & set(sys.argv[1:3]):
        sys.exit(__doc__)
    token, command, *args = sys.argv[1:]
    if token.startswith("main:"):  # the main session works in the trunk or looks after a lane without a task
        name = token[5:]
        lane = TRUNK if name == "trunk" else ROOT / "lanes" / name
        lease = {"token": token, "role": "main", "ids": [name], "lane": str(lane), "branch": f"{MAIN}-next" if lane == TRUNK else f"crt-port/p/{name}", "base": git(REPO, "rev-parse", MAIN)}
        if command in ("seed", "evict", "drop"):
            print({"seed": lambda: make_seed(git(lane, "rev-parse", "HEAD")), "evict": lambda: evict(lane), "drop": lambda: drop(lane) or "removed"}[command]())
            return 0
    else:
        lease = flow.lease(token)
        remind(lease)
    if command in BUILDS:
        return follow(begin(lease, command, args))
    if command == "open" and lease.get("lane"):
        return open_lane(lease)
    work = work_dir(lease)
    if command not in ("more", "stop", "log"):
        sys.exit(f"unknown command {command}\n{__doc__}")
    if not (work / "spec.json").exists():
        sys.exit("no command was started for this task")
    if command == "more":
        return follow(work)
    if command == "stop":
        return stop(work)
    logs = sorted(work.glob("*.log"), key=lambda p: p.stat().st_mtime)
    log = work / f"{args[0]}.log" if args else logs[-1]
    if len(args) > 1:
        print("\n".join(f"{i}: {l[:300]}" for i, l in enumerate(log.read_text(errors="replace").splitlines(), 1) if re.search(args[1], l))[:SHOW])
    else:
        print(" ".join(p.stem for p in logs), digest(log, SHOW), sep="\n")


if __name__ == "__main__":
    sys.exit(main())
