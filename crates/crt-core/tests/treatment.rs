//! Splints, medicine on the body and cauterizing, on the real data of BN.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    Action, BodyPart, BodyPart::*, Catalog, Item, MapSpec, Outcome, Point, Survivor, UseDenial,
    Wave, World,
};
use serde_json::{json, Value};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn blank() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap()
}

fn patient(wave: Wave) -> World<'static> {
    let mut w = blank();
    w.enable_wave(wave).unwrap();
    w.seed_combat(7);
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w
}

fn new_patient() -> World<'static> {
    patient(Wave::CURRENT)
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(state: &Value, wave: Wave) -> anyhow::Result<World<'static>> {
    let mut fresh = patient(wave);
    let state = serde_json::from_value(state.clone())?;
    fresh.restore_snapshot(&state, |_| unreachable!())?;
    Ok(fresh)
}

/// The place of a part in the saved list.
fn place(part: BodyPart) -> usize {
    BodyPart::MAIN.iter().position(|&p| p == part).unwrap()
}

/// Set fields of one saved body part and load the game again.
fn wounded(w: &World<'_>, part: BodyPart, fields: Value) -> World<'static> {
    let mut state = save(w);
    let target = &mut state["injuries"]["parts"][place(part)];
    for (key, value) in fields.as_object().unwrap() {
        target[key] = value.clone();
    }
    let hp = |i: usize| state["injuries"]["parts"][i]["hp"].as_u64().unwrap();
    let vital = hp(place(Head)).min(hp(place(Torso)));
    state["hp"] = json!((vital * 100).div_ceil(84));
    load(&state, w.wave().unwrap()).unwrap()
}

fn carry(w: &mut World<'_>, id: &str) -> u64 {
    let item = w.place_single_by_id(Point { x: 1, y: 0 }, id).unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(item)),
        Outcome::PickedUp(_)
    ));
    item
}

fn give(w: &mut World<'_>, id: &str) -> u64 {
    let kind = data().item_kind(id).unwrap();
    w.give_starting_item(kind).unwrap()
}

fn row(w: &World<'_>, id: u64) -> (usize, Option<UseDenial>) {
    let row = w.item_uses().into_iter().find(|u| u.item == id).unwrap();
    (row.slot, row.denial)
}

fn part(w: &World<'_>, part: BodyPart) -> Value {
    save(w)["injuries"]["parts"][place(part)].clone()
}

/// What: bandages from the use menu stop bleeding and leave a dressing whose
/// time and counter come from the item. Why: BN's heal_actor gives no instant
/// HP and no infection chance for the real items. How: use one on a bleeding
/// arm and read the arm, the pack and the clock.
#[test]
fn bandages_dress_the_wound_with_their_own_numbers() {
    let w = new_patient();
    let mut w = wounded(
        &w,
        ArmL,
        json!({"hp": 30, "bleeding": 3, "bleed_seconds": 100}),
    );
    let pack = carry(&mut w, "bandages");
    let charges = w.count(Item::Bandage);
    let (slot, denial) = row(&w, pack);
    assert_eq!(denial, None);
    let before = w.elapsed_moves();
    let report = w.use_item(pack, slot).unwrap();
    let care = report.care.unwrap();
    assert_eq!(
        (care.part, care.gained, care.bandage, care.disinfect),
        (ArmL, 0, 4, 0)
    );
    assert_eq!(care.infection, None);
    assert_eq!(care.bleed, Some(true));
    let moves = w.elapsed_moves() - before;
    assert_eq!(moves, u64::from(report.moves));
    let arm = part(&w, ArmL);
    let seconds = arm["bandage_seconds"].as_u64().unwrap();
    assert_eq!(seconds, 86_400 - moves / 100);
    assert_eq!(arm["damage_bandaged"], 54);
    assert_eq!(arm["hp"], 30);
    assert_eq!(w.count(Item::Bandage), charges - 1);
    // The same state comes back from a save.
    assert_eq!(save(&load(&save(&w), Wave::CURRENT).unwrap()), save(&w));
}

