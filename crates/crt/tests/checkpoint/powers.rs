//! Exercise real BN traits, physical CBMs and optional spellbooks across processes.

use super::*;

/// A profession can list storage twice. Preserve both copies and apply
/// the chosen trait while keeping a standard campaign free of magic.
#[test]
fn profession_and_mutation_are_active_without_extra_supplies() {
    let crt = Sandbox::new("");
    let chosen = crt.replay(&[
        "--campaign",
        "--freeform",
        "--profession",
        "bionic_worker",
        "--trait",
        "QUICK",
        "--replay",
        "0b2",
        "--save",
        SAVE,
    ]);
    let powers = &chosen["powers"];
    assert_eq!(powers["capacity_j"], 500_000);
    assert_eq!(powers["installed"][1]["id"], "bio_power_storage_mkII");
    assert_eq!(powers["installed"][1]["count"], 2);
    assert!(powers["effects"]["speed_modifier"].as_f64().unwrap() > 1.0);
    assert!(powers.get("magic").is_none());
    assert_eq!(chosen["powers_menu"]["id"], "bio_power_storage_mkII");
    assert_eq!(chosen["elapsed_moves"], 0);
    for key in ["m", "s"] {
        crt.reject(&["--load", SAVE, "--replay", key, "--save", SAVE]);
    }
    assert_eq!(chosen, crt.replay(&["--load", SAVE, "--replay", ""]));
    crt.reject(&["--survival", "--replay", "0"]);
    crt.reject(&[
        "--campaign",
        "--magical-nights",
        "--magical-nights",
        "--replay",
        "",
    ]);
}

/// Save while typing a charge count. A resumed transfer must draw exactly
/// four charges from the selected cell, then activate the installed lamp.
#[test]
fn implant_transfer_resumes_with_the_same_cell_and_amount() {
    let crt = Sandbox::new("");
    let menu = crt.replay(&[
        "--campaign",
        "--augmentation-kit",
        "--replay",
        "0i.0f*4",
        "--save",
        SAVE,
    ]);
    assert_eq!(menu["powers_menu"]["amount"], 4);
    let cell = menu["powers_menu"]["instance"].as_u64().unwrap();
    assert_eq!(instance(&menu, cell)["battery"]["charges"], 12);
    assert_eq!(menu["powers"]["report"]["moves"], 60_000);
    assert!(menu["inventory"].get("bio_flashlight").is_none());
    let on = crt.replay(&["--load", SAVE, "--replay", ".0b2.", "--save", SAVE]);
    assert_eq!(instance(&on, cell)["battery"]["charges"], 8);
    assert_eq!(on["powers"]["power_j"], 3992);
    assert_eq!(on["powers"]["installed"][1]["active"], true);
    assert_eq!(on["elapsed_moves"], 60_100);
    assert_eq!(on, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        on,
        crt.replay(&[
            "--campaign",
            "--augmentation-kit",
            "--replay",
            "0i.0f*4.0b2."
        ])
    );
}

