#!/usr/bin/env python3
"""The pool with a false memory file, a private room and small processes. 100 MB stand for 1 GiB of the real computer.

Each test starts real supervisors. None of them touches the live pool. Run: python3 -B outputs/crt-port/tests/jobs_test.py
"""
import json, os, pathlib, signal, subprocess, sys, tempfile, threading, time, unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import jobs

JOBS = str(HERE.parent / "jobs.py")
HOG = "import sys,time\na=bytearray(int(float(sys.argv[1])*2**30))\nfor i in range(0,len(a),4096):\n  a[i]=1\n  if i%(8<<20)==0:time.sleep(.02)\ntime.sleep(float(sys.argv[2]))"


class Pool(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.room = pathlib.Path(self.dir.name)
        self.memory = self.room / "meminfo"
        self.show(100)
        self.limits = {"room": str(self.room), "meminfo": str(self.memory), "reserve": 30, "shed": 22, "shed_all": 15, "cpus": 64}
        self.old = {k: os.environ.pop(k, None) for k in ("CRT_POOL", "CRT_JOBS", "CARGO_TARGET_DIR")}
        os.environ["CRT_POOL"] = json.dumps(self.limits)
        self.started = []

    def tearDown(self):
        for p in self.started:
            if p.poll() is None:
                p.terminate()
            p.communicate()
        os.environ.pop("CRT_POOL", None)
        os.environ.update({k: v for k, v in self.old.items() if v is not None})
        self.dir.cleanup()

    def show(self, gib):
        new = self.memory.with_suffix(".new")
        new.write_text(f"MemAvailable: {int(gib * 2**20)} kB\n")
        new.replace(self.memory)

    def start(self, *cmd, **env):
        p = subprocess.Popen([sys.executable, "-B", JOBS, *map(str, cmd)], env=os.environ | env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.started.append(p)
        return p

    def peaks(self, kind, n, *values, code=0):
        with open(self.room / "peaks.jsonl", "a") as f:
            f.writelines(json.dumps({"kind": kind, "jobs": n, "peak": v, "code": code}) + "\n" for v in values)

    def until(self, what, seconds=10):
        end = time.time() + seconds
        while not (got := what()):
            self.assertLess(time.time(), end, "waited too long")
            time.sleep(.05)
        return got

    def test_kinds(self):
        """The memory of a command follows from its words, so the words that agents and the old script use must map to the right kind."""
        kinds = {
            "cargo check --locked -p crt-core": "check", "timeout 235 cargo check --workspace --all-targets": "check-ws", "cargo check": "check-ws",
            "cargo check -p crt-core --all-targets": "check-ws", "cargo clippy --workspace": "clippy", "cargo build --locked -p x --bin crt": "client", "cargo build -p x --release": "release", "cmake --build /x --target y": "cmake",
            "python3 -B /a/run-tests.py": "ws", "cargo test --workspace --locked --doc": "doc", "python3 run-tests.py -p crt-core": "crate", "python3 run-tests.py -p crt-core --test death": "suite",
            "python3 run-tests.py -p cataclysm-rusty-twilight --bin crt weather": "client", "sh -c python3 native-save-smoke.py --jobs 4": "bn",
            "env A=1 timeout 9 python3 -B /x/tool.py --fast": "other:tool.py", "/target/debug/crt --replay w": "other:crt"}
        self.assertEqual({k: jobs.kind_of(k.split()) for k in kinds}, kinds)

    def test_booking(self):
        """The first value counts until there are 5 samples of the same kind and number of jobs, then their upper quartile."""
        self.assertEqual(jobs.booking(self.room, "suite", 4), 4.5)
        self.peaks("suite", 4, 1, 1, 1, 9, code=1)  # builds with errors end early and say nothing
        self.peaks("suite", 8, 1, 1, 1, 1, 1)
        self.peaks("suite", 4, 1, 1.2, 1.4, 1.6)
        self.assertEqual(jobs.booking(self.room, "suite", 4), 4.5)
        self.peaks("suite", 4, 6)
        self.assertEqual(jobs.booking(self.room, "suite", 4), 1.6)
        self.peaks("suite", 4, *[2] * 30)  # old samples leave
        self.assertEqual(jobs.booking(self.room, "suite", 4), 2)
        for row in [{"peak": .2, "built": False}] * 30 + [{"peak": 2, "built": True}]:
            with open(self.room / "peaks.jsonl", "a") as f:
                f.write(json.dumps({"kind": "suite", "jobs": 4, "code": 0} | row) + "\n")
        self.assertEqual(jobs.booking(self.room, "suite", 4), 2, "runs with nothing to build do not lower it")
        self.assertEqual([jobs.booking(self.room, *x) for x in (("ws", 16), ("ws", 32), ("bn", 1), ("bn", 4), ("other:x", 4))], [6.8, 9.8, 6.8, 16, 2.5])

    def test_share(self):
        """A command starts only when the reserve stays free after its booking and after all that running commands may still take."""
        ticket = self.room / f"wait-1.0-1-{os.getpid()}"
        ticket.touch()
        ask = lambda kind, prio=1: jobs.share(jobs.config(), kind, None, prio, 1)
        self.assertEqual([ask("suite"), ask("ws", 0), ask("bn")], [(8, 4.5), (16, 6.8), (8, 32)])
        jobs.replace(self.room / f"run-{os.getpid()}", {"boss": 1, "at": time.time(), "kind": "ws", "book": 10, "jobs": 40, "prio": 1, "use": 4})
        self.assertEqual(ask("suite"), (4, 4.5))
        self.show(39.2)  # 39.2 - 0.8 * 6 still owed - 4.5 = 29.9
        self.assertIsNone(ask("suite"))
        self.show(39.4)
        self.assertIsNotNone(ask("suite"))
        (self.room / "promised").write_text(f"{time.time()} 7\n{time.time() - 70} 7\n")  # a command of the version before
        self.assertIsNone(ask("suite"))
        jobs.replace(self.room / f"run-{os.getpid()}", {"boss": 1, "at": time.time(), "kind": "ws", "book": 1, "jobs": 61, "prio": 1, "use": 4})
        self.show(100)
        self.assertIsNone(ask("suite"), "no jobs are left")

    def test_order(self):
        """40 commands wait. A train passes all, then age decides; small ones pass the first one, but only for 2 minutes."""
        self.show(31)
        for n in (4, 8):
            self.peaks("other:echo", n, *[5] * 6)  # big ones, for small ones may pass each other
        people = [self.start("sh", "-c", f"echo {i} >> {self.room}/order; sleep .1") for i in range(12)]
        for p in people:  # exact order needs exact times
            self.until(lambda: list(self.room.glob(f"wait-*-{p.pid}")))
        line = jobs.queue(self.room)
        self.assertEqual(len(line), 12)
        fake = [(1, 5000. + i, os.getpid()) for i in range(28)]
        for prio, at, pid in fake:
            (self.room / f"wait-{at:.3f}-{prio}-{pid}").touch()
        train = self.room / f"wait-{time.time():.3f}-0-{os.getpid()}"
        train.touch()
        self.assertEqual(jobs.queue(self.room)[0][0], 0, "the train is first")
        self.assertEqual([at for _, at, _ in jobs.queue(self.room)[1:29]], [at for _, at, _ in fake])
        for path in [train, *self.room.glob("wait-5*")]:
            path.unlink()
        self.show(36)  # 5 GiB each: one after the other
        for p in people:
            self.assertEqual(p.wait(60), 0)
        by_age = [str(next(i for i, p in enumerate(people) if p.pid == pid)) for _, _, pid in line]
        self.assertEqual((self.room / "order").read_text().split()[:3], by_age[:3])

    def test_small_passes(self):
        """A command of 3 GiB starts before a waiting one of 7 GiB. After 2 minutes nobody passes, so large commands never starve. A train is never passed, for all other work waits for it."""
        other = subprocess.Popen(["sleep", "30"])
        self.addCleanup(other.wait)
        self.addCleanup(other.kill)
        self.show(35)
        (self.room / f"wait-9.0-1-{os.getpid()}").touch()
        ask = lambda kind: jobs.share(jobs.config(), kind, None, 1, 9)
        first = self.room / f"wait-{time.time() - 60:.3f}-1-{other.pid}"
        (self.room / f"wait-9.0-1-{os.getpid()}").rename(self.room / f"wait-{time.time():.3f}-1-{os.getpid()}")
        first.touch()
        self.assertIsNotNone(ask("check"))
        self.show(100)
        self.assertIsNone(ask("ws"), "a large command keeps its place")
        first.rename(self.room / f"wait-{time.time() - 130:.3f}-1-{other.pid}")
        self.assertIsNone(ask("check"))
        next(self.room.glob(f"wait-*-{other.pid}")).rename(self.room / f"wait-{time.time():.3f}-0-{other.pid}")
        self.assertIsNone(ask("check"), "nobody passes a train")

    def test_a_first_command_without_hope_stops_nobody(self):
        """The owner holds so much memory that the first command could not start even alone. Smaller ones go on, also after 2 minutes. When our own commands hold the memory, they wait."""
        other = subprocess.Popen(["sleep", "30"])
        self.addCleanup(other.wait)
        self.addCleanup(other.kill)
        (self.room / f"wait-{time.time() - 300:.3f}-1-{other.pid}").write_text("6.80")
        (self.room / f"wait-{time.time():.3f}-1-{os.getpid()}").touch()
        ask = lambda: jobs.share(jobs.config(), "suite", None, 1, 9)
        self.show(35)
        self.assertIsNotNone(ask())
        self.show(37)
        self.assertIsNone(ask(), "the first one can start now")
        self.show(35)
        jobs.replace(self.room / f"run-{os.getpid()}", {"boss": 1, "at": 1, "kind": "x", "book": 3, "jobs": 4, "prio": 1, "use": 3})
        self.assertIsNone(ask(), "the first one can start when ours ends")

    def test_a_long_run_gives_most_of_its_booking_back(self):
        """A run that uses little for minutes must not keep the memory of its peak from all others. A young one counts more, for its peak is still to come."""
        (self.room / f"wait-{time.time():.3f}-1-{os.getpid()}").touch()
        ask = lambda age: (jobs.replace(self.room / f"run-{os.getpid()}", {"boss": 1, "at": time.time() - age, "kind": "bn", "book": 8, "jobs": 1, "prio": 1, "use": 0}),
                           jobs.share(jobs.config(), "suite", None, 1, 9))[1]
        self.show(38)  # 8 are left; the suite needs 4.5, and 6.4 or 2 are owed
        self.assertIsNone(ask(5))
        self.assertIsNotNone(ask(300))

    def test_codes_and_environment(self):
        """The old script and the checks of wave 2 rely on the exit code, the output and the three variables."""
        p = self.start("sh", "-c", "echo $CRT_JOBS $CARGO_BUILD_JOBS $CMAKE_BUILD_PARALLEL_LEVEL $(cat /proc/self/oom_score_adj) $(nice); exit 7")
        # Linux caps niceness at 19, including when the caller already ran under nice.
        expected_nice = min(19, os.nice(0) + 10)
        self.assertEqual((p.communicate()[0].split(), p.returncode), (["8", "8", "8", "700", str(expected_nice)], 7))
        row = json.loads((self.room / "peaks.jsonl").read_text().splitlines()[-1])
        self.assertEqual((row["jobs"], row["code"]), (8, 7))
        p = self.start("sh", "-c", f"{sys.executable} -B {JOBS} sh -c 'echo $CRT_JOBS'", CRT_JOBS="3")
        self.assertEqual(p.communicate()[0], "3\n", "a command inside another one runs directly")
        self.assertEqual(self.start("true", CARGO_TARGET_DIR="/x/lane-3-target").wait(), 0)

    def test_run_tests_uses_the_pool(self):
        """run-tests.py starts itself again under the pool, keeps its selection and its exit code, and is measured. A tiny crate is enough."""
        crate = self.room / "tiny"
        (crate / "src").mkdir(parents=True)
        (crate / "Cargo.toml").write_text('[package]\nname = "tiny"\nversion = "0.1.0"\nedition = "2021"\n')
        (crate / "src/lib.rs").write_text("#[test]\nfn good() {}\n#[test]\nfn bad() { panic!() }\n")
        subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=crate, check=True, capture_output=True)
        run = lambda *words: subprocess.run([sys.executable, "-B", str(HERE.parent / "run-tests.py"), "-p", "tiny", *words], cwd=crate, capture_output=True, text=True)
        good, bad = run("good"), run()
        self.assertEqual((good.returncode, bad.returncode), (0, 1), good.stdout + good.stderr)
        self.assertIn(", 1 tests (0 more ignored)", good.stdout)
        self.assertIn("FAILED tiny", bad.stdout)
        rows = [json.loads(line) for line in (self.room / "peaks.jsonl").read_text().splitlines()]
        self.assertEqual([(r["kind"], r["code"]) for r in rows], [("client", 0), ("client", 1)])
        self.assertTrue((self.room / "pace.json").exists())

    def test_leftovers_of_a_stopped_run_do_no_harm(self):
        """Tests name directories by process number, and in a lane these numbers come again after a stop. A second run must not meet the directories of the first.

        The test makes its directory and leaves it, as a stopped one does. Each run has a new process space, so the number is the same."""
        crate, tmp, target = self.room / "tiny", self.room / "tmp", self.room / "target"
        (crate / "src").mkdir(parents=True)
        tmp.mkdir()
        (crate / "Cargo.toml").write_text('[package]\nname = "tiny"\nversion = "0.1.0"\nedition = "2021"\n')
        (crate / "src/lib.rs").write_text("""#[test]
fn a() {
    println!("DIR {}", std::env::temp_dir().display());
    std::fs::create_dir(std::env::temp_dir().join("x-1")).unwrap();
    let data = std::path::Path::new(&std::env::var("CARGO_TARGET_DIR").unwrap()).join("tmp");
    std::fs::create_dir_all(data.join("copy")).unwrap();
}
""")
        subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=crate, check=True, capture_output=True)
        (target / "tmp/old").mkdir(parents=True)
        os.utime(target / "tmp/old", (1, 1))
        for _ in range(2):
            p = subprocess.run([sys.executable, "-B", str(HERE.parent / "run-tests.py"), "-p", "tiny"], cwd=crate, capture_output=True, text=True,
                               env=os.environ | {"TMPDIR": str(tmp), "CARGO_TARGET_DIR": str(target)})
            self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertEqual(list(tmp.iterdir()), [], "a run that ends cleans up")
        self.assertEqual([p.name for p in (target / "tmp").iterdir()], ["old"], "only what this run left is removed")

    def test_run_writes_log_and_status(self):
        """lane.py follows a command through its log and its status file."""
        log, status = self.room / "log", self.room / "status"
        code = jobs.run(["sh", "-c", "echo out; echo $WORD >&2; exit 3"], env={"WORD": "err"}, log=log, status=status, cwd="/", tag="lane x")
        self.assertEqual((code, json.loads(status.read_text())), (3, {"state": "done", "code": 3}))
        self.assertIn("out\nerr\n", log.read_text())
        self.assertFalse(list(self.room.glob("run-*")) + list(self.room.glob("wait-*")))

    def test_a_hung_command_ends(self):
        """A command that waits for ever, for example a client that waits for a key, keeps its jobs and memory. The limit ends it and all below it."""
        os.environ["CRT_POOL"] = json.dumps(self.limits | {"command_limit": 1})
        mark = f"8{os.getpid()}"
        status, log = self.room / "status", self.room / "log"
        self.assertEqual(jobs.run(["sh", "-c", f"setsid sleep {mark} & sleep {mark}"], status=status, log=log), 124)
        self.assertEqual(json.loads(status.read_text()), {"state": "done", "code": 124})
        self.assertIn("the limit of one command", log.read_text())
        self.assertEqual(subprocess.run(["pgrep", "-f", f"^sleep {mark}"], capture_output=True).returncode, 1)
        self.assertEqual(jobs.running(self.room), [])

    def test_a_run_says_whether_it_built(self):
        """The booking leaves out runs that built nothing, so each run of cargo notes whether its log shows a compiled crate."""
        log = self.room / "log"
        for line in ("    Finished test [optimized]", "   Compiling x v0.1", "    Finished dev [optimized]"):
            jobs.run(["sh", "-c", f"echo '{line}'"], kind="check", log=log)
        jobs.run(["true"], kind="bn", log=log)
        rows = [json.loads(x) for x in (self.room / "peaks.jsonl").read_text().splitlines()]
        self.assertEqual([r.get("built") for r in rows], [False, True, False, None])
        self.assertEqual([r.get("whole") for r in rows], [True, False, True, None])

    def test_red_tests_after_a_whole_build_count(self):
        """Most runs of a builder have a red test. They compiled everything, so their peaks count; those of builds with an error do not."""
        with open(self.room / "peaks.jsonl", "a") as f:
            for whole, peak in ((False, .5), (True, 6)):
                f.writelines(json.dumps({"kind": "suite", "jobs": 8, "peak": peak, "code": 1, "built": True, "whole": whole}) + "\n" for _ in range(5))
        self.assertEqual(jobs.booking(self.room, "suite", 8), 6)

    def test_nothing_survives(self):
        """When a supervisor ends in any way, all its programs end, also detached ones, and its booking goes."""
        for n, sig in enumerate((signal.SIGKILL, signal.SIGTERM)):
            mark = f"9{os.getpid()}.{n}"
            p = self.start("sh", "-c", f"setsid sleep {mark} & sleep {mark}")
            find = lambda: subprocess.run(["pgrep", "-f", f"^sleep {mark}"], capture_output=True, text=True).stdout.split()
            self.until(lambda: len(find()) == 2)
            p.send_signal(sig)
            p.wait()
            self.until(lambda: not find(), 3)
            self.assertEqual(jobs.running(self.room), [])

    def test_owner_takes_memory(self):
        """The owner takes 34 of 57 GiB with 3 GiB/s, more than twice as fast as a real training. Our commands stop, start again later and all end well. 100 MB stand for 1 GiB.

        The commands hold their memory until the test lets them go. With commands that end by themselves the memory
        was often never short while one still ran, and then there was nothing to give back."""
        scale = {"reserve": 3, "shed": 2.2, "shed_all": 1.5, "cpus": 400}
        os.environ["CRT_POOL"] = json.dumps(self.limits | scale)
        owner, low, over, go = [0.], [], threading.Event(), self.room / "go"

        def machine():
            while not over.is_set():
                free = 5.7 - owner[0] - sum(jobs.tree_gib(j["boss"]) for j in jobs.running(self.room))
                low.append(free)
                self.show(max(free, 0))
                time.sleep(.05)

        def full(least=4, still=1.5):
            """The commands that run, when all of them hold their memory and no other one has started for a moment."""
            now, since = None, time.time()

            def settled():
                nonlocal now, since
                rows = jobs.running(self.room)
                bosses = sorted(j["boss"] for j in rows)
                if bosses != now or not all(j["use"] >= .25 for j in rows):
                    now, since = bosses, time.time()
                return len(rows) >= least and time.time() - since >= still and rows
            return self.until(settled, 60)

        watch = threading.Thread(target=machine)
        self.show(5.7)
        for n in (4, 8):
            self.peaks("check", n, *[.3] * 6)
            self.peaks("suite", n, *[.42] * 6)
        watch.start()
        try:
            words = [("cargo check -p x", .28), ("cargo test -p crt-core --lib", .4)]
            hog = HOG.replace("time.sleep(float(sys.argv[2]))", "import os\nwhile not os.path.exists(sys.argv[2]):time.sleep(.05)")
            people = [self.start(sys.executable, "-c", hog, words[i % 2][1], go, words[i % 2][0]) for i in range(16)]
            busy = len(full())
            calm = min(low)
            while owner[0] < 3.4:
                owner[0] += .03
                time.sleep(.1)
            self.until(lambda: len(jobs.running(self.room)) < busy and low[-1] >= scale["shed"], 60)
            owner[0] = .5
            full()
            go.touch()
            text = "".join(p.communicate(timeout=60)[1] for p in people)
        finally:
            go.touch()
            over.set()
            watch.join()
        self.assertEqual({p.returncode for p in people}, {0})
        self.assertGreaterEqual(busy, 4)
        self.assertGreaterEqual(calm, 2.5, "bookings hold the reserve while the owner is calm")
        self.assertIn("stopped to give memory back", text)
        self.assertGreaterEqual(min(low), 1.5, "earlyoom acts at 11")


if __name__ == "__main__":
    unittest.main()