/// What: a remedy is refused when no part would gain from it. Why: BN asks for
/// a wound that the item can treat. How: quikclot on a damaged arm without
/// bleeding changes nothing; disinfectant accepts the same arm.
#[test]
fn a_remedy_needs_a_part_that_it_can_help() {
    let w = new_patient();
    let mut w = wounded(&w, ArmL, json!({"hp": 30}));
    let quikclot = carry(&mut w, "quikclot");
    let flask = carry(&mut w, "disinfectant");
    let (slot, denial) = row(&w, quikclot);
    assert_eq!(denial, Some(UseDenial::NoPartHelped));
    let before = save(&w);
    assert!(w.use_item(quikclot, slot).is_err());
    assert_eq!(save(&w), before);
    let (slot, denial) = row(&w, flask);
    assert_eq!(denial, None);
    w.use_item(flask, slot).unwrap();
    assert_eq!(part(&w, ArmL)["damage_disinfected"], 54);
    assert!(part(&w, ArmL)["disinfected_seconds"].as_u64().unwrap() > 86_000);
}

/// What: the preselected part follows BN's scores and a chosen part is used.
/// Why: bleeding outranks damage for bandages, a bite for disinfectant. How:
/// a bleeding arm, a hurt head and a bitten leg.
#[test]
fn the_part_is_chosen_as_bn_chooses_it() {
    let w = new_patient();
    let w = wounded(&w, ArmL, json!({"bleeding": 3, "bleed_seconds": 100}));
    let w = wounded(&w, Head, json!({"hp": 44}));
    let mut w = wounded(&w, LegR, json!({"bitten": true, "wound_seconds": 10}));
    let pack = carry(&mut w, "bandages");
    let flask = carry(&mut w, "disinfectant");
    let bandages = w.use_action(pack, row(&w, pack).0).unwrap().1;
    let disinfectant = w.use_action(flask, row(&w, flask).0).unwrap().1;
    assert_eq!(w.remedy_choice(&bandages.rule), Some(ArmL));
    assert_eq!(w.remedy_choice(&disinfectant.rule), Some(LegR));
    let slot = row(&w, pack).0;
    let report = w.use_item_on(pack, slot, Some(Head)).unwrap();
    assert_eq!(report.care.unwrap().part, Head);
    assert_eq!(part(&w, Head)["damage_bandaged"], 40);
}

/// What: BN's healing_rate_medicine, pinned by the native capture: 16 HP per
/// day on an arm and 12 on the torso with both dressings of level 4. Why: two
/// dressings heal twice as fast as their sum. How: ask the rules of the data.
#[test]
fn both_dressings_heal_twice_their_sum() {
    let rules = data().dressing_rules();
    let left = Some(86_399);
    assert_eq!(rules.rate_x100(ArmL, left, None), 400);
    assert_eq!(rules.rate_x100(Head, left, None), 300);
    assert_eq!(rules.rate_x100(ArmL, left, left), 1600);
    assert_eq!(rules.rate_x100(Torso, left, left), 1200);
}

/// What: cauterizing with a soldering iron stops bleeding, burns for 2 HP,
/// gives 16 pain and takes one charge. Why: BN's cauterize_actor, measured in
/// the native capture. How: burn a bleeding leg; without a wound it is refused.
#[test]
fn cauterizing_burns_the_wound_shut() {
    let w = new_patient();
    let mut w = wounded(&w, LegL, json!({"bleeding": 3, "bleed_seconds": 100}));
    let iron = give(&mut w, "soldering_iron");
    let cell = give(&mut w, "light_battery_cell");
    w.set_initial_charge(cell, 0).unwrap();
    let (slot, denial) = row(&w, iron);
    assert_eq!(denial, Some(UseDenial::NeedsCharges(1)), "an empty cell");
    w.set_initial_charge(cell, 5).unwrap();
    assert_eq!(row(&w, iron).1, None);
    let report = w.use_item(iron, slot).unwrap();
    assert_eq!(report.care.unwrap().part, LegL);
    let leg = part(&w, LegL);
    assert_eq!(
        (leg["hp"].as_u64(), leg["bleeding"].as_u64()),
        (Some(82), Some(0))
    );
    assert_eq!(w.injuries().unwrap().pain(), 16);
    assert_eq!(w.battery(cell).unwrap().charges, 4);
    assert_eq!(row(&w, iron).1, Some(UseDenial::NoWound));
}

