//! Exercise the same native importer, clock, attacks and snapshot restore
//! used in play. The original save directory is gone before the first action.
use super::*;
use crt_core::{AnimalProduct, AttackSource, Combatant, HitResult, MechAction};

#[path = "companions/actions.rs"]
mod actions;
#[path = "companions/robots.rs"]
mod robots;

const CELL: &str = "huge_atomic_battery_cell";

fn game(s: &BnSave) -> World<'static> {
    with_companions(combat::game(s))
}

fn with_companions(mut w: World<'static>) -> World<'static> {
    if !w.ranged_enabled() {
        w.enable_ranged().unwrap();
    }
    w.enable_native_pet_push().unwrap();
    w.enable_native_companions().unwrap();
    w
}

fn resume(s: &BnSave, w: &World) -> World<'static> {
    resume_from(game(s), w)
}

fn resume_from(mut next: World<'static>, w: &World) -> World<'static> {
    let snap: WorldSnapshot = serde_json::from_value(state(w)).unwrap();
    next.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(state(&next), state(w));
    next
}

fn pen(kind: &str, items: Value) -> Value {
    let mut raw = rider();
    raw["player"]["skills"] = json!({});
    raw["player"]["worn"] = json!([{"typeid":"backpack"}]);
    raw["player"]["inv"] = items;
    raw["active_monsters"][0] = json!({"typeid":kind,"hp":30,"friendly":-1,
        "pos_abs":[-6,-7,0], "effects":{"pet":effect("pet",1)}});
    raw
}

fn ids(w: &World, kind: &str) -> Vec<u64> {
    w.instances()
        .filter(|it| w.item_id(it.kind) == kind)
        .map(|it| it.id)
        .collect()
}

fn tied(w: &World) -> bool {
    w.pet_leash(&w.monsters()[0]).unwrap().tied
}

/// A milk transfer can fill one vessel without emptying the udder. Save
/// while tied, finish, and count both sides of the transaction after reload.
#[test]
fn partial_milking_keeps_the_remaining_milk_and_the_selected_vessel() {
    let mut raw = pen(
        "mon_cow",
        json!([{"typeid":"bottle_plastic"},{"typeid":"bottle_plastic"}]),
    );
    raw["active_monsters"][0]["ammo"] = json!({"milk":7});
    let s = native(raw).unwrap();
    let mut w = game(&s);
    let before = w.livestock(East).unwrap();
    assert_eq!((before.charges, before.milk_moves), (7, 18_000));
    assert_eq!(before.vessels.len(), 2);
    let second = before.vessels[1];
    assert!(second.room > 0 && second.room < 7);
    w.start_animal_work(East, AnimalProduct::Milk, Some(second.id))
        .unwrap();
    assert!(tied(&w));
    let progress = w.continue_animal_work(10).unwrap();
    assert!(!progress.finished && !progress.interrupted);
    assert_eq!(progress.elapsed_moves, 1000);
    assert!(w.contents(second.id).is_none());
    let mut copy = resume(&s, &w);
    let report = copy.continue_animal_work(u32::MAX).unwrap();
    assert!(report.finished);
    assert_eq!(report.produced, second.room);
    assert_eq!(report, w.continue_animal_work(u32::MAX).unwrap());
    assert_eq!(state(&copy), state(&w));
    let copy = resume(&s, &copy);
    assert!(!tied(&copy));
    assert!(copy.contents(before.vessels[0].id).is_none());
    let milk = copy.contents(second.id).unwrap();
    assert_eq!(copy.item_id(milk.kind), "milk_raw");
    assert_eq!(milk.charges + copy.livestock(East).unwrap().charges, 7);
}

/// Fire can burn the bottle that was chosen for the milk while the work
/// goes on. The test lights the tile of that bottle, then stops in the middle
/// of the work or runs to its end. The job must lose the choice, the save must
/// load, and the milk must still go into the other bottle.
#[test]
fn milking_goes_on_after_fire_burns_the_chosen_vessel() {
    let mut raw = pen("mon_sheep", json!([{"typeid":"bottle_plastic"}]));
    raw["active_monsters"][0]["ammo"] = json!({"milk_raw":3});
    let s = native(raw).unwrap();
    for turns in [10, u32::MAX] {
        let mut w = game(&s);
        let spare = w.livestock(East).unwrap().vessels[0].id;
        let at = w.player().neighbor(crt_core::Direction::North).unwrap();
        w.place_item_by_id(at, "bottle_plastic", 1).unwrap();
        let chosen = ids(&w, "bottle_plastic")
            .into_iter()
            .find(|&id| id != spare)
            .unwrap();
        w.add_field(at, crt_core::FieldKind::Fire, 1).unwrap();
        w.start_animal_work(East, AnimalProduct::Milk, Some(chosen))
            .unwrap();
        let report = w.continue_animal_work(turns).unwrap();
        assert!(w.instance(chosen).is_none());
        assert!(!report.finished && !report.interrupted);
        assert_eq!(report.vessel, None);
        assert_eq!(w.animal_work().unwrap().vessel, None);
        let mut w = resume(&s, &w);
        w.select_milk_vessel(spare).unwrap();
        assert!(w.continue_animal_work(u32::MAX).unwrap().finished);
        assert!(w.contents(spare).is_some());
        resume(&s, &w);
    }
}

/// A strict one-day boundary and a well-fed odd yield catch inclusive
/// comparisons and truncation. Check the transition on both sides of a save.
#[test]
fn udder_refills_after_a_full_day_and_rounds_well_fed_yield_up() {
    let mut raw = pen("mon_sheep", json!([]));
    raw["turn"] = json!(86400);
    let m = &mut raw["active_monsters"][0];
    m["ammo"] = json!({"milk_raw":0});
    m["udder_timer"] = json!(0);
    m["effects"]["well_fed"] = effect("well_fed", 1);
    m["effects"]["well_fed"]["12"]["duration"] = json!(60);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    assert_eq!(w.livestock(East).unwrap().charges, 0);
    w.advance_time(99).unwrap();
    assert_eq!(w.livestock(East).unwrap().charges, 0);
    let mut w = resume(&s, &w);
    w.advance_time(1).unwrap();
    assert_eq!(w.livestock(East).unwrap().charges, 7);
    assert_eq!(resume(&s, &w).livestock(East).unwrap().charges, 7);
}

/// A BN activity names the animal by absolute coordinates. One portion
/// takes zero additional minutes and must still be transferred only once.
#[test]
fn native_milk_waits_for_a_vessel_and_preserves_a_permanent_tether() {
    let mut raw = pen(
        "mon_sheep",
        json!([{"typeid":"bottle_plastic"},{"typeid":"bottle_plastic"}]),
    );
    let m = &mut raw["active_monsters"][0];
    m["ammo"] = json!({"milk_raw":3});
    m["effects"]["tied"] = effect("tied", 1);
    m["tied_item"] = json!({"typeid":"rope_6"});
    raw["player"]["activity"] = json!({"type":"ACT_MILK","moves_left":50,
        "moves_total":6000,"coords":[[-6,-7,0]],"targets":[],"str_values":[]});
    let s = native(raw).unwrap();
    let mut w = game(&s);
    assert_eq!(w.animal_work().unwrap().remaining_moves, 50);
    let report = w.continue_animal_work(1).unwrap();
    assert_eq!(
        (report.remaining_moves, report.finished, report.produced),
        (0, false, 0)
    );
    let mut w = resume(&s, &w);
    let vessels = w.animal_work_vessels();
    w.select_milk_vessel(vessels[0].id).unwrap();
    let r = w.continue_animal_work(1).unwrap();
    assert_eq!(r.elapsed_moves, 0);
    assert_eq!(r.produced, 2);
    assert!(tied(&w));
    let after = w.elapsed_moves();
    w.start_animal_work(East, AnimalProduct::Milk, Some(vessels[1].id))
        .unwrap();
    assert_eq!(w.continue_animal_work(1).unwrap().produced, 1);
    assert_eq!(w.elapsed_moves(), after);
    assert!(w.continue_animal_work(1).is_err());
    assert!(tied(&resume(&s, &w)));
    assert_eq!(w.livestock(East).unwrap().charges, 0);
}

/// BN can save a just-started ACT_MILK with no moves to pay. Reload
/// before choosing a vessel and make sure only the last portion moves.
#[test]
fn native_last_portion_preserves_zero_cost_and_the_temporary_tie() {
    let mut raw = pen("mon_sheep", json!([{"typeid":"bottle_plastic"}]));
    let m = &mut raw["active_monsters"][0];
    m["ammo"] = json!({"milk_raw":1});
    m["effects"]["tied"] = effect("tied", 1);
    raw["player"]["activity"] = json!({"type":"ACT_MILK","moves_left":0,
        "moves_total":0,"coords":[[-6,-7,0]],"targets":[],"str_values":["temp_tie"]});
    let s = native(raw.clone()).unwrap();
    let mut w = resume(&s, &game(&s));
    assert!(w.animal_work().unwrap().temporary_tie && tied(&w));
    let id = w.animal_work_vessels()[0].id;
    w.select_milk_vessel(id).unwrap();
    let report = w.continue_animal_work(1).unwrap();
    assert!(report.finished);
    assert_eq!((report.elapsed_moves, report.produced), (0, 1));
    let w = resume(&s, &w);
    assert!(!tied(&w) && w.animal_work().is_none());
    assert_eq!(w.contents(id).unwrap().charges, 1);
    assert_eq!(w.livestock(East).unwrap().charges, 0);

    raw["active_monsters"][0]["ammo"]["milk_raw"] = json!(3);
    assert!(game(&native(raw).unwrap()).animal_work().is_none());
}

fn shearing() -> Value {
    let mut raw = pen(
        "mon_sheep",
        json!([{"typeid":"elec_shears","id":31,"charges":100},
        {"typeid":"elec_shears","id":32,"charges":50},{"typeid":"shears","id":33}]),
    );
    raw["active_monsters"][0]["effects"]["tied"] = effect("tied", 1);
    raw["player"]["activity"] = json!({"type":"ACT_SHEAR","moves_total":60000,"moves_left":1250,
        "coords":[[-6,-7,0]],"targets":[32],"str_values":["temp_tie"]});
    raw
}

/// Resume the second of two identical tools by safe reference. Only
/// completion charges it, produces wool and starts a season of regrowth.
#[test]
fn native_shearing_pays_the_referenced_tool_and_releases_only_the_work_tie() {
    let s = native(shearing()).unwrap();
    let w = game(&s);
    let tools = ids(&w, "elec_shears");
    let task = w.animal_work().unwrap();
    assert_eq!(
        (task.remaining_moves, task.tool, task.temporary_tie),
        (1250, Some(tools[1]), true)
    );
    assert!(tied(&w));
    let mut cancel = resume(&s, &w);
    cancel.cancel_animal_work().unwrap();
    assert!(!tied(&cancel));
    assert!(ids(&cancel, "wool_staple").is_empty());
    assert_eq!(cancel.tool_charges(tools[1]), Some(50));
    let mut copy = resume(&s, &w);
    assert!(!copy.continue_animal_work(1).unwrap().finished);
    let mut copy = resume(&s, &copy);
    let result = copy.continue_animal_work(u32::MAX).unwrap();
    assert!(result.finished);
    assert_eq!((result.produced, result.tool_charges), (22, 25));
    let mut copy = resume(&s, &copy);
    assert_eq!(copy.tool_charges(tools[0]), Some(100));
    assert_eq!(copy.tool_charges(tools[1]), Some(25));
    assert!(!tied(&copy));
    let wool = ids(&copy, "wool_staple");
    assert_eq!(wool.len(), 22);
    assert!(wool
        .iter()
        .all(|&id| copy.instance(id).unwrap().position == Some(copy.player())));
    assert_eq!(copy.livestock(East).unwrap().sheared_seconds, 30 * 86400);
    let before = state(&copy);
    assert!(copy
        .start_animal_work(East, AnimalProduct::Wool, None)
        .is_err());
    assert_eq!(before, state(&copy));
}

/// Reject substituted tools, insufficient charge and stale or ambiguous
/// references before any new wool can enter the imported floor.
#[test]
fn invalid_shearing_reference_does_not_fall_back_to_a_spare() {
    for target in [0, 33, 999] {
        let mut raw = shearing();
        raw["player"]["activity"]["targets"] = json!([target]);
        let s = native(raw).unwrap();
        assert!(s.warnings().iter().any(|note| note.contains("shearing")));
        assert!(game(&s).animal_work().is_none());
    }
    let mut raw = shearing();
    raw["player"]["inv"][1]["charges"] = json!(24);
    let w = game(&native(raw).unwrap());
    assert!(w.animal_work().is_none());
    assert!(ids(&w, "wool_staple").is_empty());
}

/// Winter, an existing cooldown and an empty powered tool are distinct
/// blockers. Manual shears remain usable when the depleted pair is carried.
#[test]
fn winter_and_wool_regrowth_guard_new_shearing() {
    let mut raw = pen(
        "mon_sheep",
        json!([{"typeid":"elec_shears","charges":0},{"typeid":"shears"}]),
    );
    let mut winter = raw.clone();
    winter["turn"] = json!(95 * 86400);
    let mut w = game(&native(winter).unwrap());
    assert!(w.livestock(East).unwrap().winter);
    assert!(w
        .start_animal_work(East, AnimalProduct::Wool, None)
        .is_err());
    raw["active_monsters"][0]["effects"]["sheared"] = effect("sheared", 1);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    assert_eq!(w.livestock(East).unwrap().shear_moves, None);
    w.advance_time(100).unwrap();
    let mut w = resume(&s, &w);
    assert_eq!(w.livestock(East).unwrap().shear_moves, Some(180000));
    w.start_animal_work(East, AnimalProduct::Wool, None)
        .unwrap();
    let id = w.animal_work().unwrap().tool.unwrap();
    assert_eq!(w.item_id(w.instance(id).unwrap().kind), "shears");
    w.apply(Action::Wait);
    assert!(w.animal_work().is_none());
    assert!(!tied(&w));
}

/// Progress, target, chosen vessel and tether are one transaction. A bad
/// field must not install any part of the snapshot in the receiving world.
#[test]
fn saved_animal_work_rejects_bad_identity_and_impossible_progress() {
    let s = native(shearing()).unwrap();
    let w = game(&s);
    let original = state(&w);
    for (key, value) in [
        ("slot", json!(55)),
        ("tool", json!(88)),
        ("tool", json!(ids(&w, "elec_shears")[0])),
        ("remaining", json!(1251)),
        ("total", json!(42)),
        ("remaining", json!(60001)),
        ("temporary_tie", json!(false)),
        ("vessel", json!(1)),
    ] {
        let mut edited = original.clone();
        edited["animal_work"][key] = value;
        let mut copy = game(&s);
        assert!(
            copy.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
                .is_err(),
            "{key}"
        );
        assert_eq!(state(&copy), original);
    }
}

fn frame(kind: &str, charges: u32) -> Value {
    let mut raw = fear::pair();
    raw["active_monsters"].as_array_mut().unwrap().truncate(1);
    let m = &mut raw["active_monsters"][0];
    m["typeid"] = json!(kind);
    m["hp"] = json!(150);
    // BN writes no battery into an empty cell: it gives a stack without
    // charges the default amount when it loads it.
    let stack = (charges > 0).then(|| json!({"typeid":"battery","charges":charges}));
    m["battery_item"] =
        json!({"typeid":CELL,"contents":{"items":stack.into_iter().collect::<Vec<_>>()}});
    if kind != "mon_mech_lifter" {
        let gun = if kind == "mon_mech_recon" {
            "recon_mech_laser"
        } else {
            "gatling_mech_laser"
        };
        raw["player"]["weapon"] = json!({"typeid":gun});
    }
    raw
}

/// Insertion and removal are free and identity-preserving. An empty
/// pack can be installed and boarded but cannot move or power an attack.
#[test]
fn battery_exchange_preserves_the_chosen_cell_and_all_charge_bits() {
    let mut raw = pen(
        "mon_mech_recon",
        json!([{"typeid":CELL,"charges":99001},{"typeid":CELL,"charges":0}]),
    );
    raw["player"]["worn"] = json!([{"typeid":"rucksack"}]);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    let cells = ids(&w, CELL);
    assert_eq!(cells.len(), 2);
    assert!(cells
        .iter()
        .all(|&id| w.instance(id).unwrap().position.is_none()));
    assert!(!w.can_mount(East));
    assert!(w.mech_actions(East).contains(&MechAction::Insert(cells[0])));
    w.change_mech_battery(East, MechAction::Insert(cells[0]))
        .unwrap();
    assert_eq!(w.elapsed_moves(), 0);
    assert!(w.instance(cells[0]).is_none());
    let mut w = resume(&s, &w);
    assert_eq!(
        w.change_mech_battery(East, MechAction::Remove).unwrap(),
        cells[0]
    );
    assert_eq!(w.battery(cells[0]).unwrap().charges, 99001);
    assert_eq!(w.instance(cells[0]).unwrap().position, Some(w.player()));
    assert_eq!(w.elapsed_moves(), 0);
    w.change_mech_battery(East, MechAction::Insert(cells[1]))
        .unwrap();
    w.mount_animal(East).unwrap();
    assert_eq!(w.mech_charge(), Some(0));
    let mut w = resume(&s, &w);
    let before = w.elapsed_moves();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Blocked);
    assert_eq!(w.elapsed_moves(), before);
    w.dismount_animal(West).unwrap();
    assert!(w.mech_weapon().is_none());
    assert_eq!(
        w.change_mech_battery(East, MechAction::Remove).unwrap(),
        cells[1]
    );
    assert_eq!(ids(&resume(&s, &w), CELL).len(), 2);
}

