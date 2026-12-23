#!/usr/bin/env python3
"""Prepare a checkout of CRT for many packages that are written at the same time.

Usage: prepare-trunk.py CHECKOUT [PLAN]     PLAN is wide/packages.wide.json in the root of the port when left out

1. Every planned source module of an open package exists with one doc line and its `mod` line, and so do missing parents.
2. world/gates.rs has one constant for each open package. New ones are "= OPEN", old ones stay as they are.
3. The release that opens the next wave is in rules.rs, Cargo.toml and Cargo.lock.
4. The exports of lib.rs and world.rs and the lists of the client are files with one entry on each line. Git keeps
   the lines of both branches there (merge=union in .gitattributes).

A second run changes nothing. A run after a merge adds only what is new: gates and modules of a package without a gate, for
example one that was reopened, and `pub use` lines, which move to the exports. A package with a gate had its modules before,
so one that is gone was removed on purpose. The run names every source file that open packages plan or share and that is
absent: correct the plan there. All files are written at the end, so an error leaves the checkout as it was. A planned file
that .gitignore covers is an error, because git add would leave it out without a word.
rustfmt has to be in PATH. After a union merge run cargo fmt: Git does not sort the lines that it keeps.
"""
import json, pathlib, re, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parent
RELEASE, WAVE, BEFORE = "0.210.0", 3, "0.209.0"
# The packages of wave 2 ask for wave 2 by its number. The plan calls them open until each is merged.
WAVE_2 = set("""animal-menu b-corpses b-live-explosives b-map-foundation b-stat-range f-client-status f-targets-reports
    items-craft-outcome items-map-loot items-use-core npc-dialogue-engine sm-morale-ledger sm-timed-effects ui-messages
    ui-zones veh-foundation w-events w-mapgen-notes w-smash""".split())
CORE, CLIENT = "crates/crt-core/src", "crates/crt/src"
MOD = re.compile(r"(?:pub(?:\([^)]*\))? )?mod (\w+)( \{|;)")
# The first item that is neither a module nor an import ends the head of a file.
ITEM = re.compile(r"(?:pub(?:\([^)]*\))? )?(?:const|static|fn|struct|enum|impl|trait|type|unsafe|\w+!)(?!\w)")


class Tree:
    """The files of a checkout. Changes stay in memory until save()."""

    def __init__(self, root):
        self.root, self.files = root, {}

    def has(self, name):
        return name in self.files or (self.root / name).is_file()

    def read(self, name):
        if name not in self.files:
            self.files[name] = (self.root / name).read_text()
            if re.search(r"^<<<<<<< ", self.files[name], re.M):
                sys.exit(f"{name} has an open merge conflict")
        return self.files[name]

    def write(self, name, text):
        self.files[name] = text

    def swap(self, name, old, new):
        text = self.read(name)
        if text.count(old) != 1:
            sys.exit(f"{name}: expected exactly once, found {text.count(old)} times:\n{old}")
        self.write(name, text.replace(old, new))

    def save(self, planned):
        changed = [n for n, t in sorted(self.files.items()) if not (self.root / n).is_file() or (self.root / n).read_text() != t]
        # Git answers 1 when it ignores none of the names. It never names a file that is tracked.
        asked = subprocess.run(["git", "check-ignore", "--stdin"], cwd=self.root, input="\n".join({*changed, *planned}) + "\n", text=True, stdout=subprocess.PIPE)
        if asked.returncode != 1:
            sys.exit("Git ignores these planned files. Add an exception to .gitignore:\n" + asked.stdout if asked.stdout else "git check-ignore failed")
        for name in changed:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(self.files[name])
        return changed


def open_packages(plan):
    """Packages that are neither merged nor wait for a decision, directly or through another package."""
    packages = plan["packages"]
    stopped = {k for k, p in packages.items() if p["status"] == "hold"}
    while True:
        more = {k for k, p in packages.items() if k not in stopped and p["status"] != "done" and set(p["needs"]) & stopped}
        if not more:
            break
        stopped |= more
    return {k: p for k, p in sorted(packages.items()) if p["status"] != "done" and k not in stopped | WAVE_2}


# Modules

