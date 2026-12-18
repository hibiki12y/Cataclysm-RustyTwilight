//! Checkpoint migrations use files emitted by the original release binaries.

use super::*;

fn upgrade(crt: &Sandbox, fixture: &[u8]) -> Value {
    fs::write(crt.dir.join(SAVE), fixture).unwrap();
    let before = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    let direct: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
    assert_eq!(direct["game"]["format"], "crt-save-v2");
    assert_eq!(direct["game"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        direct["game"]["state"]["world"]["elapsed_moves"],
        before["elapsed_moves"]
    );
    assert_eq!(
        fs::read(crt.dir.join(format!("{SAVE}.bak"))).unwrap(),
        fixture
    );
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), before);
    direct
}

/// The old command stream ends mid-aim. Upgrade it, then fire in a fresh
/// process and compare recoil, target, damage and ammunition to live play.
#[test]
fn upgrade_an_aimed_shot_from_017() {
    let crt = Sandbox::new("");
    let save = upgrade(&crt, include_bytes!("fixtures/longaim-017.json"));
    assert_eq!(save["game"]["mode"], "aim");
    assert_eq!(
        save["game"]["state"]["world"]["zones"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let after = crt.replay(&["--load", SAVE, "--replay", "."]);
    assert_eq!(
        after,
        crt.replay(&[
            "--survival",
            "--ranged-kit",
            "glock_19",
            "--replay",
            ":*ddd+d."
        ])
    );
    assert_eq!(instance(&after, 14)["gun"]["magazine_instance"], 15);
    assert_eq!(instance(&after, 14)["gun"]["rounds"], 14);
}

/// A v0.18 save in the valley has a loaded pistol on another map. Reload
/// the upgraded snapshot before returning to the cave to collect it.
#[test]
fn upgrade_a_parked_map_from_018() {
    let crt = Sandbox::new("");
    let save = upgrade(&crt, include_bytes!("fixtures/cave-018.json"));
    let world = &save["game"]["state"]["world"];
    assert_eq!(world["active"], "valley");
    assert_eq!(world["zones"][0]["id"], "cave");
    assert_eq!(world["zones"][1]["id"], "valley");
    let returned = crt.replay(&["--load", SAVE, "--replay", ">,14.;14e<"]);
    assert_eq!(returned["equipment"]["ranged"]["magazine_instance"], 15);
    assert_eq!(returned["equipment"]["ranged"]["rounds"], 14);
    assert_eq!(
        returned,
        crt.replay(&[
            "--survival",
            "--ranged-kit",
            "glock_19",
            "--sector",
            "cave",
            "--replay",
            ":>*+.;14.<>,14.;14e<"
        ])
    );
}