/// Piloting a powered `mon_mech_recon` (`MECH_RECON_VISION`) enables infrared
/// warmth detection (revealing a warm creature) and night vision; losing power
/// or dismounting removes it, while `mon_mech_combat` keeps default vision.
#[test]
fn recon_mech_grants_night_vision_and_ir_only_while_mounted_and_powered() {
    let mut raw = pen(
        "mon_mech_recon",
        json!([{"typeid":CELL,"charges":100},{"typeid":CELL,"charges":0}]),
    );
    raw["player"]["worn"] = json!([{"typeid":"rucksack"}]);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    w.enable_senses(s.calendar()).unwrap();
    let cells = ids(&w, CELL);

    // Before mounting: no IR vision.
    assert!(!w.infrared());

    // Mount with powered cell: IR turns on.
    w.change_mech_battery(East, MechAction::Insert(cells[0]))
        .unwrap();
    w.mount_animal(East).unwrap();
    assert!(w.infrared());

    // Dismount: IR turns off.
    w.dismount_animal(West).unwrap();
    assert!(!w.infrared());

    // Swap in empty cell and remount: IR stays off without power.
    w.change_mech_battery(East, MechAction::Remove).unwrap();
    w.change_mech_battery(East, MechAction::Insert(cells[1]))
        .unwrap();
    w.mount_animal(East).unwrap();
    assert!(!w.infrared());

    // A non-recon mech with full power never grants IR vision.
    let mut other_raw = pen("mon_mech_combat", json!([{"typeid":CELL,"charges":100}]));
    other_raw["player"]["worn"] = json!([{"typeid":"rucksack"}]);
    let other_s = native(other_raw).unwrap();
    let mut other = game(&other_s);
    other.enable_wave(crt_core::Wave::CURRENT).unwrap();
    other.enable_senses(other_s.calendar()).unwrap();
    let other_cells = ids(&other, CELL);
    other
        .change_mech_battery(East, MechAction::Insert(other_cells[0]))
        .unwrap();
    other.mount_animal(East).unwrap();
    assert!(!other.infrared());
}