def parent_of(tree, name):
    """The file that declares the module in the file `name`."""
    folder = pathlib.PurePosixPath(name).parent
    if folder.name == "src":
        return next(str(folder / n) for n in ("lib.rs", "main.rs") if tree.has(str(folder / n)))
    return next((n for n in (f"{folder}/mod.rs",) if tree.has(n)), f"{folder}.rs")


def formatted(name, text):
    done = subprocess.run(["rustfmt", "--edition", "2021"], input=text, text=True, stdout=subprocess.PIPE)
    if done.returncode:
        sys.exit(f"{name}: rustfmt refused:\n{text}")
    return done.stdout


def declare(tree, name, public=False):
    """Add the `mod` line of the file `name` to the head of its parent, in alphabetical order."""
    parent, module = parent_of(tree, name), pathlib.PurePosixPath(name).stem
    lines = tree.read(parent).split("\n")
    found = [(i, m[1]) for i, line in enumerate(lines) if (m := MOD.match(line))]
    if module in (known for _, known in found):
        return
    new = [f"{'pub ' if public else ''}mod {module};"]
    if module == "tests" or module.endswith("_tests"):
        new.insert(0, "#[cfg(test)]")
    head = next((i for i, line in enumerate(lines) if ITEM.match(line)), len(lines))
    found = [(i, known) for i, known in found if i < head and lines[i].endswith(";")]
    at = next((i for i, known in found if known > module), None)
    if at is not None:
        while at and lines[at - 1].startswith(("#[", "//")) and not lines[at - 1].startswith("//!"):
            at -= 1
    elif found:
        at = found[-1][0] + 1
    else:
        at = 0
        while at < len(lines) and lines[at].startswith(("//!", "#![")):
            at += 1
        if at:
            new.insert(0, "")
        while at < len(lines) and not lines[at]:
            del lines[at]
        if at < len(lines):
            new.append("")
    lines[at:at] = new
    tree.write(parent, "\n".join(lines).rstrip("\n") + "\n")


def plan_module(tree, name, doc):
    if tree.has(name.removesuffix(".rs") + "/mod.rs"):
        return
    if not tree.has(parent_of(tree, name)):
        plan_module(tree, parent_of(tree, name), "Parent of planned modules.")
    if not tree.has(name):
        tree.write(name, f"//! {doc}\n")
    declare(tree, name)


def sources(packages, *fields):
    """Each source module that the packages name in these fields, with the names of the packages."""
    found = {}
    for package, entry in packages.items():
        for name in dict.fromkeys(name for field in fields for name in entry.get(field, [])):
            if re.fullmatch(r"crates/[^/]+/src/[^*]+\.rs", name):
                found.setdefault(name, []).append(package)
    return found


def modules(tree, packages):
    owners = sources(packages, "new_files")
    for name in sorted(owners):  # a parent sorts before its children: "a.rs" < "a/b.rs"
        plan_module(tree, name, f"Planned for the package `{owners[name][0]}`.")


# Gates and the release

GATES = f"{CORE}/world/gates.rs"
GATES_DOC = """//! The rule wave of every package of the port. A rule that changes a game asks
//! `world.in_wave(gates::ITS_PACKAGE)`, so its author needs no number.
//!
//! A package that no release has yet stands at [`OPEN`]. A release writes the
//! number of its wave for the packages in it and raises [`OPEN`] for the rest.
//! Only the release does that. A number that was released never changes.
//!
//! One line for each package, because Git keeps the lines of both branches in
//! this file. The comment names its items in `todo.md`.

/// The wave that the next release opens.
"""


def gate_name(package):
    return package.upper().replace("-", "_")


def gates(tree, packages):
    """Add the missing gates and return the packages that got one."""
    text = tree.read(GATES) if tree.has(GATES) else f"{GATES_DOC}pub const OPEN: u16 = {WAVE};\n\n"
    head, rows = [], []
    for line in text.splitlines():
        (rows if re.match(r"pub const (?!OPEN:)", line) else head).append(line)
    known = {re.match(r"pub const (\w+)", row)[1] for row in rows}
    for package, entry in packages.items():
        if gate_name(package) not in known:
            items = ", ".join(sorted({item.split(":")[0] for item in entry["items"]}))
            rows.append(f"pub const {gate_name(package)}: u16 = OPEN; // {items or 'shared code'}")
    if len(rows) > len(known):  # Leave the order alone when nothing is new.
        tree.write(GATES, "\n".join(head).rstrip("\n") + "\n\n" + "\n".join(sorted(rows)) + "\n")
    declare(tree, GATES, public=True)
    return {package: entry for package, entry in packages.items() if gate_name(package) not in known}


