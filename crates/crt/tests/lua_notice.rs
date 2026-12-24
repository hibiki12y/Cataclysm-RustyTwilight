#![cfg(feature = "lua")]
//! The command line names the Lua hooks that a mod registers and CRT does not
//! call yet.
use std::{fs, path::Path, process::Command};

/// A mods directory with its own core must lie beside the BN data it names.
fn copy(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A mod with such a hook must start, and the player must learn that part of
/// it does nothing. Run a new mission and a resumed one in both languages
/// with a small mod, and read standard error.
#[test]
fn waiting_hooks_are_named_on_the_command_line() {
    let dir = std::env::temp_dir().join(format!("crt-lua-notice-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for id in ["bn", "later"] {
        fs::create_dir_all(dir.join("mods").join(id)).unwrap();
    }
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        &dir.join("json"),
    );
    fs::write(
        dir.join("mods/bn/modinfo.json"),
        r#"[{"type":"MOD_INFO","id":"bn","name":"bn","core":true,"path":"../../json"}]"#,
    )
    .unwrap();
    fs::write(
        dir.join("mods/later/modinfo.json"),
        r#"[{"type":"MOD_INFO","id":"later","name":"later","dependencies":["bn"],
             "lua_api_version":2}]"#,
    )
    .unwrap();
    fs::write(
        dir.join("mods/later/main.lua"),
        "game.add_hook('on_make_mapgen_factory_list', function() end)",
    )
    .unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_crt"))
            .current_dir(&dir)
            .args(["--data-dir", "json", "--mods-dir", "mods"])
            .args(["--lua-mods", "later", "--replay", ""])
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8(out.stderr).unwrap();
        assert!(out.status.success(), "{text}");
        text.lines().map(str::to_owned).collect::<Vec<_>>()
    };
    let names = "on_make_mapgen_factory_list";
    // Only a mission without campaign rules still has a hook that waits.
    let said = run(&["--survival", "--mods", "later", "--save", "save.json"]);
    assert_eq!(said, ["아직 부르지 않는 Lua 훅:", "later:", names]);
    let resumed = run(&["--lang", "en", "--load", "save.json"]);
    assert_eq!(resumed, ["Lua hooks not called yet:", "later:", names]);
    fs::remove_dir_all(&dir).unwrap();
}
