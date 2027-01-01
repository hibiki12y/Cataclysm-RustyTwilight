//! Inspect real portions, metabolic ticks and the sleep panel across processes.

use super::*;

/// Stop at the sleep prompt after an eight-hour fast and two servings.
/// Both the digestive rolls and early wake-up must survive reloading.
#[test]
fn a_meal_and_a_pending_sleep_resume_at_the_next_tick() {
    let crt = Sandbox::pinned("");
    let meal = crt.replay(&["--campaign", "--replay", "~8,14!,17!~z", "--save", SAVE]);
    assert_eq!(meal["elapsed_moves"], 2_880_500);
    assert_eq!(meal["waiting"], true);
    assert_eq!(meal["sleeping"], true);
    let needs = &meal["needs"];
    assert_eq!(needs["fatigue"], 96);
    assert_eq!(needs["sleep_deprivation"], 480);
    assert_eq!(needs["stomach_kcal"], 280);
    assert_eq!(needs["stored_kcal"], 16569);
    assert_eq!(needs["thirst"], 50);
    let water = instance(&meal, 14);
    assert_eq!(water["contents"]["instance"], 15);
    assert_eq!(water["contents"]["charges"], 5);
    assert_eq!(water["weight_mg"], 1_405_000);
    assert_eq!(instance(&meal, 17)["food"]["portions"], 7);
    assert_eq!(instance(&meal, 17)["weight_mg"], 392_000);
    let rested = crt.replay(&["--load", SAVE, "--replay", "8", "--save", SAVE]);
    assert_eq!(rested["elapsed_moves"], 4_320_000);
    assert_eq!(rested["clock"]["hour"], 20);
    assert_eq!(rested["needs"]["fatigue"], 0);
    assert_eq!(rested["needs"]["sleep_deprivation"], 0);
    assert_eq!(rested["needs"]["stomach_kcal"], 0);
    assert_eq!(rested["needs"]["stored_kcal"], 16439);
    assert_eq!(rested["needs"]["thirst"], 98);
    assert_eq!(
        rested,
        crt.replay(&["--campaign", "--replay", "~8,14!,17!~z8"])
    );
    assert_eq!(rested, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Stop at the sleep prompt after a day of fasting and two servings. A
/// survivor tired enough falls asleep, and the digestive rolls and the eight
/// hours of sleep must survive reloading. The wait needs a day without a
/// zombie in the shelter. With the usual seed one sees the resident through
/// the north window at ten, breaks in, and ends the wait. BN 4852a1b25e gives
/// the same sight in this room (`Creature::sees` of the zombie and of the
/// survivor in the corner), so the seed is another one here.
#[test]
fn a_tired_survivor_sleeps_eight_hours_across_a_save() {
    let crt = Sandbox::new("");
    let meal = crt.replay(&[
        "--campaign",
        "--seed",
        "1",
        "--replay",
        "~8,14!,17!ssddd~7~z",
        "--save",
        SAVE,
    ]);
    assert_eq!(meal["elapsed_moves"], 11_521_000);
    assert_eq!(meal["waiting"], true);
    assert_eq!(meal["sleeping"], true);
    let needs = &meal["needs"];
    assert_eq!(needs["fatigue"], 384);
    assert_eq!(needs["sleep_deprivation"], 1920);
    assert_eq!(needs["stomach_kcal"], 0);
    assert_eq!(needs["stored_kcal"], 14349);
    // SM_START_THIRST = 25 (#203) starts new survivors at thirst 1 (Hydrated)
    // on unpinned current waves (+1 over pre-wave-25 338 / 434).
    assert_eq!(needs["thirst"], 339);
    let water = instance(&meal, 14);
    assert_eq!(water["contents"]["instance"], 15);
    assert_eq!(water["contents"]["charges"], 5);
    assert_eq!(water["weight_mg"], 1_405_000);
    assert_eq!(instance(&meal, 17)["food"]["portions"], 7);
    assert_eq!(instance(&meal, 17)["weight_mg"], 392_000);
    let rested = crt.replay(&["--load", SAVE, "--replay", "8", "--save", SAVE]);
    assert_eq!(rested["elapsed_moves"], 14_401_000);
    assert_eq!(rested["clock"]["hour"], 0);
    assert_eq!(rested["needs"]["fatigue"], 192);
    assert_eq!(rested["needs"]["sleep_deprivation"], 480);
    assert_eq!(rested["needs"]["stomach_kcal"], 0);
    assert_eq!(rested["needs"]["stored_kcal"], 13514);
    assert_eq!(rested["needs"]["thirst"], 435);
    assert_eq!(
        rested,
        crt.replay(&[
            "--campaign",
            "--seed",
            "1",
            "--replay",
            "~8,14!,17!ssddd~7~z8"
        ])
    );
    assert_eq!(rested, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A refused serving must cost no time and leave the pack intact.
/// Check the carried canteen separately from the adjacent food pile.
#[test]
fn refused_food_and_carried_drinks_preserve_physical_ids() {
    let crt = Sandbox::pinned("");
    let full = crt.replay(&["--campaign", "--replay", ",17!,17!", "--save", SAVE]);
    assert_eq!(full["elapsed_moves"], 250);
    assert_eq!(instance(&full, 17)["food"]["portions"], 7);
    assert_eq!(full, crt.replay(&["--load", SAVE, "--replay", ""]));
    let carried = crt.replay(&["--load", SAVE, "--replay", "rw;14!"]);
    assert_eq!(carried["elapsed_moves"], 350);
    assert_eq!(carried["load"]["speed"], 100);
    assert!(instance(&carried, 51)["position"].is_array());
    assert_eq!(instance(&carried, 14)["position"], Value::Null);
    assert_eq!(instance(&carried, 14)["food"]["id"], 15);
    assert_eq!(instance(&carried, 14)["contents"]["charges"], 5);
    let milk = crt.replay(&[
        "--campaign",
        "--shelter-item",
        "milk",
        "--start-day",
        "45",
        "--seed",
        "42",
        "--replay",
        "~7~7.",
        "--save",
        SAVE,
    ]);
    let refused = crt.replay(&["--load", SAVE, "--replay", ",12!"]);
    assert_eq!(refused["elapsed_moves"], milk["elapsed_moves"]);
    for id in [12, 13] {
        assert_eq!(instance(&refused, id)["food"]["freshness"], "rotten");
        assert_eq!(instance(&refused, id), instance(&milk, id));
    }
}

/// Dehydration on the fifth day stops a requested 24-hour wait exactly
/// at the lethal tick. A second process can inspect the same death.
#[test]
fn dehydration_stops_time_and_survives_reload() {
    let crt = Sandbox::pinned("");
    let alive = crt.replay(&["--campaign", "--replay", "~7~7~7~7", "--save", SAVE]);
    assert_eq!(alive["needs"]["thirst"], 1152);
    let dead = crt.replay(&["--load", SAVE, "--replay", "~7", "--save", SAVE]);
    assert_eq!(dead["phase"], "dead");
    assert_eq!(dead["hp"], 0);
    assert_eq!(dead["needs"]["death"], "dehydration");
    assert_eq!(dead["elapsed_moves"], 36_000_000);
    assert_eq!(dead, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(dead, crt.replay(&["--campaign", "--replay", "~7~7~7~7~7"]));
}

/// Dehydration on the fifth day stops a requested 24-hour wait exactly
/// at the lethal tick. Naps of sleep debt end some of the waits early. A
/// second process can inspect the same death. The seed is that of
/// `a_tired_survivor_sleeps_eight_hours_across_a_save`, for the same reason.
/// Rules are pinned to 0.220.0 because BN's 2.0x default monster evolution
/// (from 0.221.0, `UI_WORLD_SETUP`) leaves a wandering zombie in sight on day 4.
#[test]
fn dehydration_comes_through_the_naps_of_sleep_debt() {
    let crt = Sandbox::new("");
    let eleven = format!("ssddd{}", "~7".repeat(11));
    let twelve = format!("ssddd{}", "~7".repeat(12));
    let alive = crt.replay(&[
        "--campaign",
        "--seed",
        "1",
        "--rules",
        "0.220.0",
        "--replay",
        &eleven,
        "--save",
        SAVE,
    ]);
    assert_eq!(alive["needs"]["thirst"], 1084);
    let dead = crt.replay(&["--load", SAVE, "--replay", "~7", "--save", SAVE]);
    assert_eq!(dead["phase"], "dead");
    assert_eq!(dead["hp"], 0);
    assert_eq!(dead["needs"]["death"], "dehydration");
    assert_eq!(dead["elapsed_moves"], 36_000_000);
    assert_eq!(dead, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        dead,
        crt.replay(&[
            "--campaign",
            "--seed",
            "1",
            "--rules",
            "0.220.0",
            "--replay",
            &twelve
        ])
    );
}

/// Re-saving an actual pre-metabolism game must not create rations,
/// retroactive thirst or a sleep option on its existing wait panel.
#[test]
fn an_old_sunset_keeps_the_original_rules_after_upgrade() {
    let crt = Sandbox::new("");
    fs::write(
        crt.dir.join(SAVE),
        include_bytes!("fixtures/sunset-021.json"),
    )
    .unwrap();
    let dusk = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(dusk["waiting"], true);
    assert!(dusk.get("needs").is_none());
    crt.reject(&["--load", SAVE, "--replay", "z8"]);
    let days = crt.replay(&["--load", SAVE, "--replay", "7~7~7", "--save", SAVE]);
    assert_eq!(days["clock"]["day"], 19);
    assert_eq!(days["clock"]["hour"], 20);
    assert_eq!(days["item_instances"], dusk["item_instances"]);
    assert!(days.get("needs").is_none());
    assert_eq!(days, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Follow one apple across a winter save. The selected serving remains
/// edible, while both the consumed hours and its food temperature persist.
#[test]
fn frozen_food_has_a_paused_countdown_across_processes() {
    let crt = Sandbox::pinned("");
    let winter = crt.replay(&[
        "--campaign",
        "--seed",
        "42",
        "--start-day",
        "105",
        "--replay",
        "~2,/apple.",
        "--save",
        SAVE,
    ]);
    let food = &instance(&winter, 16)["food"];
    assert_eq!(food["item"], "apple");
    assert_eq!(food["temperature"]["storage"], "ambient");
    assert!(food["temperature"]["temperature_c"].as_i64().unwrap() < 0);
    assert_eq!(food["temperature"]["rot_per_hour"], 0);
    assert_eq!(food["age_seconds"], 0);
    assert!(food["remaining_seconds"].is_null());
    assert_eq!(winter, crt.replay(&["--load", SAVE, "--replay", ""]));
    let eaten = crt.replay(&["--load", SAVE, "--replay", "!"]);
    assert_eq!(eaten["needs"]["stomach_kcal"], 95);
}
