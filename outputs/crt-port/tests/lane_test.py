#!/usr/bin/env python3
"""Lanes, seeds and gates with real git, cargo and bwrap, but a tiny workspace, a private pool and a false memory file.

Run: python3 -B outputs/crt-port/tests/lane_test.py   (about a minute)
"""
import hashlib, json, os, pathlib, re, shutil, signal, string, subprocess, sys, tempfile, time, unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
TOOLS = pathlib.Path("/home/deepsky/workspace/crt-port/tools")
REAL = "crt-port/wave-02"  # the newest state of the game with rule waves
LANE = str(HERE.parent / "lane.py")
SLEEP = f"7{os.getpid()}"  # finds the processes of this run
HOME = pathlib.Path(tempfile.mkdtemp(prefix="lane-test-"))
unittest.addModuleCleanup(shutil.rmtree, HOME, ignore_errors=True)
ROOT, REPO = HOME / "root", HOME / "repo"
MEMORY = HOME / "meminfo"
os.environ.update(CRT_FLOW_ROOT=str(ROOT), CRT_FLOW_REPO=str(REPO), CRT_LANE_WAIT="60",
                  CRT_POOL=json.dumps({"room": str(HOME / "jobs"), "meminfo": str(MEMORY)}),
                  GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t")
os.environ.pop("CRT_JOBS", None)
import lane

FILES = {
    "Cargo.toml": '[workspace]\nmembers = ["crates/crt-core", "crates/crt"]\nresolver = "2"\n\n[workspace.package]\nversion = "0.210.0"\nedition = "2021"\n',
    ".gitignore": "/target\n",
    "crates/crt-core/Cargo.toml": '[package]\nname = "crt-core"\nversion.workspace = true\nedition.workspace = true\n\n[features]\nlua = []\nbn-sqlite = []\n',
    "crates/crt-core/src/lib.rs": "pub mod number;\npub mod world;\n\n#[test]\nfn library() {}\n",
    "crates/crt-core/src/number.rs": "pub fn number() -> u32 {\n    1\n}\n",
    "crates/crt-core/src/world.rs": "pub mod gates;\npub mod rules;\npub fn in_wave(_: u16) -> bool {\n    true\n}\npub fn diet() -> bool {\n    in_wave(gates::SM_DIET)\n}\n",
    "crates/crt-core/src/world/gates.rs": "pub const OPEN: u16 = 3;\n/// Diet\npub const SM_DIET: u16 = OPEN;\n/// Dreams\npub const SM_DREAMS: u16 = OPEN;\n/// Released\npub const SM_OLD: u16 = 2;\n",
    "crates/crt-core/src/world/rules.rs": 'pub const RELEASES: &[(&str, u16)] = &[("0.207.0", 0), ("0.208.0", 1), ("0.209.0", 2), ("0.210.0", 3)];\n',
    "crates/crt-core/tests/death.rs": "#[test]\nfn the_number() {\n    println!(\"it is {}\", crt_core::number::number());\n    assert!(crt_core::number::number() < 9);\n}\n",
    "crates/crt-core/tests/fixtures/old.json": "{}\n",
    "crates/crt/Cargo.toml": '[package]\nname = "cataclysm-rusty-twilight"\nversion.workspace = true\nedition.workspace = true\n\n[[bin]]\nname = "crt"\npath = "src/main.rs"\n\n[features]\ngraphics = []\nlua = ["crt-core/lua"]\nbn-sqlite = ["crt-core/bn-sqlite"]\n\n[dependencies]\ncrt-core = { path = "../crt-core" }\n',
    "crates/crt/src/main.rs": 'fn main() {\n    println!("number {}", crt_core::number::number());\n}\n\n#[test]\nfn client() {}\n',
}
NUMBER = "crates/crt-core/src/number.rs"


def sh(*words, cwd=REPO):
    return subprocess.run(list(map(str, words)), cwd=cwd, check=True, text=True, capture_output=True).stdout.strip()


def call(token, *words, **env):
    p = subprocess.run([sys.executable, "-B", LANE, token, *map(str, words)], text=True, capture_output=True, env=os.environ | env)
    return p.stdout + p.stderr


def start(token, *words):
    return subprocess.Popen([sys.executable, "-B", LANE, token, *words], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)


def edit(checkout, number, commit=True):
    (checkout / NUMBER).write_text(f"pub fn number() -> u32 {{\n    {number}\n}}\n")
    if commit:
        sh("git", "commit", "-qam", f"number {number}", cwd=checkout)


def show(gib):
    new = MEMORY.with_suffix(".new")
    new.write_text(f"MemAvailable: {gib * 2**20} kB\n")
    new.replace(MEMORY)


def digest(folder):
    return {str(p.relative_to(folder)): hashlib.md5(p.read_bytes()).hexdigest() for p in folder.rglob("*") if p.is_file()}


def survivors(word):
    return subprocess.run(["pgrep", "-f", word], text=True, capture_output=True).stdout.split()


class Lanes(unittest.TestCase):
    maxDiff = 2000

    @classmethod
    def setUpClass(cls):
        """A repository, a green trunk and its seed, as before the first package."""
        show(100)
        for name, text in FILES.items():
            (REPO / name).parent.mkdir(parents=True, exist_ok=True)
            (REPO / name).write_text(text)
        ROOT.mkdir()
        (ROOT / "tools").symlink_to(TOOLS)
        cargo = os.environ | {"PATH": f"{TOOLS}/stable/bin:{os.environ['PATH']}"}
        subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=REPO, check=True, env=cargo, capture_output=True)
        lock = REPO / "Cargo.lock"
        lock.write_text(re.sub(r"^version = \d$", "version = 3", lock.read_text(), flags=re.M))  # 1.75 reads this one
        subprocess.run(["cargo", "fmt", "--all"], cwd=REPO, check=True, env=cargo)
        sh("git", "init", "-q", "-b", "main")
        sh("git", "add", ".")
        sh("git", "commit", "-qm", "start")
        sh("git", "branch", lane.MAIN)
        call("main:trunk", "open")
        out = call("main:trunk", "verify")
        assert "DONE code=0" in out, out
        assert "seed/" in call("main:trunk", "seed")
        cls.seed = next(lane.SEEDS.glob("[0-9a-f]*"))

    def lane(self, name):
        self.assertIn("(none)", call(f"main:{name}", "open"))
        return ROOT / "lanes" / name

    def test_two_lanes_from_one_seed(self):
        """Lanes share the files of the seed as hard links. Two builds at the same time must see their own code and leave the seed as it is."""
        before = digest(self.seed)
        for name, number in (("a", 5), ("b", 6)):
            edit(self.lane(name), number)
        running = [start(f"main:{n}", "test", "-p", "crt-core", "--test", "death", "--", "--include-ignored") for n in "ab"]
        for p in running:
            self.assertIn("DONE code=0", p.communicate()[0])
        for name, number in (("a", 5), ("b", 6)):
            self.assertIn("build output taken from the seed", (lane.RUN / "work" / f"{name}@main-{name}" / "worker.log").read_text())
            self.assertIn("DONE code=0", call(f"main:{name}", "client"))
            self.assertIn(f"number {number}\n", call(f"main:{name}", "sh", "$CARGO_TARGET_DIR/debug/crt"))
        self.assertEqual(digest(self.seed), before)

    def test_two_lanes_test_at_the_same_time(self):
        """Lanes write the times of their tests into one file, and each lane counts its processes from 1. Two lanes that test again and again must not take the file from each other."""
        for name in ("pace-a", "pace-b"):
            self.lane(name)
        fresh = "bwrap --unshare-pid --dev-bind / / --proc /proc --"  # like a new command of the lane, so the numbers are the same each time
        script = f"set -e; for i in $(seq 25); do {fresh} python3 -B {HERE.parent / 'run-tests.py'} -p crt-core --test death; done"
        lane.write(HOME / "jobs/pace.json", {f"other-{n}": 1 for n in range(200000)})  # a long file, so that two writers meet
        running = [start(f"main:{name}", "sh", script) for name in ("pace-a", "pace-b")]
        for p in running:
            out = p.communicate()[0]
            self.assertIn("DONE code=0", out)
            self.assertNotIn("Traceback", out)
        self.assertEqual([p.name for p in (HOME / "jobs").glob("pace.*")], ["pace.json"])
        self.assertIn("death", json.loads((HOME / "jobs/pace.json").read_text()))
        (HOME / "jobs/pace.json").unlink()

    def test_a_lane_without_changes_builds_nothing(self):
        """The use of a seed is that only changed crates are built. An untouched lane must find everything fresh."""
        self.lane("fresh")
        out = call("main:fresh", "check")
        self.assertIn("Finished", out)
        self.assertNotIn("Checking", out)

    def test_old_output_in_the_seed_is_not_taken_for_new(self):
        """A train may check in the middle of its merges. That output is older than the commit of the seed: a lane must build it again."""
        trunk = ROOT / "trunk"
        self.assertIn("DONE code=0", call("main:trunk", "check", "-p", "cataclysm-rusty-twilight", "--features", "lua"))
        time.sleep(1)
        edit(trunk, '"wrong"')
        self.assertNotIn("DONE code=0", call("main:trunk", "check", "-p", "crt-core"))
        edit(trunk, 3)
        head = sh("git", "rev-parse", "HEAD", cwd=trunk)
        lane.write(lane.RUN / "verify" / f"{head}.json", {"passed": True})  # a verify that did not repeat this kind of check
        call("main:trunk", "seed")
        try:
            sh("git", "branch", "-f", lane.MAIN, head)
            self.lane("stale")
            out = call("main:stale", "check", "-p", "cataclysm-rusty-twilight", "--features", "lua")
            self.assertIn(head[:10], (lane.RUN / "work/stale@main-stale/worker.log").read_text())
            self.assertIn("Checking crt-core", out)
        finally:
            shutil.rmtree(lane.SEEDS / head)
            start_commit = sh("git", "rev-parse", "main")
            sh("git", "branch", "-f", lane.MAIN, start_commit)
            sh("git", "reset", "-q", "--hard", start_commit, cwd=trunk)

    def test_eviction_and_a_new_seed_keep_the_work(self):
        """Build output goes when the disk is full. Uncommitted code must stay and must be built, although it is older than the seed."""
        checkout = self.lane("evicted")
        edit(checkout, 7, commit=False)
        (checkout / "note.txt").write_text("mine")
        os.utime(checkout / NUMBER, (1, 1))
        self.assertIn("DONE code=0", call("main:evicted", "check"))
        self.assertTrue(lane.evict(checkout))
        self.assertFalse(lane.beside(checkout, "target").exists())
        self.assertIn("DONE code=0", call("main:evicted", "client"))
        self.assertIn("number 7\n", call("main:evicted", "sh", "$CARGO_TARGET_DIR/debug/crt"))
        self.assertEqual((checkout / "note.txt").read_text(), "mine")
        self.assertEqual(lane.drop(checkout), "it has uncommitted work")

    def test_drop_keeps_commits_that_the_trunk_lacks(self):
        """After a train its lanes go. A lane whose commits are not merged must stay, whatever the caller believes."""
        checkout = self.lane("dropped")
        self.assertEqual(lane.drop(checkout), "")
        self.assertFalse(checkout.exists())
        checkout = self.lane("kept")
        edit(checkout, 8)
        self.assertIn("not in crt-port/trunk", lane.drop(checkout))
        self.assertTrue(checkout.exists())

    def test_open_continues_the_work_of_an_agent_that_was_cut_off(self):
        """The next agent of a task calls open again: commits and uncommitted files of the first one must be there and be shown."""
        checkout = self.lane("resumed")
        edit(checkout, 4)
        (checkout / "draft.rs").write_text("")
        out = call("main:resumed", "open")
        self.assertRegex(out, r"commits since the base:\n\w+ number 4\nuncommitted:\n\?\? draft.rs")

    def test_a_long_command_goes_on_after_the_call(self):
        """No call may last long, so the work runs detached: more follows it, another command is refused meanwhile, stop leaves no process."""
        self.lane("long")
        out = call("main:long", "sh", f"echo begun; setsid sleep {SLEEP} & sleep {SLEEP}", CRT_LANE_WAIT="2")
        self.assertRegex(out.strip().splitlines()[-1], r"^RUNNING \d+ s")
        self.assertIn("begun", out)
        self.assertEqual(len(survivors(f"^sleep {SLEEP}")), 2)
        self.assertIn("NOT STARTED", call("main:long", "sh", "echo other", CRT_LANE_WAIT="1"))
        self.assertFalse(lane.evict(ROOT / "lanes/long"))
        self.assertIn("nothing runs", call("main:long", "stop"))
        time.sleep(.5)
        self.assertEqual(survivors(f"^sleep {SLEEP}"), [])
        self.assertIn("DONE code=137", call("main:long", "more"))

    def test_nothing_survives_its_supervisor(self):
        """A killed worker must take its build with it, or forgotten builds would fill the memory that the owner needs."""
        self.lane("killed")
        call("main:killed", "sh", f"setsid sleep {SLEEP} & sleep {SLEEP}", CRT_LANE_WAIT="2")
        os.kill(lane.read(lane.RUN / "work/killed@main-killed/pid.json")["pid"], signal.SIGKILL)
        time.sleep(1)
        self.assertEqual(survivors(f"^sleep {SLEEP}"), [])

    def test_waiting_for_memory_is_shown(self):
        """Without memory nothing starts, and the agent must see that it waits and does not hang."""
        self.lane("poor")
        show(20)
        try:
            self.assertRegex(call("main:poor", "check", CRT_LANE_WAIT="2").strip().splitlines()[-1], r"^WAITING position \d+")
        finally:
            show(100)
        self.assertIn("DONE code=0", call("main:poor", "more"))

    def test_ready_needs_a_clean_green_commit(self):
        """flow.py believes only the record of ready. It must exist for exactly the commit that passed, and say so when a test fails."""
        checkout = self.lane("done")
        edit(checkout, 2, commit=False)
        self.assertIn("uncommitted changes", call("main:done", "ready"))
        sh("git", "commit", "-qam", "two", cwd=checkout)
        out = call("main:done", "ready")
        self.assertIn("DONE code=0", out)
        record = lane.read(lane.RUN / "ready/done.json")
        self.assertEqual((record["commit"], record["passed"]), (sh("git", "rev-parse", "HEAD", cwd=checkout), True))
        self.assertEqual([s["step"] for s in record["steps"]], ["fmt-stable", "guard", "clippy", "test-1", "test-2", "test-3"])
        edit(checkout, 10)
        out = call("main:done", "ready", "-p", "crt-core", "--lib")  # a narrow selection changes nothing
        self.assertIn("panicked at", out)
        self.assertLess(len(out.encode()), 8500)
        self.assertTrue(out.strip().endswith("DONE code=1"))
        self.assertFalse(lane.read(lane.RUN / "ready/done.json")["passed"])

    def test_the_guard_protects_released_rules(self):
        """Released saves replay only while old gates, old rows and old fixtures stay. Each forbidden change must be named, moved lines must not."""
        checkout = self.lane("guard")
        base = sh("git", "rev-parse", "HEAD", cwd=checkout)
        world, gates, rules = (checkout / f"crates/crt-core/src/world{f}" for f in (".rs", "/gates.rs", "/rules.rs"))

        def after(path, old, new, package=True):
            path.write_text(path.read_text().replace(old, new))
            sh("git", "commit", "-qam", "try", cwd=checkout)
            found = lane.guard(checkout, base, package)
            sh("git", "reset", "-q", "--hard", base, cwd=checkout)
            return " ".join(found[0]) + "".join(found[1])
        ask = "pub fn diet() -> bool {\n    in_wave(gates::SM_DIET)\n}\n"
        self.assertEqual(after(world, ask, ask + ask.replace("diet", "more")), "")
        self.assertEqual(after(world, ask, ""), "")
        self.assertIn("in_wave(3)", after(world, "gates::SM_DIET", "3"))
        self.assertIn("in_wave(3)", after(world, "gates::SM_DIET", "3", package=False))
        self.assertEqual(after(world, "gates::SM_DIET", "2", package=False), "")
        # A number can also come in a constant or a table row, and the open wave is as wrong there.
        row = "pub struct Row {\n    pub wave: u16,\n}\npub const ROW: Row = Row { wave: 3 };\n"
        named = "const WAVE: u16 = 3;\npub fn named() -> bool {\n    in_wave(WAVE)\n}\n"
        for package in (True, False):
            self.assertIn("wave: 3", after(world, ask, ask + row, package))
            self.assertIn("const WAVE: u16 = 3", after(world, ask, ask + named, package))
            self.assertIn("reaches(3)", after(world, ask, ask + "pub fn r(w: W) -> bool {\n    w.reaches(3)\n}\n", package))
        self.assertEqual(after(world, ask, ask + row.replace("3", "2"), package=False), "", "the end of wave 2 writes 2")
        self.assertEqual(after(world, ask, ask + "const SIZE: u16 = 3;\n"), "", "no wave is asked with it")
        self.assertIn("gates::OPEN", after(world, "SM_DIET", "OPEN"))
        self.assertIn("add a new gate", after(world, "SM_DIET", "SM_OLD"))
        self.assertEqual(after(world, "SM_DIET", "SM_OLD", package=False), "")
        self.assertIn("SM_OLD was 2 and is OPEN", after(gates, "SM_OLD: u16 = 2", "SM_OLD: u16 = OPEN"))
        self.assertIn("must be OPEN", after(gates, "/// Dreams", "pub const NEW: u16 = 3;\n/// Dreams"))
        self.assertEqual(after(gates, "/// Dreams", "pub const NEW: u16 = OPEN;\n/// Dreams"), "")
        self.assertIn("RELEASES", after(rules, '"0.209.0", 2', '"0.209.0", 1'))
        for package in (True, False):  # nothing of a release cut: no new open wave, no number in a gate, no new row
            self.assertIn("OPEN was 3 and is 4", after(gates, "OPEN: u16 = 3", "OPEN: u16 = 4", package))
            self.assertIn("SM_DIET was OPEN and is 3", after(gates, "SM_DIET: u16 = OPEN", "SM_DIET: u16 = 3", package))
            self.assertIn("RELEASES", after(rules, '("0.210.0", 3)', '("0.210.0", 3), ("0.211.0", 4)', package))
        self.assertIn("old.json", after(checkout / "crates/crt-core/tests/fixtures/old.json", "{}", "[]"))

        def added(**files):
            for name, text in files.items():
                if name == "manifest":
                    path = checkout / "tests/data/bn/native-captures.txt"
                else:
                    path = checkout / (f"tests/rusty_twilight/{name}.cpp" if text else f"crates/scripts/native_cases/{name}.py")
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text)
            sh("git", "add", "-A", cwd=checkout)
            sh("git", "commit", "-qm", "try", cwd=checkout)
            found = lane.guard(checkout, base)[0]
            sh("git", "reset", "-q", "--hard", base, cwd=checkout)
            return " ".join(found)
        capture = 'TEST_CASE( "x", "[.][crt_native_eggs]" ) {}'
        self.assertIn("native_cases/eggs.py", added(egg_test=capture))
        self.assertIn("crt_native_eggs", added(eggs=""))
        self.assertEqual(added(egg_test=capture, eggs=""), "")
        self.assertEqual(added(egg_test=capture.replace("crt_native_", "")), "")
        self.assertIn("native_cases/eggs.py", added(manifest="eggs\n"))
        self.assertIn("crt_native_eggs", added(manifest="", eggs=""))
        self.assertEqual(added(manifest="eggs\n", eggs=""), "")

    def test_the_guard_on_the_real_trunk(self):
        """The guard must know the forms that the real code uses, and stay quiet about what is there. Take the sources of crt-port/trunk, change them as a package would and ask the guard."""
        archive = subprocess.run(["git", "-C", str(HERE.parents[2]), "archive", "crt-port/trunk", "crates"], capture_output=True)
        if archive.returncode:
            self.skipTest("no branch crt-port/trunk here")
        copy = HOME / "trunk-sources"
        copy.mkdir()
        subprocess.run(["tar", "-x", "-C", str(copy)], input=archive.stdout, check=True)
        sh("git", "init", "-q", cwd=copy)
        sh("git", "add", "-f", ".", cwd=copy)
        sh("git", "commit", "-qm", "trunk", cwd=copy)
        base = sh("git", "rev-parse", "HEAD", cwd=copy)

        def found(package=True):
            sh("git", "add", "-A", cwd=copy)
            sh("git", "commit", "-qm", "try", cwd=copy)
            errors = lane.guard(copy, base, package)[0]
            sh("git", "reset", "-q", "--hard", base, cwd=copy)
            return [re.search(r"new use of (.*?)\. A new", e)[1] for e in errors]

        for path in (copy / "crates").rglob("*.rs"):
            if path != copy / lane.GATES:
                path.write_text(path.read_text() + "// touched\n")
        self.assertEqual(found(), [], "what is there")
        gate = re.findall(r"const (\w+): u16 = OPEN;", (copy / lane.GATES).read_text())[0]
        core = copy / "crates/crt-core/src"

        def added(file, old, new, package=True):
            text = (core / file).read_text()
            self.assertTrue(old in text, f"{file} has no {old!r}")
            (core / file).write_text(text.replace(old, new, 1))
            return found(package)

        rows = 'const PLAYED: &[(&str, u16)] = &['
        slot = "slots! {\n"
        impl = "struct New;\nimpl Slot for New {\n    fn wave(&self) -> u16 {\n        VALUE\n    }\n}\n" + slot
        rule = "struct R {\n    wave: u16,\n}\nfn new_rule(w: &World<'_>) -> bool {\n    ASK\n}\n"
        for value, shown in (("3", "3"), ("super::community::talk::WAVE", "super::community::talk::WAVE")):
            self.assertEqual(added("world/actor_state.rs", slot, impl.replace("VALUE", value)), [f"fn wave {shown}"])
        self.assertEqual(added("world/actor_state.rs", slot, impl.replace("VALUE", f"super::gates::{gate}")), [])
        self.assertEqual(added("catalog/status.rs", rows, rows + '("weed_high", 3), '), ['PLAYED ("weed_high", 3)'])
        self.assertEqual(added("catalog/status.rs", rows, rows + '("weed_high", FIRST_DOSE), '), ["FIRST_DOSE", 'PLAYED ("weed_high", FIRST_DOSE)'])
        self.assertEqual(added("catalog/status.rs", rows, rows + f'("weed_high", gates::{gate}), '), [])
        for file, ask, shown in (("world/community/talk.rs", "w.in_wave(WAVE)", "in_wave(WAVE)"), ("world/ailments.rs", "w.in_wave(WAVE)", "in_wave(WAVE)"),
                                 ("world/community/talk.rs", "R { wave: WAVE }.wave > 0", "wave: WAVE"),
                                 ("world/settlement.rs", "w.in_wave(smash::WAVE)", "in_wave(smash::WAVE)"), ("world/ailments.rs", "w.in_wave(3u16)", "in_wave(3)"),
                                 ("world/ailments.rs", "R { wave: 3u16 }.wave > 0", "wave: 3"), ("world/ailments.rs", "w.in_wave(\n        3,\n    )", "in_wave(3)")):
            with self.subTest(ask, file=file):
                text = (core / file).read_text()
                (core / file).write_text(text + rule.replace("ASK", ask))
                self.assertEqual(found(), [shown])
        for ask in (f"w.in_wave(crate::world::gates::{gate})", "R { wave: gates::OPEN }.wave > 0"):
            (core / "world/ailments.rs").write_text((core / "world/ailments.rs").read_text() + rule.replace("ASK", ask))
            self.assertEqual(found(), [] if "OPEN" not in ask else ["gates::OPEN"])
        own = f"const WAVE: u16 = crate::world::gates::{gate};\n" + rule.replace("ASK", "w.in_wave(WAVE)")
        (core / "world/new_rule.rs").write_text(own)
        self.assertEqual(found(), [], "a constant that takes its number from the gates")
        tests = "#[cfg(test)]\nmod more_tests {\n    fn t(w: &World<'_>) -> bool {\n        w.in_wave(1)\n    }\n}\n"
        (core / "world/new_rule.rs").write_text(tests)
        self.assertEqual(found(), [], "test code")
        for form in ("#[cfg(test)]\nfn t(w: &World<'_>) -> bool {\n    w.in_wave(1)\n}\n",
                     "#[cfg(test)]\n#[allow(dead_code)]\nmod more {\n    fn t(w: &World<'_>) {\n        w.in_wave(1);\n    }\n}\n",
                     "#[cfg(all(test, feature = \"lua\"))]\nmod more {\n    fn t(w: &World<'_>) {\n        w.in_wave(1);\n    }\n}\n",
                     "#[cfg(test)] mod more { fn t(w: &World<'_>) -> bool { w.in_wave(1) } }\n"):
            with self.subTest(form):
                (core / "world/new_rule.rs").write_text(form + "fn kept() {}\n")
                self.assertEqual(found(), [], "test code")
                (core / "world/new_rule.rs").write_text(form + rule.replace("ASK", "w.in_wave(1)"))
                self.assertEqual(found(), ["in_wave(1)"], "code after it")
        for value, shown in (("3", "3"), ("RULES", "RULES")):  # the wave from which a spell effect is cast
            self.assertEqual(added("catalog/magic/coverage.rs", "| Self::Charm => None,", f"| Self::Charm => Some({value}),"), [f"since Some({shown})"])
        self.assertEqual(added("catalog/magic/coverage.rs", "| Self::Charm => None,", f"| Self::Charm => Some(crate::world::gates::{gate}),"), [])
        (core / "world/new_rule.rs").write_text(tests + rule.replace("ASK", "w.in_wave(1)"))
        self.assertEqual(found(), ["in_wave(1)"], "code after a test module")

    def test_errors_come_first(self):
        """An agent reads at most 8 KB. The first errors of a long log and its end must both be there."""
        log = HOME / "long.log"
        log.write_text("start\nerror[E0308]: wrong type\n --> src/a.rs:3\n" + "noise line\n" * 5000 + "test result: FAILED\n")
        text = lane.digest(log, 7600)
        self.assertLessEqual(len(text.encode()), 7600)
        self.assertIn("src/a.rs:3", text)
        self.assertTrue(text.endswith("test result: FAILED"))
        log.write_text(("error: number\n" + "한 줄 " * 90 + "\n") * 500)
        for room in (7600, 1500):
            text = lane.digest(log, room)
            self.assertLessEqual(len(text.encode()), room)
            self.assertTrue(text.startswith("--- errors\nerror: number\n"))