/// A mech with a rider needs its battery, so the import cannot leave out one
/// that a spell made. Load such a mech, wait past the end of the spell and take
/// the battery out: it must still be there, as an ordinary item with its name.
#[test]
fn a_conjured_battery_stays_in_its_mech() {
    let mut raw = frame("mon_mech_recon", 7);
    let cell = &mut raw["active_monsters"][0]["battery_item"];
    cell["item_tags"] = json!(["ETHEREAL_ITEM"]);
    cell["item_vars"] = json!({"ethereal":"2","item_label":"Spark"});
    let s = native(raw).unwrap();
    assert!(s
        .warnings()
        .contains("The conjured battery of a mech stays for good."));
    let mut w = game(&s);
    assert!(w.piloting_mech());
    w.advance_time(500).unwrap();
    let mut w = resume(&s, &w);
    w.dismount_animal(West).unwrap();
    let id = w.change_mech_battery(East, MechAction::Remove).unwrap();
    assert_eq!(w.conjured_seconds(id), None);
    assert_eq!(w.item_state(id).unwrap().label(), Some("Spark"));
    assert_eq!(ids(&w, CELL), [id]);
}

/// The native gun exists only while piloting. Alternate movement modes
/// and save between them to check power, discharge clamping and dismount.
#[test]
fn native_mech_modes_drain_one_two_three_without_dropping_a_spare_weapon() {
    let s = native(frame("mon_mech_recon", 7)).unwrap();
    let mut w = game(&s);
    assert!(w.piloting_mech());
    assert_eq!(w.riding_speed(), Some(150));
    assert_eq!(w.mech_weapon(), Some("recon_mech_laser"));
    assert_eq!(w.rider_hit_denominator(), None);
    assert!(ids(&w, "recon_mech_laser").is_empty());
    w.set_posture(Posture::Crouching).unwrap();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    assert_eq!(w.mech_charge(), Some(6));
    let mut w = resume(&s, &w);
    w.set_posture(Posture::Standing).unwrap();
    assert_eq!(w.apply(Action::Step(West)), Outcome::Moved);
    assert_eq!(w.mech_charge(), Some(4));
    assert_eq!(w.apply(Action::ToggleRun), Outcome::Running);
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    assert_eq!(w.mech_charge(), Some(1));
    let mut w = resume(&s, &w);
    assert_eq!(w.apply(Action::Step(West)), Outcome::Moved);
    assert_eq!(w.mech_charge(), Some(0));
    assert_eq!(w.apply(Action::Step(West)), Outcome::Blocked);
    w.dismount_animal(West).unwrap();
    assert!(!w.piloting_mech());
    assert!(w.wielded_ranged().is_none());
    let id = w.change_mech_battery(East, MechAction::Remove).unwrap();
    let copy = resume(&s, &w);
    assert_eq!(ids(&copy, CELL), [id]);
    assert_eq!(copy.battery(id).unwrap().charges, 0);
    assert!(ids(&copy, "recon_mech_laser").is_empty());
}

