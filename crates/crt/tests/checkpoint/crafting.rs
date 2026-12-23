//! A new process must find the same table, physical components and knowledge.
use super::*;

/// Restore the menu in the middle of typing a batch. The lamp gives enough
/// light. The sticks go into the work at its start. Move away during the
/// work, fail to resume and return to finish only the unpaid time.
#[test]
fn batch_menu_and_work_site_survive_a_file_rewrite() {
    let crt = Sandbox::new("");
    let menu = crt.replay(&[
        "--campaign",
        "--replay",
        "^+/pointy_stick.*1",
        "--save",
        SAVE,
    ]);
    assert_eq!(menu["crafting"]["recipe"], "pointy_stick");
    assert_eq!(menu["crafting"]["entry"], "batch");
    assert_eq!(menu, crt.replay(&["--load", SAVE, "--replay", ""]));
    let partial = crt.replay(&["--load", SAVE, "--replay", "3.", "--save", SAVE]);
    // The lamp took one turn.
    assert_eq!(partial["elapsed_moves"], 60_100);
    assert_eq!(partial["current_craft"]["total"], 62_400);
    let used = partial["craft_report"]["consumption"]["components"]
        .as_array()
        .unwrap();
    let used: Vec<_> = used.iter().map(|part| part["id"].as_u64()).collect();
    assert_eq!(used, (19..=31).map(Some).collect::<Vec<_>>());
    for it in partial["item_instances"].as_array().unwrap() {
        assert!(!(19..=31).contains(&it["instance"].as_u64().unwrap()));
    }
    let before = fs::read(crt.dir.join(SAVE)).unwrap();
    crt.reject(&["--load", SAVE, "--replay", "d+>", "--save", SAVE]);
    assert_eq!(before, fs::read(crt.dir.join(SAVE)).unwrap());
    let moved = crt.replay(&["--load", SAVE, "--replay", "d+", "--save", SAVE]);
    assert_eq!(moved["current_craft"], partial["current_craft"]);
    let finished = crt.replay(&["--load", SAVE, "--replay", "+a+>", "--save", SAVE]);
    // Thirteen sticks weigh 22.1 kg and fill 16.25 l, more than hands can
    // hold at full speed (5 kg and 10 l). BN's
    // workbench_crafting_speed_multiplier (src/crafting.cpp), run by itself
    // on these numbers, gives 0.9824367: 63,515.5 moves instead of 62,400.
    let left = finished["craft_report"]["moves"].as_f64().unwrap();
    assert!((left - (63_515.5 - 60_000.)).abs() < 10., "{left}");
    assert_eq!(finished["training"]["skills"]["fabrication"], 1);
    assert!(finished["current_craft"].is_null());
    let items = finished["craft_report"]["produced"].as_array().unwrap();
    assert_eq!(items.len(), 13);
    for id in items {
        let product = instance(&finished, id.as_u64().unwrap());
        assert_eq!(product["id"], "pointy_stick");
        assert_eq!(product["position"], finished["player"]);
    }
    assert_eq!(finished, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        finished,
        crt.replay(&["--campaign", "--replay", "^+/pointy_stick.*13.da+>"])
    );
}