class Roles(unittest.TestCase):
    """The texts are filled in and obeyed at night without a second look, so a wrong name in them would stop every agent of a role."""
    NAMES = "id ids title role attempt token lane x result finish brief gpt package measured findings previous base branch gate wave handed trunk repo root".split()
    EXTRA = {"build": "acceptance tests unplanned_files deviations left_out brief_findings", "review": "accept problems gpt", "confirm": "confirmed refuted",
             "train": "merged rejected conflicts", "play": "passed not_run failures", "capture": "captures", "settle": "changed open"}
    SAME = {"fix": "build", "second": "review"}

    def test_the_texts_are_in_git(self):
        """The root .gitignore ignores build.*, which would drop roles/build.md from a new commit or checkout. Ask Git itself."""
        files = sorted((HERE.parent / "roles").glob("*.md"))
        git = lambda *words: subprocess.run(["git", "-C", str(HERE), *words], text=True, capture_output=True)
        for path in files:
            with self.subTest(path.name):
                self.assertEqual(git("check-ignore", "-q", "--no-index", str(path)).returncode, 1, "ignored")
                self.assertEqual(git("ls-files", "--error-unmatch", str(path)).returncode, 0, "not tracked")

    def test_the_texts_fit_to_the_tools(self):
        """Fill in every text, parse its example of a result and look up every lane command that it names."""
        folder = HERE.parent / "roles"
        common, found = (folder / "COMMON.md").read_text(), {p.stem for p in folder.glob("*.md")}
        self.assertEqual(found, {"COMMON", *self.EXTRA, *self.SAME})
        for role in found - {"COMMON"}:
            text = string.Template(common + (folder / f"{role}.md").read_text()).substitute({n: f"<{n}>" for n in self.NAMES} | {"x": "LANE"})
            result = json.loads(re.search(r"^Result: (.*)$", text, re.M)[1])
            self.assertLessEqual({"status", "summary", "commit", *self.EXTRA[self.SAME.get(role, role)].split()}, set(result), role)
            used = set(re.findall(r"`LANE ([\w-]+)", text))
            self.assertLessEqual(used, lane.BUILDS | {"open", "more", "stop", "log", "--help"}, role)


if __name__ == "__main__":
    unittest.main()