/// The two integrated weapons charge the real pack per emitted beam.
/// A short burst spends only complete shots and retains the remainder.
#[test]
fn integrated_lasers_use_the_ranged_path_and_preserve_partial_bursts() {
    for (kind, charge, remaining, shots) in [
        ("mon_mech_recon", 199, 99, 1),
        ("mon_mech_combat", 149, 49, 2),
    ] {
        let s = native(frame(kind, charge)).unwrap();
        let mut w = game(&s);
        if shots > 1 {
            w.cycle_fire_mode().unwrap();
            assert_eq!(w.mech_fire_mode(), "AUTO");
        }
        let target = w.player().neighbor(East).unwrap();
        let preview = w.shot_preview(target).unwrap();
        assert_eq!(preview.shots, shots);
        let mut copy = resume(&s, &w);
        for game in [&mut w, &mut copy] {
            assert_eq!(game.apply(Action::Shoot(target)), Outcome::Fired);
            assert_eq!(game.mech_charge(), Some(remaining));
            assert!(game.ranged_report().is_some());
            if shots > 1 {
                assert_eq!(
                    game.ranged_report().unwrap().burst.as_ref().unwrap().fired,
                    shots
                );
            }
        }
        assert_eq!(state(&copy), state(&w));
        let mut copy = resume(&s, &copy);
        assert_eq!(copy.apply(Action::Shoot(target)), Outcome::NoAmmo);
        assert_eq!(copy.mech_charge(), Some(remaining));
    }
}