/// What: a splint is worn only on a broken limb, the right one first, and adds
/// encumbrance there. Why: BN's splint rules. How: try it on a healthy body,
/// then with two broken arms, take it off and save while it is on.
#[test]
fn a_splint_goes_on_a_broken_limb() {
    let mut w = new_patient();
    let splint = carry(&mut w, "arm_splint");
    assert_eq!(w.apply(Action::ToggleInstance(splint)), Outcome::Blocked);
    let broken = json!({"hp": 0, "fractured": true});
    let w = wounded(&w, ArmL, broken.clone());
    let mut w = wounded(&w, ArmR, broken);
    let before = w.elapsed_moves();
    assert!(matches!(
        w.apply(Action::ToggleInstance(splint)),
        Outcome::Worn(_)
    ));
    assert_eq!(w.elapsed_moves() - before, 700);
    assert_eq!(w.splints(), &[(splint, ArmR)]);
    assert!(w.splinted(ArmR) && !w.splinted(ArmL));
    let mut loaded = load(&save(&w), Wave::CURRENT).unwrap();
    assert_eq!(loaded.splints(), &[(splint, ArmR)]);
    assert_eq!(save(&loaded), save(&w));
    let before = loaded.elapsed_moves();
    assert!(matches!(
        loaded.apply(Action::ToggleInstance(splint)),
        Outcome::Removed(_)
    ));
    assert_eq!(loaded.elapsed_moves() - before, 250);
    assert!(loaded.splints().is_empty());
}

/// What: a splinted broken limb heals by medicine at the full rate, one
/// without a splint at a quarter. Why: this is BN's mending factor. How: both
/// arms at 0 HP with two dressings, a splint on the right, many hours later.
#[test]
fn only_a_splint_gives_a_broken_arm_the_full_rate() {
    let mut w = new_patient();
    let splint = carry(&mut w, "arm_splint");
    let arm = json!({"hp": 0, "fractured": true, "bandaged": true,
        "bandage_seconds": 345_600, "damage_bandaged": 84,
        "disinfected_seconds": 345_600, "damage_disinfected": 84});
    let w = wounded(&w, ArmL, arm.clone());
    let mut w = wounded(&w, ArmR, arm);
    assert!(matches!(
        w.apply(Action::ToggleInstance(splint)),
        Outcome::Worn(_)
    ));
    w.advance_time(86_400 * 100).unwrap();
    let hp = |p| part(&w, p)["hp"].as_u64().unwrap();
    let (right, left) = (hp(ArmR), hp(ArmL));
    assert!(right >= 20 && left >= 1, "{right} {left}");
    assert!(right > left * 3, "{right} {left}");
    // The point of midnight heals, but no medicine is charged for it.
    assert_eq!(part(&w, ArmR)["damage_bandaged"].as_u64(), Some(85 - right));
}

/// What: without any healing a damaged part still gains 1 HP at midnight, a
/// broken one too. Why: BN's enforce_minimum_healing. How: wait one day.
#[test]
fn a_day_without_healing_gives_one_point() {
    let w = new_patient();
    let w = wounded(&w, ArmL, json!({"hp": 50}));
    let mut w = wounded(&w, LegR, json!({"hp": 0, "fractured": true}));
    w.advance_time(86_400 * 100).unwrap();
    assert_eq!(part(&w, ArmL)["hp"], 51);
    assert_eq!(part(&w, LegR)["hp"], 1);
    assert_eq!(part(&w, LegR)["fractured"], true);
}

