"""Tests of prepare-trunk.py on a copy of the committed crates. Needs cargo fmt in PATH.

python3 -B outputs/crt-port/tests/prepare_trunk_test.py          a few seconds
CRT_COMPILE=1 python3 -B outputs/crt-port/tests/prepare_trunk_test.py   also compiles the merged branches
"""
import json, os, pathlib, re, subprocess, sys, tempfile, unittest
from port_fixture import restore_pending_work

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
        # A checkout need not contain an operator's private port directory.
        self.plan = self.root.parent / "pending.json"
        pending = json.loads(TOOL.with_name("packages.json").read_text())
        restore_pending_work(pending)
        self.plan.write_text(json.dumps(pending))
        self.prepare()
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "prepared")

    def git(self, *command):
        return run("git", *command, cwd=self.root).stdout

    def compile(self, *command):
        if os.environ.get("CRT_COMPILE"):
            return run(sys.executable, "-B", str(TOOL.with_name("jobs.py")), "cargo", *command, "--locked", cwd=self.root).stdout

    def prepare(self, plan=None, check=True):
        return run(sys.executable, "-B", str(TOOL), str(self.root), plan or self.plan, cwd=REPO, check=check)

    def read(self, name):
        return (self.root / name).read_text()

    def edit(self, name, old, new):
        text = self.read(name)
        self.assertEqual(text.count(old), 1, f"{old!r} in {name}")
        (self.root / name).write_text(text.replace(old, new))

    def fresh_clone(self):
        """The commit alone. A file that Git left out is still in the checkout, so only a clone shows that it is missing."""
        clone = self.root.with_name("clone")
        run("git", "clone", "-q", "--shared", str(self.root), str(clone), cwd=self.root)
        return clone

    def test_a_second_run_changes_nothing_and_a_clone_has_every_file(self):
        """rustfmt follows the `mod` lines, so it refuses a module without its file."""
        self.assertIn(" 0 files written", self.prepare().stdout)
        self.assertEqual(self.git("status", "--short", "--ignored"), "")
        run("cargo", "fmt", "--all", "--check", cwd=self.fresh_clone())

    def test_a_planned_file_that_git_ignores_is_refused(self):
        """Allow Rust build modules and refuse an ignored source before writing any files."""
        name = f"{CORE}/world/stage/part.rs"
        with (self.root / ".gitignore").open("a") as rules:
            rules.write(f"\n/{name}\n")
        plan = self.root.parent / "plan.json"
        for files, code in (([f"{CORE}/world/build.rs", f"{CORE}/world/build/part.rs"], 0), ([name], 1)):
            plan.write_text(json.dumps({"packages": {f"new-{code}": {"status": "todo", "needs": [], "items": [], "new_files": files}}}))
            before = self.git("status", "--short", "--ignored", "-uall")
            done = self.prepare(str(plan), check=False)
            self.assertEqual(done.returncode, code, done.stdout)
            now = self.git("status", "--short", "--ignored", "-uall")
            if code:
                self.assertIn("Git ignores these planned files", done.stdout)
                self.assertIn(name, done.stdout)
                self.assertEqual(now, before)
                self.assertFalse((self.root / name).exists())
            for file in files if not code else []:
                self.assertIn(f"?? {file}\n", now)

    def test_a_module_that_a_package_removed_stays_away(self):
        """The plan still calls the package open. Its gate shows that it had its modules, so the run only names the file."""
        name = next(f for f in self.git("grep", "-l", "^//! Planned for the package", "--", f"{CORE}/world/*.rs").split()
                    if f.count("/") == 4 and re.search(rf"^mod {pathlib.PurePath(f).stem};", self.read(f"{CORE}/world.rs"), re.M))
        (self.root / name).unlink()
        self.edit(f"{CORE}/world.rs", f"\nmod {pathlib.PurePath(name).stem};\n", "\n")
        done = self.prepare().stdout
        self.assertIn(" 0 files written", done)
        self.assertIn(f"absent: {name}, named by ", done)

    def test_a_shared_file_that_nobody_plans_is_named(self):
        """Otherwise each package that shares it would create it."""
        plan, name = self.root.parent / "plan.json", f"{CORE}/world/nobody.rs"
        entry = {"status": "todo", "needs": [], "items": [], "new_files": [], "seam_files": [name, f"{CORE}/world.rs"]}
        plan.write_text(json.dumps({"packages": {"one": entry, "two": entry}}))
        self.assertIn(f"absent: {name}, named by one, two\n", self.prepare(str(plan)).stdout)

    def test_exports_keep_the_meaning_of_their_paths(self):
        """The list is one module deeper, so `self` and `super` change there and `crate` does not. A path that may start
        with another crate or an item of the file stays where it is."""
        self.edit(f"{CORE}/world.rs", "\npub use exports::*;\n", """
pub use exports::*;
pub use crate::catalog::ItemDefinition as ItemAlias;
pub use self::community::{self as community_alias};
pub use self::needs::Needs as NeedsAlias;
pub use super::map::Map as MapAlias;
pub use std::fmt::Debug as DebugAlias;
pub use Needs as SecondAlias;
""")
        self.edit(f"{CORE}/lib.rs", "\npub use exports::*;\n", """
pub use exports::*;
pub use crate::world::Needs as Needs2;
pub use world::{community_alias, DebugAlias, ItemAlias, MapAlias, NeedsAlias, SecondAlias};
""")
        self.prepare()
        rows = self.read(f"{CORE}/world/exports.rs").splitlines()
        for row in ("crate::catalog::ItemDefinition as ItemAlias", "super::community as community_alias", "super::needs::Needs as NeedsAlias", "super::super::map::Map as MapAlias"):
            self.assertIn(f"pub use {row};", rows)
        self.assertIn("pub use crate::world::Needs as Needs2;\n", self.read(f"{CORE}/exports.rs"))
        self.assertIn("\npub use std::fmt::Debug as DebugAlias;\npub use Needs as SecondAlias;\n", self.read(f"{CORE}/world.rs"))
        self.compile("check", "-p", "crt-core")

    def test_a_run_after_a_release_keeps_its_numbers(self):
        """A cut writes numbers for merged packages, and authors fill the planned files."""
        # A release can have no new rules. Give the test its own pending package.
        plan = json.loads(self.plan.read_text())
        plan["packages"]["test-cut"] = {"status": "todo", "needs": [], "items": [], "new_files": []}
        self.plan.write_text(json.dumps(plan))
        self.prepare()
        wave = int(re.search(r"^pub const OPEN: u16 = (\d+);", self.read(GATES), re.M)[1])
        minor = int(re.search(r'^version = "0\.(\d+)\.0"$', self.read("Cargo.toml"), re.M)[1])
        self.edit(GATES, f"pub const OPEN: u16 = {wave};", f"pub const OPEN: u16 = {wave + 1};")
        self.edit(GATES, "pub const TEST_CUT: u16 = OPEN;", f"pub const TEST_CUT: u16 = {wave};")
        row = f'    ("0.{minor}.0", {wave}),\n'
        self.edit(RULES, row, row + f'    ("0.{minor + 1}.0", {wave + 1}),\n')
        self.edit("Cargo.toml", f'version = "0.{minor}.0"', f'version = "0.{minor + 1}.0"')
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
        # Force the historical upgrade path with an invalid predecessor.
        self.edit(RULES, '    ("0.210.0", 3),\n', '    ("0.208.5", 3),\n')
        (self.root / GATES).unlink()
        before = self.git("status", "--short")
        done = self.prepare(check=False)
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("the last release is not 0.209.0 with wave 2", done.stdout)
        self.assertEqual(self.git("status", "--short"), before)

    def test_only_lists_are_merged_line_by_line(self):
        for line in self.read(".gitattributes").splitlines():
            if "merge=union" not in line or "*" in line or line.startswith("#") or line.split()[0].endswith("features.rs"):
                continue
            # A table may keep rustfmt out, and a row may have its `cfg` on the same line.
            text = re.sub(r"^#\[rustfmt::skip\]$|^ +#\[cfg\([^\n]*\)\](?= &)", "", self.read(line.split()[0]), flags=re.M)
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
        self.git("commit", "-qam", "the order of the merged lines", "--allow-empty")
        self.root = self.fresh_clone()
        self.compile("check", "--workspace", "--all-targets", "--all-features")
        for package, target, only in (("crt-core", "--lib", "no_gate_is"), ("cataclysm-rusty-twilight", "--bins", "have_unique")):
            if done := self.compile("test", "-p", package, target, only):
                self.assertRegex(done, r"test result: ok\. [1-9]")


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