fn hostile(kind: &str, projectile: bool, aggro: bool) -> Value {
    let mut raw = if kind == "mon_horse" {
        fear::pair()
    } else {
        frame(kind, 90001)
    };
    let actors = raw["active_monsters"].as_array_mut().unwrap();
    actors.truncate(1);
    actors[0]["monster_flags"] = json!([143]);
    // Keep both attacks within a slug's one-tile dark vision. The daylight
    // CLI scenario covers the same projectile from three squares away.
    let moves = if projectile { 299 } else { 99 };
    actors.push(
        json!({"typeid":"mon_slug_giant","hp":110,"pos_abs":[-6,-7,0],
        "speed":2,"moves":moves, "aggro_character":aggro, "anger":30, "morale":50,
        "special_attacks":{"ACID":{"cooldown":0,"enabled":projectile}}}),
    );
    raw
}

/// BN's `melee_attack` of a mech has the mech as its source, so a blow of the
/// pilot through it makes no anger meant for people.
#[test]
fn a_mech_blow_is_not_the_pilot_s_own() {
    let mut raw = hostile("mon_mech_lifter", false, false);
    // Too calm for its own plan to turn on people, whatever it rolls.
    raw["active_monsters"][1]["anger"] = json!(-80);
    let s = native(raw).unwrap();
    let mut base = game(&s);
    base.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let hit = (0..24).any(|seed| {
        let mut w = base.clone();
        w.seed_combat(seed);
        if w.apply(Action::Step(East)) != Outcome::Hit {
            return false;
        }
        let saved = state(&w).to_string();
        assert!(!saved.contains("\"aggro\":true"), "{saved}");
        true
    });
    assert!(hit);
}

