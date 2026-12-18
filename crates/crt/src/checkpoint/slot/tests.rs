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
    let (data, maps) = Catalog::load_with_maps(&data_dir).unwrap();
    let manual = Slot {
        path: &tmp.0.join("manual"),
        data_dir: &data_dir,
        data: &data,
    };
    let mut game = Session::new(
        Start {
            seed: Some(42),
            survivor: Some(Survivor::new(&data)),
            sector: Some("cave"),
            ..Default::default()
        }
        .build(&data, Some(&maps))
        .unwrap(),
    );
    let mut auto = Autosave::new(&manual, Some(&path), None, &game).unwrap();
    press(&mut game, &mut auto, ">").unwrap();
    let cave = fs::read(&path).unwrap();
    assert_eq!(cave, encode(&data, &game).unwrap());
    press(&mut game, &mut auto, "s").unwrap();
    assert!(press(&mut game, &mut auto, "<").is_err());
    assert!(!backup.exists());
    assert_eq!(fs::read(&path).unwrap(), cave);
    press(&mut game, &mut auto, "w<").unwrap();
    assert_eq!(fs::read(&backup).unwrap(), cave);
    assert_eq!(fs::read(&path).unwrap(), encode(&data, &game).unwrap());
    assert!(!manual.path.exists());
}
