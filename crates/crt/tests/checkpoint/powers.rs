//! Exercise real BN traits, physical CBMs and optional spellbooks across processes.

use super::*;

/// A profession can list storage twice. Preserve both copies and apply
/// the chosen trait while keeping a standard campaign free of magic.
#[test]
fn profession_and_mutation_are_active_without_extra_supplies() {
    let crt = Sandbox::pinned("");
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
    let crt = Sandbox::pinned("");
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
    let crt = Sandbox::pinned("");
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
    let crt = Sandbox::pinned("");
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
    assert_eq!(
        aim["powers"]["magic"]["known"],
        json!({"magic_missile":0,"create_rune_magus":0,"crystallize_mana":0})
    );
    assert_eq!(aim["powers"]["magic"]["classes"], json!(["MAGUS"]));
    assert_eq!(aim["powers_menu"]["spell"], "magic_missile");
    assert_eq!(aim["powers_menu"]["matches"], 3);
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
    // A hit of a new campaign deals 90% to 110% of the spell's 10.
    assert_eq!(cast["powers"]["report"]["units"], 9);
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
    let crt = Sandbox::pinned("");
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
    let crt = Sandbox::pinned("");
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
    let crt = Sandbox::pinned("");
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

/// A restart before operating must retain the same procedure, future roll
/// and partial kit. Failed installation still attaches the intended CBM.
#[test]
fn surgery_uses_saved_equipment_and_rolls() {
    let crt = Sandbox::pinned("");
    let preview = crt.replay(&[
        "--campaign",
        "--surgery-kit",
        "--replay",
        "0i",
        "--save",
        SAVE,
    ]);
    let op = &preview["powers_menu"]["operation"];
    assert_eq!(
        (op["chance"].as_u64(), op["anesthesia"].as_u64()),
        (Some(20), Some(84))
    );
    let outcome = crt.replay(&["--load", SAVE, "--replay", ".0x", "--save", SAVE]);
    let last = &outcome["powers"]["surgery"]["last"];
    assert_eq!(last["success"], false);
    assert_eq!(last["fault"], "bio_power_weakness");
    assert_eq!(outcome["powers_menu"]["operation"]["available"], 2916);
    assert!(outcome["inventory"].get("bio_flashlight").is_none());
    assert_eq!(outcome, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        outcome,
        crt.replay(&["--campaign", "--surgery-kit", "--replay", "0i.0x"])
    );
    crt.reject(&["--surgery-kit", "--replay", ""]);
    crt.reject(&[
        "--campaign",
        "--surgery-kit",
        "--surgery-kit",
        "--replay",
        "",
    ]);
    crt.reject(&["--load", SAVE, "--surgery-kit", "--replay", ""]);
}

/// With the optional mod already loaded, each physical book must register
/// only once. Keep an adjacent surgery kit usable across actual mod reloads.
#[test]
fn selected_mod_and_standalone_spell_option_share_the_same_books() {
    let crt = Sandbox::pinned("");
    let menu = crt.replay(&[
        "--campaign",
        "--mods",
        "MagicalNights",
        "--magical-nights",
        "--surgery-kit",
        "--replay",
        "0m",
        "--save",
        SAVE,
    ]);
    assert_eq!(menu["powers_menu"]["spell"], "magic_missile");
    assert_eq!(menu["powers_menu"]["matches"], 3);
    assert_eq!(menu, crt.replay(&["--load", SAVE, "--replay", ""]));
    let aftershock = crt.replay(&[
        "--campaign",
        "--mods",
        "aftershock",
        "--surgery-kit",
        "--replay",
        "0i",
    ]);
    assert_eq!(aftershock["powers_menu"]["operation"]["station"], true);
}

/// Pick up a bottle without the two bulky machines. Save while entering an
/// amount, then burn exactly two ethanol charges and check the same flask.
#[test]
fn liquid_implant_fuel_resumes_without_taking_the_autodoc() {
    let crt = Sandbox::pinned("");
    let menu = crt.replay(&[
        "--campaign",
        "--surgery-kit",
        "--replay",
        "w0f3*2",
        "--save",
        SAVE,
    ]);
    assert_eq!(menu["powers"]["surgery"]["autodoc"], true);
    assert!(menu["inventory"].get("autodoc").is_none());
    assert_eq!(menu["powers_menu"]["unit_j"], 12_000);
    let flask = menu["powers_menu"]["instance"].as_u64().unwrap();
    let result = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(result["powers"]["power_j"], 24_000);
    assert_eq!(result["powers"]["report"]["units"], 2);
    assert_eq!(instance(&result, flask)["contents"]["charges"], 6);
    assert_eq!(result, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Stop before crossing and resume in a new process. The chosen tube, its
/// empty shell, the permanent upgrade and subsequent purification must agree
/// with an uninterrupted playthrough.
#[test]
fn serum_and_threshold_resume_in_a_new_process() {
    let crt = Sandbox::pinned("");
    // With active branches in the pool this seed crosses on dose four.
    let keys = "0d.0d.0d.0d";
    let pending = crt.replay(&[
        "--campaign",
        "--mutation-kit",
        "--replay",
        keys,
        "--save",
        SAVE,
    ]);
    let tube = pending["powers_menu"]["instance"].as_u64().unwrap();
    assert_eq!(pending["powers_menu"]["serum"], "iv_mutagen_alpha");
    assert_eq!(pending["powers_menu"]["syringe"], true);
    assert_eq!(pending["powers"]["progression"]["threshold"], Value::Null);
    let after = crt.replay(&["--load", SAVE, "--replay", ".0dk", "--save", SAVE]);
    assert_eq!(
        after["powers"]["progression"]["threshold"],
        json!({"category":"ALPHA","tier":1})
    );
    assert_eq!(
        after["powers"]["progression"]["modifiers"]["perception"]["add"],
        2
    );
    assert_eq!(after["powers"]["abilities"][0]["id"], "NAUSEA");
    assert_eq!(instance(&after, tube)["id"], "test_tube");
    assert!(instance(&after, tube)["contents"].is_null());
    assert_eq!(after["powers_menu"]["serum"], "iv_purifier");
    let purified = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(
        purified["powers"]["progression"]["threshold"],
        after["powers"]["progression"]["threshold"]
    );
    assert_eq!(purified, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        purified,
        crt.replay(&[
            "--campaign",
            "--mutation-kit",
            "--replay",
            &format!("{keys}.0dk.")
        ])
    );
    crt.reject(&["--mutation-kit", "--replay", ""]);
    crt.reject(&[
        "--campaign",
        "--mutation-kit",
        "--mutation-kit",
        "--replay",
        "",
    ]);
    crt.reject(&["--load", SAVE, "--mutation-kit", "--replay", ""]);
}

/// Save with the ability menu open, carry the same running interval into a
/// second process and check that the first upkeep is charged only once.
#[test]
fn active_web_resumes_before_upkeep() {
    let crt = Sandbox::pinned("");
    let pending = crt.replay(&[
        "--campaign",
        "--mutation-kit",
        "--active-mutation",
        "WEB_WEAVER",
        "--replay",
        "0a.~10a",
        "--save",
        SAVE,
    ]);
    assert_eq!(pending["fields"]["fd_web"], 3);
    assert_eq!(pending["powers_menu"]["id"], "WEB_WEAVER");
    assert_eq!(pending["powers_menu"]["powered"], true);
    assert_eq!(pending["powers_menu"]["upkeep_in"], 4000);
    assert_eq!(pending["needs"]["thirst"], 8);
    assert_eq!(pending["powers"]["progression"]["syringe"], true);
    let due = crt.replay(&["--load", SAVE, "--replay", "0~10a", "--save", SAVE]);
    assert_eq!(due["needs"]["thirst"], 16);
    assert_eq!(due["needs"]["hunger"], 217);
    assert_eq!(due["powers_menu"]["upkeep_in"], 8000);
    let off = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(off["powers"]["abilities"][0]["powered"], false);
    assert_eq!(off["powers"]["report"]["units"], 0);
    assert_eq!(off["elapsed_moves"], 12000);
    assert_eq!(off, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        off,
        crt.replay(&[
            "--campaign",
            "--mutation-kit",
            "--active-mutation",
            "WEB_WEAVER",
            "--replay",
            "0a.~10a0~10a."
        ])
    );
    crt.reject(&[
        "--load",
        SAVE,
        "--active-mutation",
        "BIOLUM1",
        "--replay",
        "",
    ]);
}

/// The setup stores a stable list of BN IDs. Two compatible powers can
/// run together while a duplicate, an upgrade pair or a passive ID fails.
#[test]
fn active_setup_checks_initial_traits() {
    let crt = Sandbox::pinned("");
    let both = crt.replay(&[
        "--campaign",
        "--active-mutation",
        "WINGS_INSECT",
        "--active-mutation",
        "BIOLUM2",
        "--replay",
        "0a.0a2.",
        "--save",
        SAVE,
    ]);
    let abilities = both["powers"]["abilities"].as_array().unwrap();
    assert_eq!(abilities.len(), 2);
    assert_eq!(abilities[0]["id"], "BIOLUM2");
    assert_eq!(abilities[1]["id"], "WINGS_INSECT");
    assert!(abilities.iter().all(|a| a["powered"] == true));
    assert_eq!(both["elapsed_moves"], 0);
    assert_eq!(both, crt.replay(&["--load", SAVE, "--replay", ""]));
    for id in ["BIOLUM2", "BIOLUM1", "QUICK"] {
        crt.reject(&[
            "--campaign",
            "--active-mutation",
            "BIOLUM2",
            "--active-mutation",
            id,
            "--replay",
            "",
        ]);
    }
    crt.reject(&["--active-mutation", "BIOLUM2", "--replay", ""]);
    crt.reject(&["--campaign", "--replay", "0a"]);
}

/// Stop on the second target and restart before confirmation. The same
/// physical syringe must be spent and the other mutation must survive.
#[test]
fn smart_shot_resumes_selection_and_preserves_other_traits() {
    let crt = Sandbox::pinned("");
    let setup = ["--campaign", "--smart-purifier", "--mutation-kit"];
    let pending = crt.replay(&[&setup[..], &["--replay", "0d.0p2", "--save", SAVE]].concat());
    let menu = &pending["powers_menu"];
    assert_eq!(menu["id"], "WEAKSTOMACH");
    let shot = menu["instance"].as_u64().unwrap();
    assert_eq!(instance(&pending, shot)["id"], "purifier_smart_shot");
    assert_eq!(
        menu["preview"],
        json!({"moves":248,"pain":3,"health":-6,"stimulant":-5,"syringe_on_ground":false})
    );
    const CURED: &str = "cured.json";
    let cured = crt.replay(&["--load", SAVE, "--replay", ".", "--save", CURED]);
    assert_eq!(cured["powers"]["mutations"], json!(["QUICK"]));
    assert_eq!(cured["powers"]["purification"]["last"], "WEAKSTOMACH");
    assert_eq!(cured["powers"]["report"]["action"], "purify");
    assert_eq!(cured["inventory"]["syringe"], 2);
    assert_eq!(cured["needs"]["health"], -6);
    assert_eq!(cured["elapsed_moves"], 498);
    assert!(!cured["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["instance"] == shot));
    assert_eq!(cured, crt.replay(&["--load", CURED, "--replay", ""]));
    assert_eq!(
        cured,
        crt.replay(&[&setup[..], &["--replay", "0d.0p2."]].concat())
    );
    crt.reject(&["--load", CURED, "--replay", "0p.", "--save", CURED]);
    crt.reject(&["--load", CURED, "--smart-purifier", "--replay", ""]);
    crt.reject(&["--smart-purifier", "--replay", ""]);
    crt.reject(&[
        "--campaign",
        "--smart-purifier",
        "--smart-purifier",
        "--replay",
        "",
    ]);
    assert_eq!(cured, crt.replay(&["--load", CURED, "--replay", ""]));
}

/// Start with a physical scroll and finish the third spell attempt after
/// reopening the menu. The summoned ally must keep its identity and clock.
#[test]
fn arcana_summons_resume_without_duplicate_cats() {
    let crt = Sandbox::pinned("");
    let start = [
        "--campaign",
        "--magical-nights",
        "--shelter-item",
        "spell_scroll_summon_cats",
    ];
    let pending = crt.replay(&[&start[..], &["--replay", "w0m.0s.0s.0s", "--save", SAVE]].concat());
    assert_eq!(pending["powers_menu"]["product"], "mon_cat");
    assert_eq!(pending["powers_menu"]["spell"], "summon_cats");
    let arcana = &pending["powers"]["magic"]["arcana"];
    assert_eq!(arcana["summons"], json!([]));
    // A new campaign knows the four spells that came with rule wave 1.
    assert_eq!(arcana["supported"], 184);
    let live = crt.replay(&["--load", SAVE, "--replay", ".", "--save", "cat.json"]);
    let cats = live["powers"]["magic"]["arcana"]["summons"]
        .as_array()
        .unwrap();
    assert_eq!(cats.len(), 1);
    assert_eq!(cats[0]["id"], "mon_cat");
    assert_eq!(cats[0]["attitude"], "friend");
    assert!(cats[0]["until"].as_u64().unwrap() > live["elapsed_moves"].as_u64().unwrap());
    assert_eq!(live, crt.replay(&["--load", "cat.json", "--replay", ""]));
    assert_eq!(
        live,
        crt.replay(&[&start[..], &["--replay", "w0m.0s.0s.0s."]].concat())
    );
}

/// The first generator second is startup. Store the active timer on disk,
/// reload into another process and compare the exact remaining fuel and power.
#[test]
fn implant_tank_startup_and_replay() {
    let crt = Sandbox::pinned("");
    let ready = crt.replay(&[
        "--campaign",
        "--implant-kit",
        "--replay",
        "0f*7.0b.",
        "--save",
        SAVE,
    ]);
    assert_eq!(ready["powers"]["implant_fuel"]["battery"], 7);
    assert_eq!(ready["powers"]["power_j"], 0);
    let after = crt.replay(&["--load", SAVE, "--replay", "...0b", "--save", SAVE]);
    assert_eq!(after["powers"]["power_j"], 2000);
    assert_eq!(after["powers"]["implant_fuel"]["battery"], 5);
    assert_eq!(after, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        after,
        crt.replay(&["--campaign", "--implant-kit", "--replay", "0f*7.0b....0b"])
    );
    crt.reject(&["--implant-kit", "--replay", ""]);
    crt.reject(&[
        "--campaign",
        "--implant-kit",
        "--surgery-kit",
        "--replay",
        "",
    ]);
    crt.reject(&["--load", SAVE, "--implant-kit", "--replay", ""]);
}

/// Read a real crystal scroll, save after the failed first cast and resume
/// for a successful one. The physical charge and linked fatigue must both
/// survive a second process boundary without replaying the cost.
#[test]
fn linked_spell_cost_survives_process_boundaries() {
    let crt = Sandbox::pinned("");
    let start = [
        "--campaign",
        "--magical-nights",
        "--freeform",
        "--intelligence",
        "20",
        "--shelter-item",
        "spell_scroll_crystallize_mana",
    ];
    let pending = crt.replay(&[&start[..], &["--replay", "w0m.0s.0s", "--save", SAVE]].concat());
    assert_eq!(
        pending["powers_menu"]["followups"],
        json!([{"id":"mana_fatigue","hit_self":false}])
    );
    assert_eq!(pending["powers"]["report"]["complete"], false);
    assert_eq!(pending["powers"]["magic"]["effects"], json!([]));
    assert!(pending["inventory"].get("crystallized_mana").is_none());
    let after = crt.replay(&["--load", SAVE, "--replay", ".", "--save", "crystal.json"]);
    assert_eq!(after["inventory"]["crystallized_mana"], 1);
    assert_eq!(
        after["powers"]["magic"]["effects"][0]["spell"],
        "mana_fatigue"
    );
    assert_eq!(after["powers"]["magic"]["effects"][0]["seconds"], 60);
    assert_eq!(
        after,
        crt.replay(&["--load", "crystal.json", "--replay", ""])
    );
    assert_eq!(
        after,
        crt.replay(&[&start[..], &["--replay", "w0m.0s.0s."]].concat())
    );
}