/// A direct attack targets one body only. Restore just before each roll,
/// covering both routes and misses without changing ordinary rider attacks.
#[test]
fn melee_and_acid_can_divert_once_only_on_a_direct_mount_target() {
    for projectile in [false, true] {
        let s = native(hostile("mon_horse", projectile, false)).unwrap();
        let w = game(&s);
        assert_eq!(w.rider_hit_denominator(), Some(2));
        let mut targets = [false; 2];
        for seed in 0..32 {
            let mut initial = w.clone();
            initial.seed_combat(seed);
            // The initial symptom stream also depends on the mission seed.
            let mut fresh = w.clone();
            fresh.seed_combat(seed);
            let mut copy = resume_from(fresh, &initial);
            initial.advance_time(50).unwrap();
            copy.advance_time(50).unwrap();
            assert_eq!(state(&initial), state(&copy));
            let hit = &copy.combat_report().expect("direct attack").attacks[0];
            assert_eq!(
                hit.source,
                if projectile {
                    AttackSource::Projectile
                } else {
                    AttackSource::Melee
                }
            );
            assert_eq!(hit.aimed_mount.as_deref(), Some("mon_horse"));
            let lost = 40 - copy.ridden_animal().unwrap().hp;
            let player = copy.damage_taken();
            assert!(lost == 0 || player == 0);
            assert_eq!(
                lost + player,
                hit.damage.iter().map(|d| d.dealt).sum::<u16>()
            );
            if hit.result == HitResult::Hit {
                let rider = hit.defender == Combatant::Player;
                assert_eq!(if rider { lost } else { player }, 0);
                targets[usize::from(rider)] = true;
                resume(&s, &copy);
            }
            if targets == [true, true] {
                break;
            }
        }
        assert_eq!(targets, [true, true]);
        let normal = native(hostile("mon_horse", projectile, true)).unwrap();
        let mut w = game(&normal);
        w.advance_time(50).unwrap();
        let hit = &w.combat_report().unwrap().attacks[0];
        assert_eq!(hit.aimed_mount, None);
        assert_eq!(hit.defender, Combatant::Player);
        assert_eq!(w.ridden_animal().unwrap().hp, 40);
    }
}

/// A closed cockpit suppresses the diversion roll, including on projectiles.
/// The open lifting frame still exposes its rider to a direct hit.
#[test]
fn mech_defensive_protects_the_rider_only_against_frame_hits() {
    for kind in ["mon_mech_recon", "mon_mech_combat", "mon_mech_lifter"] {
        for projectile in [false, true] {
            let s = native(hostile(kind, projectile, false)).unwrap();
            let mut w = game(&s);
            assert_eq!(
                w.rider_hit_denominator(),
                (kind == "mon_mech_lifter").then_some(2)
            );
            w.seed_combat(0);
            w.advance_time(50).unwrap();
            let copy = resume(&s, &w);
            let hit = &copy.combat_report().unwrap().attacks[0];
            assert_eq!(hit.aimed_mount.as_deref(), Some(kind));
            if kind != "mon_mech_lifter" {
                assert_eq!(hit.defender, Combatant::Monster(kind.into()));
                assert_eq!(copy.damage_taken(), 0);
            }
            assert_eq!(copy.mech_charge(), Some(90001));
        }
    }
}

/// Use the frame's attacks without damaging the pilot's weapon or
/// charging stamina. The hydraulic arm spends five even on a miss.
#[test]
fn mech_melee_uses_frame_cost_and_spends_power_on_misses() {
    for kind in ["mon_mech_recon", "mon_mech_combat", "mon_mech_lifter"] {
        let mut raw = hostile(kind, false, true);
        raw["active_monsters"][1]["moves"] = json!(0);
        let s = native(raw).unwrap();
        let base = game(&s);
        let mut costs = std::collections::BTreeSet::new();
        for seed in 0..24 {
            let mut w = base.clone();
            w.seed_combat(seed);
            let stamina = w.survivor().unwrap().stamina;
            assert_eq!(
                w.attack_cost(),
                if kind == "mon_mech_lifter" { 150 } else { 100 }
            );
            assert_eq!(w.stamina_cost(), 0);
            assert!(matches!(
                w.apply(Action::Step(East)),
                Outcome::Hit | Outcome::Missed | Outcome::Killed
            ));
            assert!(w.survivor().unwrap().stamina >= stamina);
            let hit = &w.combat_report().unwrap().attacks[0];
            assert_eq!(hit.attacker, Combatant::Monster(kind.into()));
            let spent = 90001 - w.mech_charge().unwrap();
            if costs.insert(spent) {
                resume(&s, &w);
            }
            if kind != "mon_mech_lifter" || costs.len() == 2 {
                break;
            }
        }
        assert_eq!(
            costs.into_iter().collect::<Vec<_>>(),
            if kind == "mon_mech_lifter" {
                vec![2, 5]
            } else {
                vec![2]
            }
        );
    }
}

/// The blow of a piloted mech takes the hit penalty of its states, as any
/// monster blow in BN. Slime costs 2 hit, which is 10 on the same roll.
#[test]
fn a_slimed_mech_hits_worse() {
    let mut raw = hostile("mon_mech_recon", false, true);
    raw["active_monsters"][1]["moves"] = json!(0);
    let base = game(&native(raw).unwrap());
    let roll = |seed, slimed| {
        let mut w = base.clone();
        w.seed_combat(seed);
        if slimed {
            w.afflict_monster(0, crt_core::MonsterCondition::Slimed, 60, 0)
                .unwrap();
        }
        w.apply(Action::Step(East));
        w.combat_report().unwrap().attacks[0].attack_roll
    };
    let lost: Vec<_> = (0..24).map(|s| roll(s, false) - roll(s, true)).collect();
    assert!(lost.contains(&10), "{lost:?}");
}

