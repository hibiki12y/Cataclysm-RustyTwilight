//! Exercise the public CLI with real files in a separate directory per test.

use super::{fs, Sandbox, SAVE};

const AUTO: &str = "automatic save.json";
const BAK: &str = "automatic save.json.bak";

/// Replay writes its final state to both opted-in destinations. A second
/// save rotates each previous primary, even when the paths contain spaces.
#[test]
fn independent_manual_and_automatic_slots_keep_the_last_distinct_state() {
    let crt = Sandbox::new("furniture_and_terrain");
    let first = crt.replay(&["--save", SAVE, "--autosave", AUTO, "--replay", "d"]);
    let original = fs::read(crt.dir.join(AUTO)).unwrap();
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
    assert!(!crt.dir.join(BAK).exists());
    let second = crt.replay(&[
        "--load",
        SAVE,
        "--save",
        SAVE,
        "--autosave",
        AUTO,
        "--replay",
        "d",
    ]);
    assert_ne!(first, second);
    for path in [BAK, "mission slot.json.bak"] {
        assert_eq!(fs::read(crt.dir.join(path)).unwrap(), original);
        assert_eq!(crt.replay(&["--load", path, "--replay", ""]), first);
    }
    assert_eq!(
        crt.replay(&[
            "--load",
            AUTO,
            "--save",
            AUTO,
            "--autosave",
            AUTO,
            "--replay",
            ""
        ]),
        second
    );
    assert_eq!(fs::read(crt.dir.join(BAK)).unwrap(), original);
    let middle = fs::read(crt.dir.join(AUTO)).unwrap();
    crt.success(&["--load", AUTO, "--autosave", AUTO, "--replay", "d"]);
    assert_eq!(fs::read(crt.dir.join(BAK)).unwrap(), middle);
    assert_ne!(fs::read(crt.dir.join(AUTO)).unwrap(), middle);
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), middle);
    assert_eq!(fs::read_dir(&crt.dir).unwrap().count(), 4);
}

/// Damage the primary and then remove it. Both cases must identify the
/// recovery source, leave the backup intact and preserve all existing bytes.
#[test]
fn a_missing_or_corrupt_primary_loads_its_valid_backup_read_only() {
    let crt = Sandbox::new("furniture_and_terrain");
    let initial = crt.replay(&["--autosave", AUTO, "--replay", "d"]);
    let primary = crt.dir.join(AUTO);
    let backup = crt.dir.join(BAK);
    let before = fs::read(&primary).unwrap();
    crt.success(&["--autosave", AUTO, "--replay", "dd"]);
    let second = fs::read(&primary).unwrap();
    let mut changed: serde_json::Value = serde_json::from_slice(&second).unwrap();
    changed["checksum"] = (changed["checksum"].as_u64().unwrap() ^ 1).into();
    let edited = serde_json::to_vec(&changed).unwrap();
    for damage in [
        Some(&second[..second.len() / 2]),
        Some(edited.as_slice()),
        None,
    ] {
        if let Some(bytes) = damage {
            fs::write(&primary, bytes).unwrap();
        } else {
            fs::remove_file(&primary).unwrap();
        }
        let result = crt.run(&["--load", AUTO, "--replay", "", "--save", SAVE]);
        assert!(result.status.success(), "{result:?}");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap(),
            initial
        );
        let warning = String::from_utf8_lossy(&result.stderr);
        assert!(
            warning.contains("Recovered from backup") && warning.contains(BAK),
            "{warning}"
        );
        assert_eq!(fs::read(&primary).ok().as_deref(), damage);
        assert_eq!(fs::read(&backup).unwrap(), before);
        if damage.is_some() {
            for flag in ["--save", "--autosave"] {
                crt.reject(&["--load", AUTO, flag, AUTO, "--replay", "d"]);
                assert_eq!(fs::read(&primary).ok().as_deref(), damage);
                assert_eq!(fs::read(&backup).unwrap(), before);
            }
        }
    }
    fs::write(&primary, b"truncated").unwrap();
    fs::write(&backup, b"also truncated").unwrap();
    let failed = crt.run(&["--load", AUTO, "--replay", ""]);
    assert!(!failed.status.success() && failed.stdout.is_empty());
    let diagnostic = String::from_utf8_lossy(&failed.stderr);
    assert!(
        diagnostic.contains(AUTO)
            && diagnostic.contains(BAK)
            && diagnostic.contains("invalid CRT save file"),
        "{diagnostic}"
    );
}

