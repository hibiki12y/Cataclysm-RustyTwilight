//! Drive the live autosave path using the same keys as the terminal.

use super::*;
use crate::mission::Start;
use crt_core::Survivor;

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-live-save-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn press(game: &mut Session, auto: &mut Autosave, keys: &str) -> Result<()> {
    for key in keys.chars() {
        game.key(key)?;
        auto.after_input(game)?;
    }
    Ok(())
}

/// Simulate a second writer during the save. Neither a changed primary nor
/// a newly created backup may be replaced, and no temporary file may leak.
#[test]
fn a_concurrent_writer_keeps_its_file() {
    let tmp = Sandbox::new();
    let target = tmp.0.join("save");
    for previous in [None, Some(b"before".as_slice())] {
        if let Some(old) = previous {
            fs::write(&target, old).unwrap();
        }
        let pending = Pending::write(&target, b"ours").unwrap();
        fs::write(&target, b"theirs").unwrap();
        assert!(pending.publish(&target, previous).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"theirs");
        assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 1);
    }
}

/// Start the timer partway through play as on load. Paused maps and a
/// manual save must not change the deadline. Failed writes remain due.
#[test]
fn autosave_counts_play_time_from_load_and_restart_and_retries_failures() {
    let tmp = Sandbox::new();
    let path = tmp.0.join("auto");
    let backup = tmp.0.join("auto.bak");
    let data = crate::tests::catalog();
    let manual = Slot {
        path: &tmp.0.join("manual"),
        data_dir: &tmp.0,
        data,
    };
    let mut game = Session::new(
        Start {
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, None)
        .unwrap(),
    );
    game.replay("555").unwrap();
    let mut auto = Autosave::new(&manual, Some(&path), None, &game).unwrap();
    press(&mut game, &mut auto, &"5mm".repeat(59)).unwrap();
    manual.save(&game).unwrap();
    assert!(!path.exists());
    fs::write(&backup, b"unrelated").unwrap();
    assert!(press(&mut game, &mut auto, "5").is_err());
    assert!(!path.exists());
    assert_eq!(fs::read(&backup).unwrap(), b"unrelated");
    fs::remove_file(&backup).unwrap();
    press(&mut game, &mut auto, "5").unwrap();
    let first = fs::read(&path).unwrap();
    assert_eq!(first, encode(data, &game).unwrap());
    assert!(!backup.exists());
    press(&mut game, &mut auto, "r").unwrap();
    press(&mut game, &mut auto, &"5".repeat(59)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), first);
    press(&mut game, &mut auto, "5").unwrap();
    assert_eq!(fs::read(&backup).unwrap(), first);
    assert_eq!(fs::read(&path).unwrap(), encode(data, &game).unwrap());
}