/// Two maps may both use native slot zero. Travel twice with a loaded
/// combat frame and ensure the parked lifter never pays for its steps.
#[test]
fn native_packs_follow_their_frames_across_floors_with_matching_slots() {
    use crt_core::overmap::Vertical::{Down, Up};
    let files = stairs::column("mon_mech_combat", "t_stairs_down", "t_stairs_up");
    let mut raw = frame("mon_mech_combat", 90001);
    raw["active_monsters"].as_array_mut().unwrap().push(json!({
        "typeid":"mon_mech_lifter","friendly":-1,"pos_abs":[-5,-7,-1],"hp":70,
        "battery_item":{"typeid":CELL,"charges":70002},"effects":{"pet":effect("pet",1)}
    }));
    files.write("test.sav", raw);
    let s = files.load().unwrap();
    drop(files);
    let mut w = game(&s);
    w.cycle_fire_mode().unwrap();
    let piloted = w
        .mech_status(w.ridden_animal().unwrap())
        .unwrap()
        .cell
        .unwrap();
    let mut w = resume(&s, &w);
    w.travel_native(Down).unwrap();
    let mut w = resume(&s, &w);
    assert_eq!(w.mech_fire_mode(), "AUTO");
    assert_eq!(w.mech_charge(), Some(89998));
    let parked = w.monsters().iter().find(|m| m.hp == 70).unwrap();
    let other = w.mech_status(parked).unwrap();
    assert_ne!(other.cell, Some(piloted));
    assert_eq!(other.charges, Some(70002));
    assert_eq!(other.mode, None);
    w.travel_native(Up).unwrap();
    let w = resume(&s, &w);
    assert_eq!(w.mech_charge(), Some(89995));
    assert_eq!(
        w.mech_status(w.ridden_animal().unwrap()).unwrap().cell,
        Some(piloted)
    );
    assert!(ids(&w, CELL).is_empty());
}

/// A hulk can penetrate the armor that stops a slug's acid. Only the cell falls,
/// the integrated gun vanishes and the pilot earns no kill after reloading.
#[test]
fn destroyed_frame_drops_one_cell_and_does_not_credit_its_rider() {
    let mut raw = hostile("mon_mech_combat", false, false);
    raw["active_monsters"][0]["hp"] = json!(1);
    let attacker = &mut raw["active_monsters"][1];
    attacker["typeid"] = json!("mon_zombie_hulk");
    attacker.as_object_mut().unwrap().remove("special_attacks");
    let s = native(raw).unwrap();
    let mut w = game(&s);
    w.cycle_fire_mode().unwrap();
    let mech = w.ridden_animal().unwrap();
    let pack = w.mech_status(mech).unwrap().cell.unwrap();
    let loot = mech.death_loot().to_vec();
    let mech_slot = mech.slot();
    let saved_drop_state: Vec<String> = serde_json::to_value(w.snapshot().unwrap()).unwrap()
        ["zones"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|z| z["monsters"].as_array().unwrap())
        .find(|m| m["slot"].as_u64() == Some(mech_slot as u64))
        .and_then(|m| m["drop_state"].as_array())
        .map(|items| {
            items
                .iter()
                .map(|it| it["id"].as_str().unwrap().to_owned())
                .collect()
        })
        .unwrap_or_default();
    assert!(!loot.is_empty() || !saved_drop_state.is_empty());
    w.seed_combat(0);
    w.advance_time(50).unwrap();
    assert!(!w.is_riding());
    let hit = &w.combat_report().unwrap().attacks[0];
    assert_eq!(hit.defender, Combatant::Monster("mon_mech_combat".into()));
    assert_eq!(hit.damage.iter().map(|d| d.dealt).sum::<u16>(), 1);
    let w = resume(&s, &w);
    assert_eq!(w.kills(), 0);
    assert_eq!(w.damage_taken(), 0);
    if saved_drop_state.is_empty() {
        for (kind, count) in loot {
            assert!(w
                .items_at(w.player())
                .iter()
                .any(|&(item, n)| item == kind && n >= u32::from(count)));
        }
    } else {
        for id in saved_drop_state {
            assert!(
                w.items_at(w.player())
                    .iter()
                    .any(|&(item, _)| w.item_id(item) == id),
                "missing dropped {id}"
            );
        }
    }
    assert_eq!(ids(&w, CELL), [pack]);
    assert_eq!(w.battery(pack).unwrap().charges, 90001);
    assert_eq!(w.instance(pack).unwrap().position, Some(w.player()));
    assert!(ids(&w, "gatling_mech_laser").is_empty());
    assert!(w.wielded_ranged().is_none());
}

/// The lifter's arm supplies strength and power for a thrown object.
/// A preview is free and only a committed throw can drain the battery.
#[test]
fn assisted_throw_consumes_three_charges_instead_of_stamina() {
    let mut raw = frame("mon_mech_lifter", 70008);
    raw["player"]["skills"] = json!({});
    raw["player"]["worn"] = json!([{"typeid":"backpack"}]);
    raw["player"]["inv"] = json!([{"typeid":"rock"}]);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    let rock = ids(&w, "rock")[0];
    let target = w.player().neighbor(East).unwrap();
    let stamina = w.survivor().unwrap().stamina;
    assert_eq!(
        w.throw_range(rock),
        Some(w.throw_preview(rock, target).unwrap().range)
    );
    // The frame supplies strength 30, so the half-kilo rock flies at 4.
    let card = w.throw_estimate(rock).unwrap();
    assert_eq!((card.damage[0].amount, card.stamina), (11, 0));
    assert_eq!(w.mech_charge(), Some(70008));
    assert_eq!(w.apply(Action::Throw { id: rock, target }), Outcome::Thrown);
    let w = resume(&s, &w);
    assert_eq!(w.mech_charge(), Some(70005));
    assert!(w.survivor().unwrap().stamina >= stamina);
    assert!(w.instance(rock).unwrap().position.is_some());
}

