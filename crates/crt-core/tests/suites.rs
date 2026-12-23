//! The files of tests/ are modules of a few executables, tests/suites/THEME.rs.
//! Cargo does not look for test files here (autotests = false), so this file does.

use std::{fs, path::Path};

/// The names and contents of the Rust files directly in `dir`, without `.rs`.
fn rust_files(dir: &Path) -> Vec<(String, String)> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .map(|path| {
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            (name, fs::read_to_string(path).unwrap())
        })
        .collect();
    files.sort();
    files
}

/// A file that no suite lists is never compiled, and its tests seem to pass.
/// Look for every file of tests/ in the suites and in Cargo.toml, and for
/// every suite in Cargo.toml. Each must be there exactly once. A suite must not
/// have the name of a file, because `--test NAME` would then be ambiguous.
#[test]
fn every_test_file_belongs_to_one_suite() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let suites = rust_files(&root.join("tests/suites"));
    let has_line = |text: &str, line: &str| text.lines().any(|it| it.trim() == line);
    let mut wrong = Vec::new();
    for (name, _) in &suites {
        if !has_line(&manifest, &format!("path = \"tests/suites/{name}.rs\"")) {
            wrong.push(format!(
                "tests/suites/{name}.rs never runs. Add a [[test]] entry with its name and path to crates/crt-core/Cargo.toml."
            ));
        }
    }
    for (name, _) in rust_files(&root.join("tests")) {
        if suites.iter().any(|(suite, _)| *suite == name) {
            wrong.push(format!(
                "tests/{name}.rs has the name of a suite. Rename one of them."
            ));
        }
        let path = format!("#[path = \"../{name}.rs\"]");
        let mut homes: Vec<_> = suites
            .iter()
            .flat_map(|(suite, text)| {
                let count = text.lines().filter(|line| line.trim() == path).count();
                vec![format!("tests/suites/{suite}.rs"); count]
            })
            .collect();
        if has_line(&manifest, &format!("path = \"tests/{name}.rs\"")) {
            homes.push("Cargo.toml".to_owned());
        }
        match homes.len() {
            0 => wrong.push(format!(
                "tests/{name}.rs never runs. Add these two lines to the file in crates/crt-core/tests/suites/ whose first comment fits:\n{path}\nmod {name};"
            )),
            1 => {}
            _ => wrong.push(format!(
                "tests/{name}.rs runs more than once. Keep one of its entries in {}.",
                homes.join(", ")
            )),
        }
    }
    assert!(wrong.is_empty(), "\n{}\n", wrong.join("\n"));
}