/// What: a campaign of release 0.209.0 keeps its rules. Why: released games
/// must replay. How: it has no remedy rows, no midnight point and no new keys.
#[test]
fn an_older_campaign_is_unchanged() {
    let older = Wave::of_release("0.209.0").unwrap();
    let w = patient(older);
    let mut w = wounded(&w, ArmL, json!({"hp": 50}));
    let pack = carry(&mut w, "bandages");
    let iron = carry(&mut w, "soldering_iron");
    let splint = carry(&mut w, "arm_splint");
    assert!(w
        .item_uses()
        .iter()
        .all(|u| u.item != pack && u.item != iron));
    assert_eq!(w.apply(Action::ToggleInstance(splint)), Outcome::Blocked);
    w.advance_time(86_400 * 100).unwrap();
    assert_eq!(part(&w, ArmL)["hp"], 50);
    let text = save(&w).to_string();
    for key in ["disinfected", "damage_bandaged", "mended", "splints"] {
        assert!(!text.contains(key), "{key}");
    }
}

/// What: a damaged save is refused. Why: restore must not accept states that
/// no game reaches. How: change one value of a good state at a time.
#[test]
fn impossible_treatment_state_is_refused() {
    let w = new_patient();
    let good = save(&w);
    for (key, value) in [
        ("disinfected_seconds", json!(345_601)),
        ("damage_disinfected", json!(5)),
        ("damage_bandaged", json!(5)),
    ] {
        let mut bad = good.clone();
        bad["injuries"]["parts"][0][key] = value;
        assert!(load(&bad, Wave::CURRENT).is_err(), "{key}");
    }
    let mut bad = good.clone();
    bad["injuries"]["mended"] = json!(64);
    assert!(load(&bad, Wave::CURRENT).is_err());
}

/// A BN survivor with a broken, splinted and disinfected right arm.
fn bn_character(effects: Value, worn: Value, hp: u16, hp_max: u16, counter: i64) -> Value {
    let mut body = serde_json::Map::new();
    for name in ["torso", "head", "arm_l", "arm_r", "leg_l", "leg_r"] {
        body.insert(name.into(), json!({"hp_cur": hp_max, "hp_max": hp_max}));
    }
    body["arm_r"] = json!({"hp_cur": hp, "hp_max": hp_max, "damage_disinfected": counter});
    json!({"turn": 43_300, "player": {
        "name": "Splint", "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
        "stamina": 8000, "body": body, "effects": effects, "worn": worn
    }})
}

fn bn_effect(id: &str, seconds: i64, intensity: u16) -> Value {
    json!({"5": {"eff_type": id, "bp": 5, "duration": seconds, "intensity": intensity,
        "permanent": id == "disabled"}})
}

fn parse(raw: &Value) -> crt_core::BnSave {
    crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap()
}

