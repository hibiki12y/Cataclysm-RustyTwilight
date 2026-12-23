//! Light, sound and map memory must follow the live campaign across saves.

use super::*;

/// A midnight lamp reveals extra terrain. Reopen the wait panel with an
/// active shout and overwrite the slot after its three-second echo ends.
#[test]
fn a_shout_expires_but_lit_terrain_stays_in_memory() {
    let crt = Sandbox::new("");
    let dark = crt.replay(&["--campaign", "--start-hour", "0", "--replay", ""]);
    let before = &dark["senses"];
    assert_eq!(before["light"], 0);
    assert_eq!(before["lamp_seconds"], 10_000);
    assert_eq!(before["light_on"], false);
    assert!(dark["monsters"]
        .as_array()
        .unwrap()
        .iter()
        .all(|m| m["visible"] == false));
    let lit = crt.replay(&[
        "--campaign",
        "--start-hour",
        "0",
        "--replay",
        "^&~",
        "--save",
        SAVE,
    ]);
    assert_eq!(lit["waiting"], true);
    let light = &lit["senses"];
    assert_eq!(light["light_on"], true);
    assert_eq!(light["lamp_seconds"], 9998);
    assert_eq!(lit["weather"]["sound_attenuation"], 4);
    assert_eq!(light["sound"], 77);
    assert_eq!(light["scent"], 160);
    assert!(light["known_tiles"].as_u64() > before["known_tiles"].as_u64());
    assert_eq!(lit, crt.replay(&["--load", SAVE, "--replay", ""]));
    let later = crt.replay(&["--load", SAVE, "--replay", "1^", "--autosave", SAVE]);
    assert_eq!(later["senses"]["light_on"], false);
    assert_eq!(later["senses"]["lamp_seconds"], 9938);
    assert_eq!(later["senses"]["sound"], 0);
    assert_eq!(later["senses"]["known_tiles"], light["known_tiles"]);
    assert_eq!(
        later,
        crt.replay(&["--campaign", "--start-hour", "0", "--replay", "^&~1^"])
    );
    assert_eq!(
        lit,
        crt.replay(&["--load", &format!("{SAVE}.bak"), "--replay", ""])
    );
    assert_eq!(dark, crt.replay(&["--load", SAVE, "--replay", "r"]));
}

/// Revisit a map after a shout and another crossing. Old and new traces
/// must stay local, with the same clock and lamp as uninterrupted play.
#[test]
fn a_portable_lamp_crosses_the_boundary_but_the_shout_does_not() {
    let crt = Sandbox::new("");
    let city = crt.replay(&[
        "--campaign",
        "--replay",
        "aeddva g>>>>>>>>>>>>d^&",
        "--save",
        SAVE,
    ]);
    assert_eq!(city["region"]["x"], 1);
    assert_eq!(city["weather"]["sound_attenuation"], 1);
    assert_eq!(city["senses"]["sound"], 80);
    let home = crt.replay(&["--load", SAVE, "--replay", "a", "--save", SAVE]);
    assert_eq!(home["region"]["x"], 0);
    assert_ne!(home["senses"]["sound"], city["senses"]["sound"]);
    assert!(home["senses"]["known_tiles"].as_u64() > city["senses"]["known_tiles"].as_u64());
    assert_eq!(home["senses"]["light_on"], true);
    assert!(home["senses"]["lamp_seconds"].as_u64() < city["senses"]["lamp_seconds"].as_u64());
    assert_eq!(
        home,
        crt.replay(&["--campaign", "--replay", "aeddva g>>>>>>>>>>>>d^&a"])
    );
    assert_eq!(home, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A v0.22 sleep prompt has metabolism and food but no lighting or
/// acoustic simulation. Keep that distinction after writing it again.
#[test]
fn old_rations_and_sleep_resume_without_adding_a_lamp() {
    let crt = Sandbox::new("");
    fs::write(crt.dir.join(SAVE), include_bytes!("fixtures/meal-022.json")).unwrap();
    let meal = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(meal["sleeping"], true);
    assert_eq!(meal["needs"]["stomach_kcal"], 280);
    let awake = crt.replay(&["--load", SAVE, "--replay", "8", "--save", SAVE]);
    assert_eq!(awake["clock"]["hour"], 20);
    assert!(awake.get("senses").is_none());
    assert_eq!(instance(&awake, 17)["food"]["portions"], 7);
    for key in ["^", "&"] {
        crt.reject(&["--load", SAVE, "--replay", key]);
    }
    assert_eq!(awake, crt.replay(&["--load", SAVE, "--replay", ""]));
}