/// Drink the two supplies from the north shelf across a save boundary.
/// Both empty physical containers should remain and the mutation should clear.
#[test]
fn purification_keeps_the_two_empty_flasks() {
    let crt = Sandbox::new("");
    let mutated = crt.replay(&[
        "--campaign",
        "--augmentation-kit",
        "--replay",
        "w0d.0d",
        "--save",
        SAVE,
    ]);
    assert_eq!(mutated["powers"]["mutations"].as_array().unwrap().len(), 1);
    let flask = mutated["powers_menu"]["instance"].as_u64().unwrap();
    assert_eq!(instance(&mutated, flask)["contents"]["id"], "purifier");
    let clean = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(clean["powers"]["mutations"], json!([]));
    assert_eq!(clean["inventory"]["flask_glass"], 2);
    assert!(clean["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["id"] == "flask_glass")
        .all(|v| v["contents"].is_null()));
    assert_eq!(clean, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// The lesson and cast are separate transactions. A save on the target
/// row must retain the real spell, its mana cost and the visible enemy.
#[test]
fn study_then_cast_at_the_saved_visible_target() {
    let crt = Sandbox::new("");
    let book = crt.replay(&[
        "--campaign",
        "--magical-nights",
        "--replay",
        "0m",
        "--save",
        SAVE,
    ]);
    let id = book["powers_menu"]["book"].as_u64().unwrap();
    assert_eq!(instance(&book, id)["id"], "wizard_beginner");
    assert_eq!(book["powers_menu"]["spell"], "magic_missile");
    assert_eq!(book["powers_menu"]["can_read"], false);
    crt.reject(&["--load", SAVE, "--magical-nights", "--replay", "."]);
    crt.reject(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    let aim = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        "0w0m.saeddvag>0s;",
        "--save",
        SAVE,
    ]);
    assert_eq!(aim["powers"]["magic"]["known"], json!({"magic_missile":0}));
    let preview = &aim["powers_menu"]["preview"];
    assert_eq!(preview["cost"], 90);
    assert_eq!(preview["target"], aim["powers_menu"]["position"]);
    assert_eq!(aim, crt.replay(&["--load", SAVE, "--replay", ""]));
    let failed = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(failed["powers"]["report"]["complete"], false);
    assert_eq!(failed["powers"]["report"]["moves"], preview["moves"]);
    assert_eq!(failed["powers"]["report"]["experience"], 15);
    assert_eq!(failed["powers"]["magic"]["mana"], 1000);
    let cast = crt.replay(&["--load", SAVE, "--replay", "0s;.0s;.", "--save", SAVE]);
    assert_eq!(cast["powers"]["report"]["hits"], 1);
    assert_eq!(cast["powers"]["report"]["units"], 10);
    assert_eq!(cast["powers"]["magic"]["known"]["magic_missile"], 1);
    assert_eq!(
        cast["powers"]["magic"]["progress"]["magic_missile"]["xp"],
        4881
    );
    assert_eq!(cast["powers"]["magic"]["mana"], 910);
    assert_eq!(cast, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        cast,
        crt.replay(&[
            "--campaign",
            "--magical-nights",
            "--replay",
            "w0m.saeddvag>0s;.0s;.0s;."
        ])
    );
}

/// Fire interrupts each long operation on its first turn. Restoring the
/// interrupted report must neither grant a skill nor consume the CBM.
#[test]
fn fire_preserves_unfinished_lessons_and_implants() {
    let crt = Sandbox::new("");
    for (keys, action) in [("0m.", "books"), ("0i.", "install")] {
        let stop = crt.replay(&[
            "--campaign",
            "--augmentation-kit",
            "--magical-nights",
            "--hazard",
            "fd_fire:1",
            "--replay",
            keys,
            "--save",
            SAVE,
        ]);
        assert_eq!(stop["powers"]["report"]["complete"], false);
        assert_eq!(stop["powers"]["report"]["action"], action);
        assert_eq!(stop["elapsed_moves"], 100);
        assert_eq!(stop["powers"]["magic"]["known"], json!({}));
        assert_eq!(stop["inventory"]["wizard_beginner"], 1);
        assert_eq!(stop["inventory"]["bio_flashlight"], 1);
        assert_eq!(stop, crt.replay(&["--load", SAVE, "--replay", ""]));
    }
}

/// Save during ground aiming after practice. Both the XP stream and the
/// selected tile must produce the same result as an uninterrupted session.
#[test]
fn practice_and_floor_aim_survive_process_restart() {
    let crt = Sandbox::new("");
    let menu = crt.replay(&[
        "--campaign",
        "--magical-nights",
        "--shelter-item",
        "pyro",
        "--replay",
        "w0m3.0m3.0sl",
        "--save",
        SAVE,
    ]);
    assert_eq!(menu["powers_menu"]["spell"], "burning_hands");
    assert_eq!(menu["powers_menu"]["shape"], "cone");
    assert_eq!(
        menu["powers_menu"]["aim"],
        menu["powers_menu"]["preview"]["target"]
    );
    assert!(menu["powers"]["report"]["experience"].as_u64().unwrap() > 0);
    assert_eq!(menu, crt.replay(&["--load", SAVE, "--replay", ""]));
    let fired = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(
        fired,
        crt.replay(&[
            "--campaign",
            "--magical-nights",
            "--shelter-item",
            "pyro",
            "--replay",
            "w0m3.0m3.0sl."
        ])
    );
    assert_eq!(fired, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// The reenactor starts with salt on the shelter floor. A pocket-sand
/// manual and two failed attempts must leave that stack for the third cast.
#[test]
fn pocket_sand_consumes_the_real_reagent_once() {
    let crt = Sandbox::new("");
    let before = crt.replay(&[
        "--campaign",
        "--magical-nights",
        "--shelter-item",
        "adventurer_natural_tech_book",
        "--freeform",
        "--profession",
        "reenactor2",
        "--replay",
        "w0m1.saeddvag>0s;.0s;.0s;",
        "--save",
        SAVE,
    ]);
    assert_eq!(before["powers_menu"]["spell"], "pocket_sand");
    assert_eq!(before["powers_menu"]["duration_seconds"], 10);
    assert_eq!(before["inventory"]["salt"], 1);
    let blinded = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert!(blinded["inventory"].get("salt").is_none());
    let effect = &blinded["powers"]["magic"]["affected"][0]["effects"][0];
    assert_eq!(effect["spell"], "pocket_sand");
    assert!(effect["seconds"].as_u64().unwrap() > 0);
    assert_eq!(blinded, crt.replay(&["--load", SAVE, "--replay", ""]));
    crt.reject(&["--load", SAVE, "--replay", "0s;.", "--save", SAVE]);
    assert_eq!(blinded, crt.replay(&["--load", SAVE, "--replay", ""]));
}