/// What: import keeps a broken limb, its splint and its disinfection. Why: an
/// imported character goes on healing as in BN. How: BN's body pools are twice
/// those of CRT, so HP and the counter are scaled; an older import is refused.
#[test]
fn an_imported_splint_and_disinfection_go_on() {
    let effects = json!({
        "disabled": bn_effect("disabled", 1, 1),
        "disinfected": bn_effect("disinfected", 43_200, 3),
    });
    let worn = json!([{"typeid": "arm_splint", "item_vars": {"lateral": "2"}}]);
    for (hp, hp_max, counter) in [(30, 84, 54), (60, 168, 108)] {
        let raw = bn_character(effects.clone(), worn.clone(), hp, hp_max, counter);
        let save = parse(&raw);
        let mut w = blank();
        w.import_bn_save(&save).unwrap();
        let arm = part(&w, ArmR);
        assert_eq!(
            (&arm["hp"], &arm["fractured"], &arm["disinfected_seconds"]),
            (&json!(30), &json!(true), &json!(43_200))
        );
        assert_eq!(arm["damage_disinfected"], 54);
        assert!(w.splinted(ArmR));
        let mut again = blank();
        again.enable_wave(w.wave().unwrap()).unwrap();
        let text = serde_json::to_value(&save).unwrap();
        again
            .import_bn_save(&serde_json::from_value(text.clone()).unwrap())
            .unwrap();
        assert_eq!(save_of_import(&again), save_of_import(&w));
        let mut older = text;
        super::ailments::older::rewind(&mut older, "0.209.0");
        let older: crt_core::BnSave = serde_json::from_value(older).unwrap();
        assert!(blank().import_bn_save(&older).is_err());
    }
}

/// The hit points of a tough survivor come over as they are. Scaling them to
/// the pool without traits and back rounded twice, 57 of 100 to 58.
#[test]
fn an_imported_tough_survivor_keeps_the_hit_points() {
    for hp in 1..=100 {
        let mut raw = bn_character(json!({}), json!([]), hp, 100, 0);
        raw["player"]["traits"] = json!(["TOUGH"]);
        raw["player"]["mutations"] = json!({"TOUGH": {}});
        let mut w = blank();
        w.import_bn_save(&parse(&raw)).unwrap();
        let arm = part(&w, ArmR);
        assert_eq!((&arm["hp"], &arm["max_hp"]), (&json!(hp), &json!(100)));
    }
}

fn save_of_import(w: &World<'_>) -> Value {
    save(w)
}

/// What: values that BN can write are accepted and cut to the limits of CRT.
/// Why: an import never fails for them. How: huge and negative counters, a too
/// long effect, a splint without a side and a broken limb at full HP.
#[test]
fn odd_bn_treatment_values_are_accepted() {
    let broken = json!({"disabled": bn_effect("disabled", 0, 1)});
    let worn = json!([{"typeid": "arm_splint"}]);
    let import = |raw: Value| {
        let mut w = blank();
        w.import_bn_save(&parse(&raw)).unwrap();
        w
    };
    let w = import(bn_character(broken.clone(), worn.clone(), 30, 84, 0));
    assert_eq!(part(&w, ArmR)["fractured"], true);
    assert!(w.splinted(ArmR), "the broken arm gets the splint");
    let w = import(bn_character(broken, worn, 84, 84, 0));
    assert_eq!(part(&w, ArmR)["fractured"], false);
    let long = json!({"disinfected": bn_effect("disinfected", 400_000, 16)});
    let w = import(bn_character(long.clone(), json!([]), 30, 84, 99_999));
    assert_eq!(part(&w, ArmR)["disinfected_seconds"], 345_600);
    assert_eq!(part(&w, ArmR)["damage_disinfected"], 84);
    let w = import(bn_character(long, json!([]), 30, 84, -5));
    assert!(part(&w, ArmR).get("damage_disinfected").is_none());
    let gone = json!({"disinfected": bn_effect("disinfected", -21_600, 1)});
    let w = import(bn_character(gone, json!([]), 30, 84, 54));
    assert!(part(&w, ArmR).get("disinfected_seconds").is_none());
}

/// What: the wound screen and the use menu both refuse bandages under water.
/// Why: BN's heal_actor treats nobody under water or on a mount. How: stand in
/// deep water with a hurt arm and try both doors; nothing changes.
#[test]
fn no_door_dresses_a_wound_under_water() {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_water_cube"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    let pack = give(&mut w, "bandages");
    w.enable_mobility(0).unwrap();
    assert!(w.oxygen().is_some());
    assert_eq!(row(&w, pack).1, Some(UseDenial::Underwater));
    let charges = w.count(Item::Bandage);
    for action in [Action::Treat(ArmL), Action::Bandage] {
        assert_eq!(w.apply(action), Outcome::Blocked);
    }
    assert_eq!((w.count(Item::Bandage), w.elapsed_moves()), (charges, 0));
}