RULES = f"{CORE}/world/rules.rs"
OPEN_OLD = """//! To open a wave, set the workspace version in `Cargo.toml` and
//! `Cargo.lock` and append one row to [`RELEASES`]. Nothing else changes: new
//! campaigns, new imports and new checkpoints read the last row. A release
//! that adds no rules repeats the number of the row above it.
//!
//! A rule of wave 3 asks `world.in_wave(3)`, or `save.in_wave(3)` while a BN
//! save is imported. State that only such a rule needs starts empty and stays
//! out of the snapshot while it is empty, so older worlds save as before.
"""
OPEN_NEW = """//! To open a wave, set the workspace version in `Cargo.toml` and
//! `Cargo.lock`, append one row to [`RELEASES`] and raise `OPEN` in
//! `gates.rs`. Nothing else changes: new campaigns, new imports and new
//! checkpoints read the last row. A release that adds no rules repeats the
//! number of the row above it.
//!
//! From wave 3 on a rule never names a number. `gates.rs` has a constant for
//! each package, and the rule asks `world.in_wave(gates::ITS_PACKAGE)`, or
//! `save.in_wave(gates::ITS_PACKAGE)` while a BN save is imported. State that
//! only such a rule needs starts empty and stays out of the snapshot while it
//! is empty, so older worlds save as before.
"""
GATE_TEST = """    /// A gate above the last wave would ask for rules that no game can have,
    /// and one that waits for the next release has to follow `OPEN`. Read the
    /// list as text, as constants cannot be counted. This also finds an entry
    /// that is not on one line, which Git could not merge.
    #[test]
    fn no_gate_is_above_the_open_wave() {
        assert_eq!(gates::OPEN, Wave::CURRENT.0);
        let lines = include_str!("gates.rs").lines();
        for line in lines.filter(|line| line.contains("const ")) {
            let row = line.strip_prefix("pub const ").unwrap();
            let (name, wave) = row.split_once(": u16 = ").unwrap();
            let (wave, _) = wave.split_once(';').unwrap();
            let open = wave == "OPEN" || wave.parse::<u16>().unwrap() <= gates::OPEN;
            assert!(open, "{name} asks for wave {wave}");
        }
    }

"""


CRAFT_TEST = "crates/crt-core/tests/bn_world/mounts/companions/craft_parts.rs"
OLD_RULES = f'w.enable_wave(Wave::of_release("{BEFORE}").unwrap()).unwrap();'


def release(tree):
    if f'"{RELEASE}"' in tree.read(RULES):
        return
    text = tree.read(RULES)
    table = re.search(r"^const RELEASES: &\[\(&str, u16\)\] = &\[(.*?)\];\n", text, re.M | re.S)
    rows = re.findall(r'\("[\d.]+", \d+\)', table[1]) if table else []
    if not rows or rows[-1] != f'("{BEFORE}", {WAVE - 1})':
        sys.exit(f"{RULES}: the last release is not {BEFORE} with wave {WAVE - 1}")
    rows.append(f'("{RELEASE}", {WAVE})')
    tree.write(RULES, text.replace(table[0], "const RELEASES: &[(&str, u16)] = &[\n" + "".join(f"    {r},\n" for r in rows) + "];\n"))
    tree.swap(RULES, OPEN_OLD, OPEN_NEW)
    tree.swap(RULES, "mod tests {\n    use super::*;\n", "mod tests {\n    use super::super::gates;\n    use super::*;\n")
    tree.swap(RULES, "    /// The number is all that a save holds.", GATE_TEST + "    /// The number is all that a save holds.")
    tree.swap("Cargo.toml", f'[workspace.package]\nversion = "{BEFORE}"\n', f'[workspace.package]\nversion = "{RELEASE}"\n')
    # This test gives a world the rules of the import that it came from, which are those of the newest release.
    if OLD_RULES in tree.read(CRAFT_TEST):
        tree.swap(CRAFT_TEST, OLD_RULES, "w.enable_wave(Wave::CURRENT).unwrap();")
    for crate in ("cataclysm-rusty-twilight", "crt-core"):
        tree.swap("Cargo.lock", f'name = "{crate}"\nversion = "{BEFORE}"\n', f'name = "{crate}"\nversion = "{RELEASE}"\n')