/// A newer application might have written the primary. Loading an older
/// backup implicitly could let a subsequent save destroy that progress.
#[test]
fn unsupported_revisions_do_not_fall_back_to_older_backups() {
    let crt = Sandbox::new("furniture_and_terrain");
    let _ = crt.replay(&["--replay", "", "--save", AUTO]);
    let primary = crt.dir.join(AUTO);
    let backup = crt.dir.join(BAK);
    let before = fs::read(&primary).unwrap();
    fs::write(&backup, &before).unwrap();
    let mut newer: serde_json::Value = serde_json::from_slice(&before).unwrap();
    newer["game"]["version"] = "99.0.0".into();
    newer["game"]["new_field"] = true.into();
    for format in ["crt-save-v1", "crt-save-v2"] {
        newer["game"]["format"] = format.into();
        let bytes = serde_json::to_vec(&newer).unwrap();
        fs::write(&primary, &bytes).unwrap();
        let result = crt.run(&["--load", AUTO, "--replay", ""]);
        assert!(!result.status.success() && result.stdout.is_empty());
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(message.contains("99.0.0"), "{message}");
        assert!(!message.contains("Recovered"), "{message}");
        assert_eq!(fs::read(&primary).unwrap(), bytes);
        assert_eq!(fs::read(&backup).unwrap(), before);
    }
}

/// The previous checkpoint is a recovery destination too. A foreign file
/// or directory there must block both writes before either slot changes.
#[test]
fn invalid_targets_and_backup_aliases_do_not_replace_files() {
    let crt = Sandbox::new("furniture_and_terrain");
    let _ = crt.replay(&["--replay", "", "--autosave", AUTO]);
    let primary = crt.dir.join(AUTO);
    let backup = crt.dir.join(BAK);
    let before = fs::read(&primary).unwrap();
    for args in [
        &["--autosave", AUTO, "--save", BAK][..],
        &["--autosave", BAK, "--save", AUTO],
        &["--load", AUTO, "--autosave", BAK],
        &["--autosave", AUTO, "--replay", "w?"],
        &["--autosave", AUTO, "--autosave", SAVE],
        &["--autosave", "missing/slot.json"],
        &["--autosave", "."],
        &["--autosave"],
        &["--autosave", AUTO, "--demo"],
        &["--route", "--autosave", AUTO],
    ] {
        crt.reject(args);
        assert_eq!(fs::read(&primary).unwrap(), before);
        assert!(!backup.exists());
    }
    fs::write(&backup, b"foreign backup").unwrap();
    for mode in ["--autosave", "--save"] {
        crt.reject(&[mode, AUTO, "--replay", "d"]);
        assert_eq!(fs::read(&primary).unwrap(), before);
        assert_eq!(fs::read(&backup).unwrap(), b"foreign backup");
    }
    fs::remove_file(&backup).unwrap();
    fs::create_dir(&backup).unwrap();
    crt.reject(&["--autosave", AUTO, "--replay", "d"]);
    assert_eq!(fs::read(&primary).unwrap(), before);
    assert!(backup.is_dir());
    assert_eq!(fs::read_dir(&crt.dir).unwrap().count(), 2);
}

/// Canonicalize the destination before checking the catalog. An invalid
/// autosave must leave the companion --save path untouched, even on replay.
#[test]
fn autosave_cannot_pollute_the_data_root_or_redirect_to_a_backup() {
    let crt = Sandbox::with_local_tiles();
    fs::create_dir(crt.data.join("nested")).unwrap();
    for path in ["tiles/nested/file.json", "tiles/nested/../file.jsonc"] {
        crt.reject(&["--autosave", path, "--save", SAVE, "--replay", "d"]);
        assert!(!crt.dir.join(path).exists());
        assert!(!crt.dir.join(SAVE).exists());
    }
    crt.reject(&[
        "--save",
        AUTO,
        "--autosave",
        "tiles/../automatic save.json.bak",
    ]);
    assert!(!crt.dir.join(AUTO).exists());
}

/// Never follow a symlink on ordinary load, backup recovery or rotation.
/// A redirected save must leave both the link and its target unchanged.
#[cfg(unix)]
#[test]
fn symlinks_are_rejected_on_both_sides_of_backup_rotation() {
    use std::os::unix::fs::symlink;
    let crt = Sandbox::new("furniture_and_terrain");
    let _ = crt.replay(&["--replay", "", "--save", SAVE]);
    let original = fs::read(crt.dir.join(SAVE)).unwrap();
    let primary = crt.dir.join(AUTO);
    let backup = crt.dir.join(BAK);
    symlink(SAVE, &primary).unwrap();
    fs::write(&backup, &original).unwrap();
    crt.reject(&["--load", AUTO]);
    crt.reject(&["--autosave", AUTO]);
    assert!(primary.is_symlink());
    fs::remove_file(&primary).unwrap();
    fs::remove_file(&backup).unwrap();
    symlink(SAVE, &backup).unwrap();
    crt.reject(&["--load", AUTO]);
    fs::write(&primary, &original).unwrap();
    crt.reject(&["--save", AUTO, "--replay", "d"]);
    assert!(backup.is_symlink());
    assert_eq!(fs::read(&primary).unwrap(), original);
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
}