/// Crossing in either direction writes immediately. A rejected crossing
/// cannot rotate the most recent successful save into the backup.
#[test]
fn entering_and_leaving_the_cave_save_at_the_gate() {
    let tmp = Sandbox::new();
    let path = tmp.0.join("auto");
    let backup = tmp.0.join("auto.bak");
    let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (data, maps) = crate::client::tests::checkout();
    let manual = Slot {
        path: &tmp.0.join("manual"),
        data_dir: &data_dir,
        data,
    };
    let mut game = Session::new(
        Start {
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            sector: Some("cave"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    let mut auto = Autosave::new(&manual, Some(&path), None, &game).unwrap();
    press(&mut game, &mut auto, ">").unwrap();
    let cave = fs::read(&path).unwrap();
    assert_eq!(cave, encode(data, &game).unwrap());
    press(&mut game, &mut auto, "s").unwrap();
    assert!(press(&mut game, &mut auto, "<").is_err());
    assert!(!backup.exists());
    assert_eq!(fs::read(&path).unwrap(), cave);
    press(&mut game, &mut auto, "w<").unwrap();
    assert_eq!(fs::read(&backup).unwrap(), cave);
    assert_eq!(fs::read(&path).unwrap(), encode(data, &game).unwrap());
    assert!(!manual.path.exists());
}

/// What: `Autosave` caches verified `(len, hash)` stamps across saves while
/// still refusing externally tampered primary or backup files (including
/// same-length edits).
/// Why: skipping redundant JSON parses must preserve overwrite protection.
/// How: perform two autosaves so both primary and backup are stamped, verify
/// cache hits match, then overwrite each with a same-length corrupted file and
/// confirm `save` refuses without replacing it.
#[test]
fn autosave_stamp_cache_still_rejects_external_tampering() {
    let tmp = Sandbox::new();
    let path = tmp.0.join("auto");
    let backup = tmp.0.join("auto.bak");
    let data = crate::tests::catalog();
    let manual = Slot {
        path: &tmp.0.join("manual"),
        data_dir: &tmp.0,
        data,
    };
    let mut game = Session::new(
        Start {
            seed: Some(7),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, None)
        .unwrap(),
    );
    let auto = Autosave::new(&manual, Some(&path), None, &game).unwrap();
    auto.save(&game).unwrap();
    let first = fs::read(&path).unwrap();
    game.replay("5").unwrap();
    auto.save(&game).unwrap();
    let second = fs::read(&path).unwrap();
    assert_eq!(fs::read(&backup).unwrap(), first);
    assert_eq!(second, encode(data, &game).unwrap());
    assert_eq!(
        auto.verified.lock().unwrap().get(&path).copied(),
        Some(Stamp::of(&second, Kind::Game))
    );
    assert_eq!(
        auto.verified.lock().unwrap().get(&backup).copied(),
        Some(Stamp::of(&first, Kind::Game))
    );

    // Same-length corruption of backup must miss the stamp cache and fail.
    let mut bad_bak = first.clone();
    bad_bak[0] = b'X';
    fs::write(&backup, &bad_bak).unwrap();
    game.replay("5").unwrap();
    assert!(auto.save(&game).is_err());
    assert_eq!(fs::read(&backup).unwrap(), bad_bak);
    fs::write(&backup, &first).unwrap();

    // Same-length corruption of primary must miss the stamp cache and fail.
    let mut bad_primary = second.clone();
    bad_primary[0] = b'X';
    fs::write(&path, &bad_primary).unwrap();
    assert!(auto.save(&game).is_err());
    assert_eq!(fs::read(&path).unwrap(), bad_primary);
}

/// A completed interval save must win on the next launch even if the clock
/// moved back or the player repeated an identical minute from slot one.
/// Exercise both writers and verify that a repeated save keeps its backup.
#[test]
fn periodic_autosave_resumes_after_clock_rollback_and_identical_turns() {
    let data = crate::tests::catalog();
    let start = || {
        Session::new(
            Start {
                seed: Some(42),
                survivor: Some(Survivor::new(data)),
                ..Default::default()
            }
            .build(data, None)
            .unwrap(),
        )
    };
    for background in [false, true] {
        let tmp = Sandbox::new();
        let path = tmp.0.join("auto");
        let backup = tmp.0.join("auto.bak");
        let manual = Slot {
            path: &tmp.0.join("manual"),
            data_dir: &tmp.0,
            data,
        };
        let mut game = start();
        let mut auto = Autosave::new(&manual, Some(&path), None, &game).unwrap();
        auto.save(&game).unwrap();
        let original = fs::read(&path).unwrap();
        let next = || {
            latest_save(Some(path.as_path()), Some(manual.path))
                .unwrap()
                .0
        };
        for repeat in [false, true] {
            if repeat {
                game = start();
                auto.reset_interval(&game);
            }
            auto.save_primary(&manual, &game).unwrap();
            if !repeat {
                OpenOptions::new()
                    .write(true)
                    .open(manual.path)
                    .unwrap()
                    .set_modified(SystemTime::now() + Duration::from_secs(300))
                    .unwrap();
            }
            assert_eq!(next(), manual.path);
            press(&mut game, &mut auto, &"5".repeat(59)).unwrap();
            assert_eq!(next(), manual.path);
            game.key('5').unwrap();
            if background {
                auto.save_background(&game).unwrap();
                auto.flush().unwrap();
            } else {
                auto.after_input(&game).unwrap();
            }
            assert_eq!(next(), path, "background={background}, repeat={repeat}");
            assert_eq!(fs::read(&path).unwrap(), encode(data, &game).unwrap());
            assert_eq!(fs::read(&backup).unwrap(), original);
            assert_eq!(fs::read(manual.path).unwrap(), original);
        }
    }
}

/// What: background autosave writes off the calling thread, rotates `.bak`,
/// and surfaces write failures via `flush()`. Why: `[SAFE-PARALLEL-5]` must
/// keep save integrity and error visibility identical to synchronous writes.
/// How: queue two `save_background` writes, flush, corrupt backup, queue a
/// third write, and verify `flush()` reports the failure without clobbering it.
#[test]
fn async_autosave_writes_rotates_and_flushes_errors() {
    let tmp = Sandbox::new();
    let path = tmp.0.join("auto");
    let backup = tmp.0.join("auto.bak");
    let data = crate::tests::catalog();
    let manual = Slot {
        path: &tmp.0.join("manual"),
        data_dir: &tmp.0,
        data,
    };
    let mut game = Session::new(
        Start {
            seed: Some(11),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, None)
        .unwrap(),
    );
    let auto = Autosave::new(&manual, Some(&path), None, &game).unwrap();
    auto.save_background(&game).unwrap();
    auto.flush().unwrap();
    let first = fs::read(&path).unwrap();
    assert_eq!(first, encode(data, &game).unwrap());

    game.replay("5").unwrap();
    auto.save_background(&game).unwrap();
    auto.flush().unwrap();
    let second = fs::read(&path).unwrap();
    assert_eq!(fs::read(&backup).unwrap(), first);
    assert_eq!(second, encode(data, &game).unwrap());

    let mut bad_bak = first;
    bad_bak[0] = b'X';
    fs::write(&backup, &bad_bak).unwrap();
    game.replay("5").unwrap();
    auto.save_background(&game).unwrap();
    assert!(auto.flush().is_err());
    assert_eq!(fs::read(&backup).unwrap(), bad_bak);
    assert_eq!(fs::read(&path).unwrap(), second);
}

/// What: a failed background autosave surfaces through `after_input()` and sets
/// `retry_needed` so the very next turn retries without waiting 60 turns.
/// Why: `[SAFE-PARALLEL-5]` must preserve `Reply::Unsaved` and retry overdue
/// saves. How: prime `auto` via `save_background`, corrupt `.bak`, queue a
/// background write, poll `after_input()` until it reports the error, repair
/// `.bak`, advance 1 turn, and confirm `after_input()` writes immediately.
#[test]
fn async_autosave_failure_surfaces_and_retries_via_after_input() {
    let tmp = Sandbox::new();
    let path = tmp.0.join("auto");
    let backup = tmp.0.join("auto.bak");
    let data = crate::tests::catalog();
    let manual = Slot {
        path: &tmp.0.join("manual"),
        data_dir: &tmp.0,
        data,
    };
    let mut game = Session::new(
        Start {
            seed: Some(13),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, None)
        .unwrap(),
    );
    let mut auto = Autosave::new(&manual, Some(&path), None, &game).unwrap();
    game.replay("5").unwrap();
    auto.save_background(&game).unwrap();
    auto.flush().unwrap();
    let first = fs::read(&path).unwrap();

    let mut bad_bak = first.clone();
    bad_bak[0] = b'X';
    fs::write(&backup, &bad_bak).unwrap();
    game.replay("5").unwrap();
    auto.save_background(&game).unwrap();

    let mut saw_err = false;
    for _ in 0..1000 {
        if auto.after_input(&game).is_err() {
            saw_err = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(saw_err, "background autosave failure was never surfaced");
    assert!(auto.retry_needed);
    assert_eq!(fs::read(&path).unwrap(), first);

    fs::remove_file(&backup).unwrap();
    game.replay("5").unwrap();
    auto.after_input(&game).unwrap();
    assert!(!auto.retry_needed);
    assert_eq!(fs::read(&path).unwrap(), encode(data, &game).unwrap());
}

/// What: an input does not wait for the background save before it, and the save
/// that was due then follows. Why: a busy disk took seconds to finish a save,
/// and a survivor who crossed a map border twice stood still for that time.
/// How: another thread holds the lock that a save needs, as a slow disk would,
/// while a second save falls due. Then it lets go and the next input saves.
#[test]
fn an_input_does_not_wait_for_a_slow_background_save() {
    let tmp = Sandbox::new();
    let path = tmp.0.join("auto");
    let data = crate::tests::catalog();
    let manual = Slot {
        path: &tmp.0.join("manual"),
        data_dir: &tmp.0,
        data,
    };
    let mut game = Session::new(
        Start {
            seed: Some(17),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, None)
        .unwrap(),
    );
    let mut auto = Autosave::new(&manual, Some(&path), None, &game).unwrap();
    let cache = std::sync::Arc::clone(&auto.verified);
    let (locked, is_locked) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let disk = std::thread::spawn(move || {
        let _guard = cache.lock().unwrap();
        locked.send(()).unwrap();
        // The limit lets a save that waits fail the test instead of hanging it.
        let _ = released.recv_timeout(Duration::from_secs(10));
    });
    is_locked.recv().unwrap();

    auto.save_background(&game).unwrap();
    game.replay(&"5".repeat(65)).unwrap();
    auto.after_input(&game).unwrap();
    assert!(!path.exists(), "the input waited for the disk");

    release.send(()).unwrap();
    disk.join().unwrap();
    let due = encode(data, &game).unwrap();
    let saved = (0..1000).any(|_| {
        std::thread::sleep(Duration::from_millis(1));
        auto.after_input(&game).unwrap();
        fs::read(&path).is_ok_and(|bytes| bytes == due)
    });
    assert!(saved, "the save that was due never came");
}

/// What: `Autosave::after_input` never overwrites a living `--autosave`
/// checkpoint after `mission.phase` becomes `Phase::Dead`, even when the
/// 60-turn interval is overdue.
/// Why: `MEDIUM-1` permadeath invariant — fatal turns must not clobber the
/// last living autosave checkpoint.
/// How: save a living baseline checkpoint, advance past 60 turns, mark
/// `phase = Phase::Dead`, call `after_input`, and verify primary and `.bak`
/// remain untouched.
#[test]
fn autosave_after_input_never_overwrites_living_checkpoint_after_death() {
    let tmp = Sandbox::new();
    let path = tmp.0.join("auto");
    let backup = tmp.0.join("auto.bak");
    let data = crate::tests::catalog();
    let manual = Slot {
        path: &tmp.0.join("manual"),
        data_dir: &tmp.0,
        data,
    };
    let mut game = Session::new(
        Start {
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, None)
        .unwrap(),
    );
    let mut auto = Autosave::new(&manual, Some(&path), None, &game).unwrap();
    game.replay("5").unwrap();
    auto.save(&game).unwrap();
    let living = fs::read(&path).unwrap();
    assert!(!backup.exists());

    // Advance past 60 turns so an autosave would otherwise be due immediately.
    game.replay(&"5".repeat(65)).unwrap();
    game.mission.phase = crate::mission::Phase::Dead;
    auto.after_input(&game).unwrap();
    assert_eq!(fs::read(&path).unwrap(), living);
    assert!(!backup.exists());
}

/// What: `Autosave::save_slot` shares the verified `(len, hash)` stamp cache
/// with manual saves while still rejecting external same-length tampering.
/// Why: `MEDIUM-4` avoids throwaway cache allocations and repeated full-file
/// JSON re-parsing on manual/disconnect saves.
/// How: save twice via `save_slot`, verify both manual and `.bak` stamps are
/// recorded in `auto.verified`, then tamper with `manual` and confirm refusal.
#[test]
fn autosave_save_slot_shares_verified_stamp_cache_and_detects_tampering() {
    let tmp = Sandbox::new();
    let manual_path = tmp.0.join("manual");
    let manual_bak = tmp.0.join("manual.bak");
    let data = crate::tests::catalog();
    let manual = Slot {
        path: &manual_path,
        data_dir: &tmp.0,
        data,
    };
    let mut game = Session::new(
        Start {
            seed: Some(19),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, None)
        .unwrap(),
    );
    let auto = Autosave::new(&manual, None, None, &game).unwrap();
    auto.save_slot(&manual, &game).unwrap();
    let first = fs::read(&manual_path).unwrap();
    game.replay("5").unwrap();
    auto.save_slot(&manual, &game).unwrap();
    let second = fs::read(&manual_path).unwrap();
    assert_eq!(fs::read(&manual_bak).unwrap(), first);
    assert_eq!(
        auto.verified.lock().unwrap().get(&manual_path).copied(),
        Some(Stamp::of(&second, Kind::Game))
    );
    assert_eq!(
        auto.verified.lock().unwrap().get(&manual_bak).copied(),
        Some(Stamp::of(&first, Kind::Game))
    );

    let mut bad = second.clone();
    bad[0] = b'X';
    fs::write(&manual_path, &bad).unwrap();
    game.replay("5").unwrap();
    assert!(auto.save_slot(&manual, &game).is_err());
    assert_eq!(fs::read(&manual_path).unwrap(), bad);
}

/// What: a failed save self-check or backup validation error never overwrites
/// the last valid checkpoint on disk and atomically quarantines the rejected
/// bytes plus recent command journal to `<save>.recovery.json`.
/// Why: save-guard must guarantee lossless recovery without corrupting live
/// checkpoints or growing unbounded sidecars.
/// How: save a valid checkpoint, run a `WriteJob` with a corrupted checksum,
/// assert the original file is unchanged and the sidecar matches; then corrupt
/// `.bak`, attempt a real save, and verify both files stay untouched while the
/// single sidecar updates atomically.
#[test]
fn rejected_save_keeps_original_and_writes_recovery_sidecar() {
    let tmp = Sandbox::new();
    let manual_path = tmp.0.join("manual");
    let backup_path = tmp.0.join("manual.bak");
    let recovery_path = tmp.0.join("manual.recovery.json");
    let data = crate::tests::catalog();
    let manual = Slot {
        path: &manual_path,
        data_dir: &tmp.0,
        data,
    };
    let mut game = Session::new(
        Start {
            seed: Some(23),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, None)
        .unwrap(),
    );
    manual.save(&game).unwrap();
    let original = fs::read(&manual_path).unwrap();
    assert!(!recovery_path.exists());

    game.replay("55").unwrap();
    let mut job = manual.prepare(&game, None, "manual").unwrap();
    let mut corrupted = job.bytes.clone();
    let tail = corrupted.len().saturating_sub(2);
    corrupted[tail] = if corrupted[tail] == b'1' { b'2' } else { b'1' };
    job.bytes = corrupted.clone();
    job.stamp = Stamp::of(&job.bytes, job.stamp.kind);

    let err = write_job(job, &mut BTreeMap::new()).unwrap_err();
    assert!(err.to_string().contains("self-check"), "{err:#}");
    assert_eq!(fs::read(&manual_path).unwrap(), original);
    assert!(!backup_path.exists());
    let rec: serde_json::Value =
        serde_json::from_slice(&fs::read(&recovery_path).unwrap()).unwrap();
    assert_eq!(rec["format"], quarantine::RECOVERY_FORMAT);
    assert_eq!(rec["reason"], "manual");
    assert_eq!(rec["snapshot_truncated"], false);
    assert_eq!(
        rec["snapshot"].as_str().unwrap().as_bytes(),
        corrupted.as_slice()
    );
    assert!(rec["recent_commands"].as_str().unwrap().contains("55"));

    // Corrupt `.bak`, attempt a real save, and verify both files stay intact
    // while the single sidecar is replaced with the valid rejected checkpoint.
    fs::write(&backup_path, b"not-a-save").unwrap();
    game.replay("5").unwrap();
    let expected_rejected = encode(data, &game).unwrap();
    let auto = Autosave::new(&manual, None, None, &game).unwrap();
    assert!(auto.save_slot(&manual, &game).is_err());
    assert_eq!(fs::read(&manual_path).unwrap(), original);
    assert_eq!(fs::read(&backup_path).unwrap(), b"not-a-save");
    let rec2: serde_json::Value =
        serde_json::from_slice(&fs::read(&recovery_path).unwrap()).unwrap();
    assert_eq!(rec2["reason"], "slot");
    assert_eq!(rec2["snapshot_truncated"], false);
    assert_eq!(
        rec2["snapshot"].as_str().unwrap().as_bytes(),
        expected_rejected.as_slice()
    );
    assert!(rec2["recent_commands"].as_str().unwrap().contains("555"));
    assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 3);
}

/// What: `Slot::latest_save` selects the newest nonempty valid save across
/// `--autosave` and all four manual slots derived from `--save`, applying
/// manual-over-auto and lower-slot tie-breaking while skipping empty or
/// invalid candidates.
/// Why: issue `#320` left Continue ignoring newer F3 slots without autosave.
/// How: write real encoded checkpoints with controlled mtimes, add an empty
/// and a corrupt newer file, and assert which path `Slot::latest_save` picks.
#[test]
fn slot_latest_save_picks_newest_valid_slot_with_tie_rules() {
    let tmp = Sandbox::new();
    let data = crate::tests::catalog();
    let auto = tmp.0.join("auto.json");
    let slot_paths = Slot::paths(&tmp.0.join("hero.json"));
    let [ref s1, ref s2, ref s3, ref s4] = slot_paths;

    let mut game = Session::new(
        Start {
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, None)
        .unwrap(),
    );
    let bytes = encode(data, &game).unwrap();
    game.replay(".").unwrap();
    let later = encode(data, &game).unwrap();

    let set_time = |p: &Path, secs: u64| {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + secs);
        OpenOptions::new()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(t)
            .unwrap();
    };

    // Only slot 2 exists without autosave.
    fs::write(s2, &later).unwrap();
    set_time(s2, 20);
    assert_eq!(Slot::latest_save(None, Some(s1.as_path())).unwrap().0, *s2);

    // Slot 2 newer than slot 1 without autosave.
    fs::write(s1, &bytes).unwrap();
    set_time(s1, 10);
    assert_eq!(Slot::latest_save(None, Some(s1.as_path())).unwrap().0, *s2);

    // Corrupt newer slot 3 and empty newer slot 4 are skipped.
    fs::write(s3, b"not-json").unwrap();
    set_time(s3, 30);
    fs::write(s4, b"").unwrap();
    set_time(s4, 40);
    assert_eq!(Slot::latest_save(None, Some(s1.as_path())).unwrap().0, *s2);

    // Slot 3 with corrupt primary and valid backup counts as valid.
    fs::write(tmp.0.join("hero.json.slot3.bak"), &later).unwrap();
    assert_eq!(Slot::latest_save(None, Some(s1.as_path())).unwrap().0, *s3);
    fs::remove_file(s3).unwrap();
    fs::remove_file(tmp.0.join("hero.json.slot3.bak")).unwrap();

    // Timestamp tie: manual slot 2 beats autosave; slot 1 beats slot 2.
    fs::write(&auto, &bytes).unwrap();
    set_time(&auto, 20);
    assert_eq!(
        Slot::latest_save(Some(auto.as_path()), Some(s1.as_path()))
            .unwrap()
            .0,
        *s2
    );
    set_time(s1, 20);
    assert_eq!(
        Slot::latest_save(Some(auto.as_path()), Some(s1.as_path()))
            .unwrap()
            .0,
        *s1
    );

    // Newer autosave wins over all manual slots.
    set_time(&auto, 50);
    assert_eq!(
        Slot::latest_save(Some(auto.as_path()), Some(s1.as_path()))
            .unwrap()
            .0,
        auto
    );
}