# Lists with one entry on each line

def leaves(path):
    """Split "a::{b, c::{self, D}}" into a::b, a::c and a::c::D."""
    path = " ".join(path.split())
    if "{" not in path:
        return [path.removesuffix("::self")]
    head, body = path[:path.index("{")], path[path.index("{") + 1:path.rindex("}")]
    parts, depth, start = [], 0, 0
    for i, c in enumerate(body + ","):
        depth += (c == "{") - (c == "}")
        if c == "," and not depth:
            parts.append(body[start:i])
            start = i + 1
    return [head.removesuffix("::") + leaf[4:] if re.match(r"self( as |$)", leaf) else head + leaf for part in parts if part.strip() for leaf in leaves(part)]


def seen_from_child(path, module, declared):
    """The path of a module as its child `exports` writes it, or None when it may start with another crate or an item."""
    first = re.split("::| as ", path)[0]
    if first == "crate" or path.startswith("::"):
        return path
    if first == "self":
        return module + path[4:]
    return f"{module}::{path}" if first == "super" or first in declared else None


def exports(tree, module, target, start, doc):
    """Move the plain `pub use` items of `module` to `target`. One with an attribute, a comment or an unknown start stays."""
    moved, declared = [], {m[1] for m in map(MOD.match, tree.read(module).split("\n")) if m}

    def take(match):
        paths = [] if match[1] or "//" in match[2] else [seen_from_child(leaf, start, declared) for leaf in leaves(match[2])]
        if not paths or None in paths:
            return match[0]
        moved.extend(paths)
        return ""

    text = re.sub(r"^((?:(?:#\[|//).*\n)*)pub use ((?!exports::)[^;]+);\n", take, tree.read(module), flags=re.M)
    tree.write(module, re.sub(r"\n{3,}", "\n\n", text) if moved else text)
    if module == f"{CORE}/lib.rs":
        moved.append("crate::world::gates")
    old = tree.read(target) if tree.has(target) else doc
    rows = old.splitlines()
    rows += [row for leaf in dict.fromkeys(moved) if (row := f"pub use {leaf};") not in rows]
    if rows != old.splitlines():
        tree.write(target, formatted(target, "\n".join(rows) + "\n"))
    declare(tree, target)
    if "\npub use exports::*;\n" not in tree.read(module):
        lines = tree.read(module).split("\n")
        at = max(i for i, line in enumerate(lines) if MOD.match(line) and line.endswith(";")) + 1
        lines[at:at] = ["", "pub use exports::*;"]
        tree.write(module, "\n".join(lines))


EXPORTS = {
    f"{CORE}/exports.rs": (f"{CORE}/lib.rs", "crate", "What other crates see at the top of this one, one item on each line."),
    f"{CORE}/world/exports.rs": (f"{CORE}/world.rs", "super", "What the rest of the crate sees at the top of `world`, one item on each line."),
}
MERGED = "//! Git keeps the lines of both branches in this file."

JOINED = """
/// `list` and then `more`. Entries that only tests have stay out of the files
/// that list the others.
#[cfg(test)]
const fn joined<T: Copy, const N: usize>(list: &[T], more: &[T]) -> [T; N] {
    assert!(list.len() + more.len() == N);
    let mut all = [more[0]; N];
    let mut i = 0;
    while i < N {
        all[i] = if i < list.len() {
            list[i]
        } else {
            more[i - list.len()]
        };
        i += 1;
    }
    all
}
"""
# file of the list: (file that has it now, its name, visibility there and in the new file, type, doc, old and new words there)
LISTS = {
    f"{CLIENT}/controls/panel_list.rs": (
        f"{CLIENT}/controls.rs", "PANELS", "pub(crate) ", "pub(crate) ", "&PanelDef",
        "Every list that the shared list screen can show.",
        "its `mod` line above and one entry here.", "its `mod` line above and one line in `panel_list.rs`."),
    f"{CLIENT}/controls/vehicles/device_list.rs": (
        f"{CLIENT}/controls/vehicles.rs", "DEVICES", "", "pub(super) ", "&Device",
        "Every device of a vehicle that has a row in the list of devices.",
        "in its own module and adds it here.", "in its own module and one line in `device_list.rs`."),
    f"{CLIENT}/controls/mobility/companions/action_list.rs": (
        f"{CLIENT}/controls/mobility/companions.rs", "ACTIONS", "pub(super) ", "pub(in crate::controls::mobility) ", "&AnimalAction",
        "Every action of the list of animals and robots, in the order of BN's menus.",
        "`mod` line above and one entry here. See", "`mod` line above and one line in `action_list.rs`. See"),
}