/// What: kills of a piloted mech. Why: BN lets the mech attack, so the mech is
/// the killer and no `character_kills_monster` follows. How: walk a powered
/// mech into zombies until one dies; the old kill number grows, the
/// statistics do not.
#[test]
fn a_mech_kill_is_not_the_pilot_kill() {
    let s = native(frame("mon_mech_lifter", 90_001)).unwrap();
    let mut w = game(&s);
    assert!(w.piloting_mech());
    let at = w.player().neighbor(East).unwrap();
    w.spawn_monster(at, "mon_zombie").unwrap();
    for _ in 0..100 {
        if w.kills() > 0 {
            break;
        }
        let zombie = w
            .monsters()
            .iter()
            .find(|m| w.ridden_animal().unwrap().slot() != m.slot());
        let to = zombie.unwrap().position;
        let dir = crt_core::Direction::ALL
            .into_iter()
            .find(|&d| w.player().neighbor(d) == Some(to))
            .expect("adjacent zombie");
        w.apply(Action::Step(dir));
    }
    assert_eq!(w.kills(), 1);
    let statistics = w.statistics().expect("statistics of a new game");
    assert_eq!(statistics.kills().count(), 0);
}

/// A pilot's mech strikes, so the pilot learns nothing from the blows: BN
/// Character::melee_attack returns before it trains. Step into a zombie
/// until a blow is logged and compare all skills.
#[test]
fn a_mech_pilot_learns_nothing_from_the_frames_blows() {
    let mut raw = frame("mon_mech_combat", 90001);
    raw["active_monsters"].as_array_mut().unwrap().push(json!(
        {"typeid":"mon_zombie","hp":80,"pos_abs":[-6,-7,0],"speed":1,"moves":0}
    ));
    let s = native(raw).unwrap();
    let mut w = game(&s);
    let before = w.training().unwrap().clone();
    assert!(w.piloting_mech());
    assert_ne!(w.apply(Action::Step(East)), Outcome::Blocked);
    let log = &w.combat_report().unwrap().attacks;
    assert!(log
        .iter()
        .any(|a| a.attacker == Combatant::Monster("mon_mech_combat".into())));
    let after = w.training().unwrap();
    assert_eq!(after.practice, before.practice);
    assert_eq!(after.skills, before.skills);
    assert!(after.skill_gains().is_empty());
}

/// BN's `sheared` is an effect, so the wool of an imported sheep does not grow
/// back while the sheep is in a carrier.
#[test]
fn an_imported_wool_cooldown_stands_still_in_a_carrier() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let mods = crt_core::mods::ModIndex::discover(&root).unwrap();
        mods.resolve(&["DinoMod"])
            .unwrap()
            .load_for_mission()
            .unwrap()
    });
    CATALOG.with(|c| c.set(Some(data)));
    let mut raw = pen("mon_sheep", json!([{"typeid":"shears"}]));
    raw["active_monsters"][0]["effects"]["sheared"] = effect("sheared", 1);
    raw["active_monsters"][0]["effects"]["sheared"]["12"]["duration"] = json!(1000);
    let s = native(raw).unwrap();
    let fresh = || {
        let mut w = game(&s);
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        let kind = data.item_kind("dino_carrier").unwrap();
        let carrier = w.give_starting_item(kind).unwrap();
        (w, carrier)
    };
    let (mut w, carrier) = fresh();
    let at = w.monsters()[0].position;
    let slot = w
        .item_uses()
        .into_iter()
        .find(|u| u.item == carrier)
        .unwrap()
        .slot;
    // A frightened sheep may avoid the carrier.
    while w.use_item_at(carrier, slot, at).unwrap().outcome != crt_core::CarrierOutcome::Caught {}
    let left = 1000 - w.elapsed_moves() / 100;
    w.advance_time(50_000).unwrap();
    w.use_item_at(carrier, slot, at).unwrap();
    assert_eq!(w.livestock(East).unwrap().sheared_seconds, left);
    let saved = w.snapshot().unwrap();
    let mut back = fresh().0;
    back.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(back.livestock(East).unwrap().sheared_seconds, left);
}

/// What: a sheep is milked into a bucket on the ground, not into the one in
/// the bag.
/// Why: BN `activity_handlers::milk_finish` uses `handle_liquid`, which takes
/// an open vessel only in the hand or off the body.
/// How: carry one bucket, set another one down, milk the sheep and load.
#[test]
fn a_sheep_is_milked_into_a_bucket_on_the_ground() {
    let mut raw = pen("mon_sheep", json!([{"typeid":"bucket"}]));
    raw["active_monsters"][0]["ammo"] = json!({"milk_raw":3});
    let s = native(raw).unwrap();
    let fresh = || {
        let mut w = game(&s);
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w
    };
    let mut w = fresh();
    assert!(w.livestock(East).unwrap().vessels.is_empty());
    let at = w.player().neighbor(crt_core::Direction::North).unwrap();
    let bucket = w.place_single_by_id(at, "bucket").unwrap();
    let vessels = w.livestock(East).unwrap().vessels;
    assert_eq!(vessels.iter().map(|v| v.id).collect::<Vec<_>>(), [bucket]);
    w.start_animal_work(East, AnimalProduct::Milk, Some(bucket))
        .unwrap();
    let report = w.continue_animal_work(u32::MAX).unwrap();
    assert_eq!((report.finished, report.produced), (true, 3));
    let w = resume_from(fresh(), &w);
    assert_eq!(w.contents(bucket).unwrap().charges, 3);
}