/// What: a burn that kills still ends the use and takes the battery charge.
/// Why: BN runs all steps of cauterize_effect after a deadly burn. How: burn a
/// bleeding torso at 2 HP with a soldering iron on a battery.
#[test]
fn a_deadly_burn_is_not_undone() {
    let w = new_patient();
    let mut w = wounded(
        &w,
        Torso,
        json!({"hp": 2, "bleeding": 3, "bleed_seconds": 100}),
    );
    let iron = give(&mut w, "soldering_iron");
    let cell = give(&mut w, "light_battery_cell");
    w.set_initial_charge(cell, 5).unwrap();
    let slot = row(&w, iron).0;
    w.use_item(iron, slot).unwrap();
    assert_eq!(w.hp(), 0);
    assert_eq!(w.battery(cell).unwrap().charges, 4);
}

/// What: a midnight that nothing else happens in still clears the marks of
/// natural healing. Why: BN's sums last one day; an old mark would take the
/// point of a later midnight. How: a whole survivor with all marks set waits a
/// day.
#[test]
fn a_quiet_midnight_clears_the_healing_marks() {
    let w = new_patient();
    let mut state = save(&w);
    state["injuries"]["mended"] = json!(63);
    let mut w = load(&state, Wave::CURRENT).unwrap();
    w.advance_time(86_400 * 100).unwrap();
    assert!(save(&w)["injuries"].get("mended").is_none());
}

/// What: a dressing gives the same treatment advice before and after a reload.
/// Why: a value that only restore computed changed the status line. How: age a
/// bandage for seven hours, then save and load.
#[test]
fn an_old_dressing_reads_the_same_after_a_reload() {
    let w = new_patient();
    let mut w = wounded(
        &w,
        ArmL,
        json!({"hp": 30, "bandaged": true, "bandage_seconds": 86_400}),
    );
    w.advance_time(7 * 3600 * 100).unwrap();
    let loaded = load(&save(&w), Wave::CURRENT).unwrap();
    let of = |w: &World<'_>| {
        let health = w.injuries().unwrap();
        (
            health.treatment_target(),
            health.part(ArmL).needs_treatment(),
        )
    };
    assert_eq!(of(&w), of(&loaded));
}

/// What: the daily rate counts a break without a splint as a quarter, and as
/// full with one. Why: the wound screen shows the real rate and BN's factor is
/// 0.25. How: one bandage of level 4 on a broken arm.
#[test]
fn a_break_without_a_splint_heals_at_a_quarter() {
    let w = new_patient();
    let mut w = wounded(
        &w,
        ArmR,
        json!({"hp": 0, "fractured": true, "bandaged": true, "bandage_seconds": 86_399}),
    );
    assert_eq!(w.medicine_per_day_x100(ArmR), Some(100));
    let splint = carry(&mut w, "arm_splint");
    assert!(matches!(
        w.apply(Action::ToggleInstance(splint)),
        Outcome::Worn(_)
    ));
    assert_eq!(w.medicine_per_day_x100(ArmR), Some(400));
}

/// What: a BN save may hold a splint in the hands; a worn one without a side
/// goes to the left limb. Why: BN can wield any item, and item::on_wear starts
/// on the left. How: import both.
#[test]
fn imported_splints_that_are_wielded_or_have_no_side() {
    let mut raw = bn_character(json!({}), json!([]), 84, 84, 0);
    raw["player"]["weapon"] = json!({"typeid": "arm_splint"});
    let mut w = blank();
    w.import_bn_save(&parse(&raw)).unwrap();
    assert!(w.splints().is_empty());
    let worn = json!([{"typeid": "arm_splint"}]);
    let raw = bn_character(json!({}), worn, 84, 84, 0);
    let mut w = blank();
    w.import_bn_save(&parse(&raw)).unwrap();
    assert_eq!(w.splints().iter().map(|s| s.1).collect::<Vec<_>>(), [ArmL]);
}