/// A cancelled job must return its sticks. The heater pays for the meal and
/// the meat stops to rot when the work starts, not when it ends. Continue in
/// the same slot to exercise the history check before overwriting it.
#[test]
fn abandon_before_boiling_and_cooking_preserves_charge_counts() {
    let crt = Sandbox::pinned("");
    let keys = "^+/pointy_stick.*13.+x+/water_clean.*2.";
    let water = crt.replay(&["--campaign", "--replay", keys, "--save", SAVE]);
    assert!(water["current_craft"].is_null());
    assert_eq!(water["elapsed_moves"], 107_210);
    let sticks = water["item_instances"].as_array().unwrap().iter();
    assert_eq!(sticks.filter(|it| it["id"] == "stick").count(), 13);
    assert_eq!(instance(&water, 57)["battery"]["charges"], 94);
    assert_eq!(instance(&water, 58)["contents"]["charges"], 2);
    assert_eq!(instance(&water, 58)["contents"]["id"], "water_clean");
    assert_ne!(instance(&water, 58)["contents"]["instance"], 59);
    let pending = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        "+/meat_cooked..",
        "--save",
        SAVE,
    ]);
    assert_eq!(pending["current_craft"]["worked"], 60_000);
    assert_eq!(instance(&pending, 57)["battery"]["charges"], 87);
    let cooked = crt.replay(&["--load", SAVE, "--replay", "+>", "--save", SAVE]);
    let product = cooked["craft_report"]["produced"][0].as_u64().unwrap();
    assert_eq!(instance(&cooked, product)["id"], "meat_cooked");
    // The raw meat aged until the work started. Cooked meat keeps twice as
    // long, so its equivalent age doubles.
    let mut raw = water["item_instances"].as_array().unwrap().iter();
    let raw = raw.find(|it| it["id"] == "meat").unwrap();
    let age = raw["food"]["age_seconds"].as_u64().unwrap();
    assert!(age > 0);
    assert_eq!(instance(&cooked, product)["food"]["age_seconds"], 2 * age);
    assert_eq!(instance(&cooked, 57)["battery"]["charges"], 87);
    assert_eq!(cooked, crt.replay(&["--load", SAVE, "--replay", ""]));
    let full = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        &format!(",58!,{product}!"),
        "--save",
        SAVE,
    ]);
    assert_eq!(instance(&full, product)["id"], "meat_cooked");
    assert!(full["needs"]["bloated_seconds"].as_u64().unwrap() > 0);
    let meal = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        &format!("~2,{product}!"),
        "--save",
        SAVE,
    ]);
    assert_eq!(instance(&meal, 58)["contents"]["charges"], 1);
    assert!(meal["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .all(|i| i["instance"] != product));
    assert_eq!(meal, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Read real chapters and disassemble the only copy. BN teaches a cookbook's
/// dishes by the level before each chapter, so the fourth chapter teaches
/// them. A learned recipe must still be searchable when the book is paper.
#[test]
fn reading_teaches_a_recipe_that_outlives_the_book() {
    let crt = Sandbox::new("");
    let unread = crt.replay(&["--campaign", "--replay", "+/mayonnaise."]);
    assert_eq!(unread["crafting"]["matches"], 0);
    let chapters = ",56b,56b,56b,56b";
    let read = crt.replay(&["--campaign", "--replay", chapters, "--save", SAVE]);
    assert_eq!(
        read["learned_recipes"],
        json!([
            "fried_tripe",
            "grilled_sweetbread",
            "humble_pie",
            "jam_fruit",
            "macaroni_helper",
            "mayonnaise",
            "stewed_tripe"
        ])
    );
    assert_eq!(read["work_report"]["practice"], 39);
    let recovered = crt.replay(&["--load", SAVE, "--replay", ",56z", "--save", SAVE]);
    let first = recovered["work_report"]["produced"][0].as_u64().unwrap();
    assert_eq!(instance(&recovered, first)["id"], "paper");
    assert_eq!(recovered["elapsed_moves"], 240_800);
    let learned = crt.replay(&["--load", SAVE, "--replay", "+/mayonnaise.", "--save", SAVE]);
    assert_eq!(learned["crafting"]["recipe"], "mayonnaise");
    assert_eq!(learned, crt.replay(&["--load", SAVE, "--replay", ""]));
    crt.reject(&["--load", SAVE, "--replay", "+,56b"]);
}

/// Always wear a bat on contact. After returning to the shelf, check
/// the charged kit and the exact copy. With no fabrication skill the
/// loaded bat recipe gives a neutral attempt on the default stream.
#[test]
fn mend_a_weapon_damaged_by_real_combat() {
    let crt = Sandbox::pinned("");
    let route = "aeddva ssssssswwwwww";
    let old = crt.replay(&[
        "--campaign",
        "--weapon-wear",
        "always",
        "--replay",
        route,
        "--save",
        SAVE,
    ]);
    assert_eq!(instance(&old, 2)["weapon_condition"]["damage"], 2);
    let paused = crt.replay(&["--load", SAVE, "--replay", ";2m", "--save", SAVE]);
    assert_eq!(paused["work_report"]["remaining"], 906);
    assert_eq!(paused["work_report"]["moves"], 94);
    assert_eq!(instance(&paused, 66)["tool_charges"], 50);
    assert_eq!(instance(&paused, 60)["id"], "splinter");
    assert_eq!(paused, crt.replay(&["--load", SAVE, "--replay", ""]));
    let resume = ";2m;2m;2m";
    let new = crt.replay(&["--load", SAVE, "--replay", resume, "--save", SAVE]);
    assert_eq!(
        new["elapsed_moves"].as_u64().unwrap() - old["elapsed_moves"].as_u64().unwrap(),
        1000
    );
    assert_eq!(instance(&new, 2)["weapon_condition"]["damage"], 2);
    assert_eq!(instance(&new, 2)["equipped"], true);
    assert_eq!(instance(&new, 66)["tool_charges"], 45);
    assert_eq!(new["work_report"]["consumption"]["components"], json!([]));
    let repair = &new["work_report"]["repair"];
    assert_eq!(repair["outcome"], "unchanged");
    assert_eq!(repair["chance"]["success"], 0);
    assert_eq!(repair["chance"]["damage"], 540);
    assert_eq!(repair["chance"]["material"], "splinter");
    assert_eq!(new, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        new,
        crt.replay(&[
            "--campaign",
            "--weapon-wear",
            "always",
            "--replay",
            &format!("{route};2m{resume}")
        ])
    );
}

/// The catalog command and live search must agree on the available
/// recipe. A genuine v0.24 character keeps the older rules on restart.
#[test]
fn queries_and_previous_skill_sheet_use_the_right_revision() {
    let crt = Sandbox::pinned("");
    assert_eq!(crt.success(&["--list-recipes"]).lines().count(), 3235);
    let recipe = crt.replay(&["--recipe-info", "water_clean"]);
    assert_eq!(recipe["time_moves"], 30_000);
    assert_eq!(recipe["requirements"]["qualities"][0][0]["id"], "BOIL");
    for args in [
        vec!["--recipe-info", "missing"],
        vec!["--campaign", "--list-recipes"],
        vec!["--survival", "--replay", "+"],
        vec!["--campaign", "--replay", "+/pointy_stick.*0."],
    ] {
        crt.reject(&args);
    }
    fs::write(
        crt.dir.join(SAVE),
        include_bytes!("fixtures/skills-024.json"),
    )
    .unwrap();
    let start = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(start["character_page"], 2);
    assert!(start.get("current_craft").is_none());
    let shot = crt.replay(&["--load", SAVE, "--replay", "%*d+.", "--save", SAVE]);
    assert_eq!(shot["equipment"]["ranged"]["rounds"], 29);
    crt.reject(&["--load", SAVE, "--replay", "+"]);
    assert_eq!(shot, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Carry the actual inputs across a process boundary. Dismantling the
/// garment must issue four new rag ids and replay exactly from the start.
#[test]
fn recovered_components_survive_the_campaign_checkpoint() {
    let crt = Sandbox::pinned("");
    let make = "+/loincloth..";
    let made = crt.replay(&["--campaign", "--replay", make, "--save", SAVE]);
    let id = made["craft_report"]["produced"][0].as_u64().unwrap();
    assert_eq!(instance(&made, id)["crafted_from"], "loincloth");
    assert_eq!(instance(&made, id)["armor"]["alterations"]["fitted"], true);
    let keys = format!(",{id}z");
    let recovered = crt.replay(&["--load", SAVE, "--replay", &keys, "--save", SAVE]);
    let report = &recovered["work_report"];
    assert_eq!(report["recovery"]["from_craft"], true);
    let parts = report["produced"].as_array().unwrap();
    assert_eq!(parts.len(), 4);
    for part in parts {
        let part = part.as_u64().unwrap();
        assert!(part > id);
        assert_eq!(instance(&recovered, part)["id"], "rag");
    }
    assert_eq!(recovered, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        recovered,
        crt.replay(&["--campaign", "--replay", &format!("{make}{keys}")])
    );
}

/// Fit one of two loose garments. A fresh process must restore only
/// that copy's fit, plus the exact thread and fabric paid.
#[test]
fn fitting_a_loose_garment_preserves_its_identity_across_restarts() {
    let crt = Sandbox::pinned("");
    let setup = ["--campaign", "--seed", "61", "--shelter-item", "loincloth"];
    let fitted = crt.replay(&[&setup[..], &["--replay", ",12m", "--save", SAVE]].concat());
    // Both copies retain the type's OVERSIZE flag. BN ignores sizing
    // for unencumbering garments even after the physical copy is fitted.
    for (id, fit) in [(12, true), (13, false)] {
        let armor = &instance(&fitted, id)["armor"];
        assert_eq!(
            armor["alterations"],
            json!({"fitted":fit,"reinforced":false,"size":"oversize"})
        );
        assert_eq!(armor["encumbrance"], 0);
        assert!(armor.get("size_multiplier").is_none());
    }
    let report = &fitted["work_report"];
    assert_eq!(report["repair"]["outcome"], "refitted");
    assert_eq!(report["repair"]["chance"]["success"], 200);
    assert_eq!(report["repair"]["chance"]["tailoring"]["moves"], 1000);
    assert_eq!(report["consumption"]["components"][0]["kind"], "rag");
    assert_eq!(report["consumption"]["components"][0]["count"], 1);
    assert_eq!(instance(&fitted, 44)["tool_charges"], 49);
    assert_eq!(fitted, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        fitted,
        crt.replay(&[&setup[..], &["--replay", ",12m"]].concat())
    );
}

/// The BN character file can disappear after import. Use the real inventory
/// key twice across processes and keep the same hoodie's size and work report.
#[test]
fn native_hoodie_refit_and_resize_survive_replacing_the_same_slot() {
    let crt = Sandbox::new("");
    let raw = json!({"turn":90062,"player":{
        "name":"Tailor","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":7654,
        "skills":{"tailor":{"level":6}},"mutations":{"SMALL2":{}},
        "worn":[{"typeid":"hoodie"}]
    }});
    let path = "tailor.sav";
    fs::write(crt.dir.join(path), format!("# version 30\n{raw}")).unwrap();
    let start = crt.replay(&[
        "--seed",
        "388",
        "--import-bn",
        path,
        "--replay",
        "",
        "--save",
        SAVE,
    ]);
    let shirt = start["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["equipped"] == true && it["id"] == "hoodie")
        .unwrap();
    assert_eq!(shirt["armor"]["encumbrance"], 24);
    assert_eq!(shirt["armor"]["size_multiplier"], 2);
    let id = shirt["instance"].as_u64().unwrap();
    fs::remove_file(crt.dir.join(path)).unwrap();
    let keys = format!(";{id}m");
    for (outcome, enc) in [("refitted", 12), ("downsized", 6)] {
        let result = crt.replay(&["--load", SAVE, "--replay", &keys, "--save", SAVE]);
        let repair = &result["work_report"]["repair"];
        assert_eq!(repair["outcome"], outcome);
        assert_eq!(repair["chance"]["tailoring"]["after"], enc);
        assert_eq!(instance(&result, id)["armor"]["encumbrance"], enc);
        assert_eq!(result, crt.replay(&["--load", SAVE, "--replay", ""]));
    }
    let final_state = crt.replay(&["--load", SAVE, "--replay", ""]);
    assert_eq!(
        instance(&final_state, id)["armor"]["alterations"]["size"],
        "undersize"
    );
}
