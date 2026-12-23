"""Tests of prepare-trunk.py on a copy of the committed crates. Needs cargo fmt in PATH and the plan of the wide port.

python3 -B outputs/crt-port/tests/prepare_trunk_test.py          a few seconds
CRT_COMPILE=1 python3 -B outputs/crt-port/tests/prepare_trunk_test.py   also compiles the merged branches
"""
import json, os, pathlib, re, subprocess, sys, tempfile, unittest

TOOL = pathlib.Path(__file__).resolve().parent.parent / "prepare-trunk.py"
REPO = TOOL.parents[2]
CORE, CLIENT = "crates/crt-core/src", "crates/crt/src"
CONTROLS = f"{CLIENT}/controls"
GATES, RULES = f"{CORE}/world/gates.rs", f"{CORE}/world/rules.rs"


def run(*command, cwd, check=True):
    done = subprocess.run(command, cwd=cwd, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if check and done.returncode:
        raise AssertionError(f"{command} failed:\n{done.stdout[-4000:]}")
    return done


class Prepared(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="prepare-trunk-")
        self.addCleanup(folder.cleanup)
        self.root = pathlib.Path(folder.name) / "checkout"
        run("git", "clone", "-q", "--shared", str(REPO), str(self.root), cwd=REPO)
        self.git("config", "user.name", "test")
        self.git("config", "user.email", "test@localhost")
        self.prepare()
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "prepared")

    def git(self, *command):
        return run("git", *command, cwd=self.root).stdout

    def prepare(self, *plan, check=True):
        return run(sys.executable, "-B", str(TOOL), str(self.root), *plan, cwd=REPO, check=check)

    def read(self, name):
        return (self.root / name).read_text()

    def edit(self, name, old, new):
        text = self.read(name)
        self.assertEqual(text.count(old), 1, f"{old!r} in {name}")
        (self.root / name).write_text(text.replace(old, new))

    def test_a_second_run_changes_nothing_and_the_code_is_formatted(self):
        self.assertIn(" 0 files written", self.prepare().stdout)
        self.assertEqual(self.git("status", "--short"), "")
        run("cargo", "fmt", "--all", "--check", cwd=self.root)

    def test_a_run_after_a_release_keeps_its_numbers(self):
        """A cut writes numbers for merged packages, and authors fill the planned files."""
        gate = re.search(r"^pub const (\w+): u16 = OPEN;", self.read(GATES), re.M)[1]
        self.edit(GATES, "pub const OPEN: u16 = 3;", "pub const OPEN: u16 = 4;")
        self.edit(GATES, f"pub const {gate}: u16 = OPEN;", f"pub const {gate}: u16 = 3;")
        self.edit(RULES, '    ("0.210.0", 3),\n', '    ("0.210.0", 3),\n    ("0.211.0", 4),\n')
        self.edit("Cargo.toml", 'version = "0.210.0"', 'version = "0.211.0"')
        before = self.git("diff")
        self.assertIn(" 0 files written", self.prepare().stdout)
        self.assertEqual(self.git("diff"), before)

    def test_a_later_run_adds_only_what_is_missing(self):
        """A package that a decision reopens gets its gate and its files. An export in the old form moves to the list."""
        plan = pathlib.Path(self.root.parent / "plan.json")
        plan.write_text(json.dumps({"packages": {
            "new-one": {"status": "todo", "needs": [], "items": ["X01:part"], "new_files": [f"{CORE}/world/new_one/part.rs", "crates/crt-core/tests/new_one.rs"]},
            "waits": {"status": "todo", "needs": ["undecided"], "items": [], "new_files": [f"{CORE}/world/waits.rs"]},
            "undecided": {"status": "hold", "needs": [], "items": [], "new_files": []}}}))
        self.edit(f"{CORE}/lib.rs", "pub use exports::*;\n", "pub use exports::*;\npub use world::{\n    rules::{self, Wave as Rules},\n};\n")
        self.prepare(str(plan))
        self.assertIn("pub const NEW_ONE: u16 = OPEN; // X01\n", self.read(GATES))
        self.assertNotIn("WAITS", self.read(GATES))
        self.assertRegex(self.read(f"{CORE}/world.rs"), r"\nmod new_one;\n")
        self.assertRegex(self.read(f"{CORE}/world/new_one.rs"), r"^//! .*\n\nmod part;\n$")
        self.assertRegex(self.read(f"{CORE}/world/new_one/part.rs"), r"^//! .*`new-one`\.\n$")
        self.assertIn("pub use crate::world::rules;\npub use crate::world::rules::Wave as Rules;\n", self.read(f"{CORE}/exports.rs"))
        changed = self.git("status", "--short", "-uall").split("\n")[:-1]
        self.assertEqual(len(changed), 5, changed)

    def test_an_error_writes_nothing(self):
        self.edit("Cargo.toml", 'version = "0.210.0"', 'version = "0.208.5"')
        self.edit(RULES, '    ("0.210.0", 3),\n', "")
        (self.root / GATES).unlink()
        before = self.git("status", "--short")
        self.assertNotEqual(self.prepare(check=False).returncode, 0)
        self.assertEqual(self.git("status", "--short"), before)

    def test_only_lists_are_merged_line_by_line(self):
        for line in self.read(".gitattributes").splitlines():
            if "merge=union" not in line or "*" in line or line.startswith("#") or line.split()[0].endswith("features.rs"):
                continue
            text = self.read(line.split()[0])
            self.assertNotRegex(text, r"#\[|\bfn |\bimpl |\{", line)

    def test_two_branches_that_extend_the_same_lists_merge(self):
        """Two packages fill their planned files and add a line at the same place of every list. That is the worst case."""
        planned = [f"{CORE}/world/{{}}.rs", f"{CONTROLS}/{{}}.rs", f"{CONTROLS}/vehicles/{{}}.rs", f"{CONTROLS}/mobility/companions/{{}}.rs"]
        names = {"merge-one": 251, "merge-two": 252}
        plan = self.root.parent / "plan.json"
        plan.write_text(json.dumps({"packages": {name: {
            "status": "todo", "needs": [], "items": [], "new_files": [f.format(name.replace("-", "_")) for f in planned]} for name in names}}))
        self.prepare(str(plan))
        self.git("add", "-A")
        self.git("commit", "-qm", "planned")
        base = self.git("rev-parse", "HEAD").strip()
        for name, number in names.items():
            self.git("checkout", "-q", "-b", name, base)
            module, kind = name.replace("-", "_"), name.title().replace("-", "")
            words = {"GATE": module.upper(), "MODULE": module, "KIND": kind, "NUMBER": str(number)}
            for file, code in zip(planned, (RULE, PANEL, DEVICE, ACTION)):
                (self.root / file.format(module)).write_text(re.sub("|".join(words), lambda m: words[m[0]], code))
            for file, line in ((f"{CORE}/exports.rs", f"pub use crate::world::{kind};"), (f"{CORE}/world/exports.rs", f"pub use super::{module}::{kind};")):
                (self.root / file).write_text(self.read(file) + line + "\n")
            for file, line in ((f"{CONTROLS}/panel_list.rs", "PANEL"), (f"{CONTROLS}/vehicles/device_list.rs", "DEVICE"),
                               (f"{CONTROLS}/mobility/companions/action_list.rs", "ACTION")):
                self.edit(file, "\n];", f"\n    &{module}::{line},\n];")
            run("cargo", "fmt", "--all", cwd=self.root)
            self.git("commit", "-qam", name)
        self.git("checkout", "-q", "-b", "train", base)
        for name in names:
            self.git("merge", "-q", "--no-ff", "--no-edit", name)
        for name in names:
            module = name.replace("-", "_")
            self.assertEqual(self.read(f"{CORE}/exports.rs").count(f"::{module.title().replace('_', '')};"), 1)
            for file in ("panel_list.rs", "vehicles/device_list.rs", "mobility/companions/action_list.rs"):
                self.assertEqual(self.read(f"{CONTROLS}/{file}").count(f"&{module}::"), 1, file)
        run("cargo", "fmt", "--all", cwd=self.root)
        if os.environ.get("CRT_COMPILE"):
            jobs = [sys.executable, "-B", str(TOOL.with_name("jobs.py"))]
            run(*jobs, "cargo", "check", "--workspace", "--all-targets", "--all-features", "--locked", cwd=self.root)
            for package, only in (("crt-core", "no_gate_is"), ("cataclysm-rusty-twilight", "have_unique")):
                done = run(*jobs, "cargo", "test", "--locked", "-p", package, "--lib" if package == "crt-core" else "--bins", only, cwd=self.root)
                self.assertRegex(done.stdout, r"test result: ok\. [1-9]")


RULE = """//! A rule behind the gate of its package.
use super::{gates, World};

pub struct KIND;

impl KIND {
    pub fn applies(world: &World<'_>) -> bool {
        world.in_wave(gates::GATE)
    }
}
"""
PANEL = """//! A list of the client.
use super::PanelDef;

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "MODULE",
    key: None,
    available: |game| crt_core::KIND::applies(&game.mission.world),
    ..super::uses::PANEL
};
"""
DEVICE = """//! A device of a vehicle.
use super::*;

pub(super) const DEVICE: Device = Device {
    number: NUMBER,
    moving: false,
    mounts: |_, _| vec![],
    row: |_, _, _, _| unreachable!(),
    act: |_, _, _, _| Ok(Step::Free),
};
"""
ACTION = """//! An action of an animal.
use super::*;

pub(super) const ACTION: AnimalAction = AnimalAction {
    id: NUMBER,
    entries: |_| vec![],
    ..robots::CARD
};
"""

if __name__ == "__main__":
    unittest.main()