def client_list(tree, target, spec):
    """Move a table of the client to its own file. The entries of tests need an attribute, so they stay."""
    module, name, here, there, kind, doc, old, new = spec
    if tree.has(target):
        return declare(tree, target)
    folder = pathlib.PurePosixPath(target).stem
    text = tree.read(module)
    table = re.search(rf"^{re.escape(here)}const {name}: &\[{re.escape(kind)}\] = &\[\n(.*?)^\];\n", text, re.M | re.S)
    if not table:
        sys.exit(f"{module}: the table {name} has another form")
    rows, tested, lines = [], [], iter(table[1].splitlines())
    for line in map(str.strip, lines):
        if line == "#[cfg(test)]":
            tested.append(next(lines).strip().rstrip(","))
        elif re.fullmatch(r"&[\w:]+,", line):
            rows.append(line)
        else:
            sys.exit(f"{module}: {name} has an entry that is not a plain name: {line}")
    # Without the comment rustfmt would write a short list on one line.
    tree.write(target, "\n".join([f"//! {doc}", MERGED, "", "use super::*;", "",
                                  f"{there}const {name}: &[{kind}] = &[", "    // One entry on each line.", *(f"    {r}" for r in rows), "];", ""]))
    again = "\n".join([
        "#[cfg(not(test))]", f"{here}use {folder}::{name};", "/// The same, and then the entries that only tests have.", "#[cfg(test)]",
        f"{here}const {name}: &[{kind}] = &joined::<_, {{ {folder}::{name}.len() + {len(tested)} }}>(", f"    {folder}::{name},",
        f"    &[{', '.join(tested)}],", ");", ""])
    if module != f"{CLIENT}/controls.rs":
        again = again.replace("&joined::", "&crate::controls::joined::")
    tree.write(module, text.replace(table[0], formatted(module, again) + (JOINED if module == f"{CLIENT}/controls.rs" else "")))
    tree.swap(module, old, new)
    declare(tree, target)


def attributes(tree, names):
    text = tree.read(".gitattributes")
    new = [row for name in names if (row := f"{name} merge=union") not in text.splitlines()]
    if new:
        text = text.rstrip("\n") + "\n\n# Lists of the port with one entry on each line and nothing else. Never add a file with logic.\n" + "\n".join(new) + "\n"
        tree.write(".gitattributes", text)


def main():
    if len(sys.argv) not in (2, 3) or sys.argv[1].startswith("-"):
        sys.exit(__doc__)
    tree = Tree(pathlib.Path(sys.argv[1]).resolve())
    if not tree.has(RULES):
        sys.exit(f"{tree.root} is not a checkout of CRT")
    default = lambda: pathlib.Path(json.loads((HERE / "packages.json").read_text())["policy"]["root"]) / "wide/packages.wide.json"
    packages = open_packages(json.loads(pathlib.Path(sys.argv[2] if len(sys.argv) == 3 else default()).read_text()))
    new = gates(tree, packages)
    release(tree)
    for target, (module, start, doc) in EXPORTS.items():
        exports(tree, module, target, start, f"//! {doc}\n{MERGED}\n\n")
    for target, spec in LISTS.items():
        client_list(tree, target, spec)
    modules(tree, new)
    attributes(tree, [GATES, *EXPORTS, *LISTS])
    changed = tree.save([name for entry in packages.values() for name in entry["new_files"]])
    for name, users in sorted(sources(packages, "new_files", "seam_files", "exclusive_files").items()):
        if not tree.has(name) and not tree.has(name.removesuffix(".rs") + "/mod.rs"):
            print(f"absent: {name}, named by {', '.join(users)}")
    print(f"{len(packages)} open packages, {len(changed)} files written")


if __name__ == "__main__":
    main()