/// What: a changed normalized import with a counter on a bleeding is refused.
/// Why: only the two dressings have a healing counter. How: edit one wound.
#[test]
fn a_counter_belongs_to_a_dressing_only() {
    let effects = json!({"bleed": bn_effect("bleed", 100, 1)});
    let save = parse(&bn_character(effects, json!([]), 60, 84, 0));
    let mut text = serde_json::to_value(&save).unwrap();
    let mut edited = 0;
    edit_wounds(&mut text, &mut edited);
    assert_eq!(edited, 1);
    let bad: crt_core::BnSave = serde_json::from_value(text).unwrap();
    assert!(blank().import_bn_save(&bad).is_err());
}

fn edit_wounds(value: &mut Value, edited: &mut u32) {
    match value {
        Value::Object(map) => {
            if map.contains_key("part") && map.get("kind") == Some(&json!("bleed")) {
                map.insert("damage".into(), json!(5));
                *edited += 1;
            }
            map.values_mut().for_each(|v| edit_wounds(v, edited));
        }
        Value::Array(rows) => rows.iter_mut().for_each(|v| edit_wounds(v, edited)),
        _ => {}
    }
}

/// What: a remedy in a bottle shows its doses, and a use takes one. Why: the
/// number of bottles says nothing about them. How: pour antiseptic into a
/// bottle and use it from there.
#[test]
fn a_bottle_shows_its_doses() {
    let w = new_patient();
    let mut w = wounded(&w, ArmL, json!({"hp": 30}));
    let bottle = w
        .place_single_by_id(Point { x: 1, y: 0 }, "bottle_plastic")
        .unwrap();
    let antiseptic = data().item_kind("disinfectant").unwrap();
    w.place_liquid(bottle, antiseptic, 3).unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(bottle)),
        Outcome::PickedUp(_)
    ));
    let doses = w.contents(bottle).unwrap().charges;
    let found = w.item_uses().into_iter().find(|u| u.item == bottle);
    let found = found.unwrap();
    assert_eq!(found.count, doses);
    w.use_item(bottle, found.slot).unwrap();
    assert_eq!(w.contents(bottle).map_or(0, |c| c.charges), doses - 1);
    assert_eq!(part(&w, ArmL)["damage_disinfected"], 54);
}

/// What: a night of sleep heals a hurt torso and arm, and a broken leg less.
/// Why: a survivor without mutations did not heal at all before midnight. How:
/// sleep from noon to the evening with needs, and with the rules of 0.210.0.
#[test]
fn a_night_of_sleep_heals() {
    let healed = |wave: Wave| {
        let mut w = patient(wave);
        w.enable_needs().unwrap();
        for part in [Torso, ArmL, LegR] {
            w.injure(part, if part == LegR { 200 } else { 40 }).unwrap();
        }
        let hp = |w: &World<'_>| [Torso, ArmL, LegR].map(|p| w.injuries().unwrap().part(p).hp);
        let before = hp(&w);
        let end = w.elapsed_moves() + 8 * 3600 * 100;
        while w.elapsed_moves() < end {
            w.sleep((end - w.elapsed_moves()) as u32).unwrap();
        }
        let after = hp(&w);
        [0, 1, 2].map(|i| after[i] - before[i])
    };
    // BN: 28800 s * 0.0002 HP * 0.85 = 4.9 HP on average.
    let [torso, arm, leg] = healed(Wave::CURRENT);
    assert!((2..=9).contains(&torso), "{torso}");
    assert_eq!(torso, arm);
    assert!(leg < arm, "{leg}");
    let older = Wave::of_release("0.210.0").unwrap();
    assert_eq!(healed(older), [0; 3]);
}
