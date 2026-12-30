//! Saves of the release that players use must open in the next one.
//!
//! The files come from the binary of commit 4bf831471c, in use on 2026-12-29.
//! `web-*` are new games of `crt --web 127.0.0.1:0 --seed N --save FILE`.
//! `valley-*` come from `crt --campaign --profession ID --freeform --replay ..
//! --save FILE`. In `web-played` the teacher then dropped a garment, wore it
//! again and walked for a hundred turns with `--load`.
//!
//! Do not write these files again to make a test pass: that hides the loss of
//! every such game. Only changed BN data can make them unreadable.

use super::*;

/// What: these campaigns open with the same things on the survivor, go on for a
/// turn and open again. Why: a new use action and a new clothing rule each made
/// older saves unreadable, although no test failed. How: the teacher,
/// `sniper_police` and `specops` start with clothes that share a layer, the
/// others carry traps. An older save must also not claim the newer start, and
/// it keeps the wave of its release, which its sight and light follow.
#[test]
fn saves_of_the_deployed_release_open_and_go_on() {
    macro_rules! save {
        ($name:literal) => {
            (
                $name,
                &include_bytes!(concat!("fixtures/", $name, "-210.json"))[..],
            )
        };
    }
    let crt = Sandbox::new("");
    let read = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).unwrap();
    // The web games were saved in the list of things to wield, so the key can
    // take a pistol in hand. Compare the rest.
    let held = |save: &Value| {
        let all = &save["game"]["state"]["world"]["inventory"];
        let kinds = all["carried"].as_array().unwrap().iter();
        let kinds: Vec<_> = kinds.map(|it| it["object"]["kind"].clone()).collect();
        assert!(!kinds.is_empty());
        (kinds, all["worn"].clone())
    };
    for (name, bytes) in [
        save!("web-teacher"),
        save!("web-played"),
        save!("web-sniper"),
        save!("web-traps"),
        save!("valley-layers"),
        save!("valley-traps"),
    ] {
        fs::write(crt.dir.join(SAVE), bytes).unwrap();
        let before = read(bytes);
        for _ in 0..2 {
            crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
            let after = read(&fs::read(crt.dir.join(SAVE)).unwrap());
            assert_eq!(held(&before), held(&after), "{name}");
            assert!(after["game"].get("shared_layers").is_none(), "{name}");
            assert_eq!(after["game"]["state"]["world"]["wave"], 3, "{name}");
        }
    }
}
