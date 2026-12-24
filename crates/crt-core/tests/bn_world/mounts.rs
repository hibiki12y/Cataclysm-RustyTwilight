//! Native pet ownership, field order and the saved animal slot.
use super::*;
use crt_core::{
    Action,
    Direction::{East, South, West},
    FieldKind::{Fire, Web},
    Outcome, Posture, WorldSnapshot,
};

fn effect(id: &str, intensity: u8) -> Value {
    json!({"12":{"eff_type":id, "bp":"num_bp", "intensity":intensity, "duration":1}})
}

fn rider() -> Value {
    json!({"turn":43200,"player":{
        "id":7,"name":"Scout","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"skills":{"survival":1}
    },"active_monsters":[{"typeid":"mon_horse","friendly":-1,"pos_abs":[-6,-7,0],"hp":40,
        "tack_item":{"typeid":"horse_tack"},"effects":{"monster_saddled":effect("monster_saddled",1)}}]})
}

fn native(raw: Value) -> anyhow::Result<BnSave> {
    let files = Files::new();
    fs::remove_file(files.0.join("master.gsav"))?;
    fs::remove_file(files.0.join("o.-1.-1"))?;
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]]}]));
    files.write("test.sav", raw);
    files.load()
}

fn mounted_world(save: &BnSave, enabled: bool) -> World<'static> {
    let mut w = tactical(save);
    w.enable_mobility(0).unwrap();
    w.enable_environment(save.calendar(), 9).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.enable_resident_webs().unwrap();
    if enabled {
        w.enable_animal_mounts(save.base_height().unwrap()).unwrap();
    }
    w
}

fn state(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Test the exact friendly sentinel, saddle skill thresholds and size using
/// real horse, dog and pig entries. Failed attempts must cost nothing.
#[test]
fn animal_mount_requirements_are_atomic() {
    for (kind, friendly, saddled, skill, allowed) in [
        ("mon_horse", -1, true, 0, false),
        ("mon_horse", -1, true, 1, true),
        ("mon_horse", -1, false, 3, false),
        ("mon_horse", -1, false, 4, true),
        ("mon_horse", -2, true, 4, false),
        ("mon_horse", 0, true, 4, false),
        ("mon_dog", -1, true, 4, false),
        ("mon_pig", -1, true, 4, true),
        ("mon_zombie", -1, true, 4, false),
    ] {
        let mut raw = rider();
        let m = &mut raw["active_monsters"][0];
        m["typeid"] = json!(kind);
        m["hp"] = json!(1);
        m["friendly"] = json!(friendly);
        if !saddled {
            m["effects"] = json!({});
            m.as_object_mut().unwrap().remove("tack_item");
        }
        raw["player"]["skills"]["survival"] = json!(skill);
        let save = native(raw).unwrap();
        let mut w = mounted_world(&save, true);
        let before = state(&w);
        assert_eq!(
            w.can_mount(East),
            allowed,
            "{kind} {friendly} {saddled} {skill}"
        );
        assert_eq!(w.mount_animal(East).is_ok(), allowed);
        if !allowed {
            assert_eq!(state(&w), before);
        }
    }
}

/// BN can save the permanent effect, the physical tack or both. Check
/// the riding skill threshold using each representation in isolation.
#[test]
fn animal_mount_native_saddle_or_equipment_enables_riding() {
    for source in ["monster_saddled", "saddled", "tack_item"] {
        let mut raw = rider();
        let horse = &mut raw["active_monsters"][0];
        if source == "tack_item" {
            horse["effects"] = json!({});
        } else {
            horse.as_object_mut().unwrap().remove("tack_item");
            horse["effects"] = json!({source:effect(source,1)});
        }
        let save = native(raw).unwrap();
        let world = mounted_world(&save, true);
        assert!(world.monsters()[0].saddled(), "{source}");
        assert!(world.can_mount(East), "{source}");
    }
}

/// A 200 kg pig carries 60 kg normally. Count both rider and tack, then
/// prove cargo can make the animal too heavy even for the 4x hard limit.
#[test]
fn animal_mount_cargo_and_height_influence_the_step_price() {
    let mut raw = rider();
    raw["active_monsters"][0]["typeid"] = json!("mon_pig");
    raw["active_monsters"][0]["hp"] = json!(1);
    raw["player"]["base_height"] = json!(200);
    let mut w = mounted_world(&native(raw.clone()).unwrap(), true);
    w.mount_animal(East).unwrap();
    assert_eq!(w.movement_cost(100, false, false), 109);
    raw["active_monsters"][0]["inv"] = json!(vec![json!({"typeid":"medium_storage_battery"}); 10]);
    let mut w = mounted_world(&native(raw).unwrap(), true);
    assert!(w.mount_animal(East).is_err());
    assert_eq!(w.elapsed_moves(), 0);
}

/// The horse takes the web first and receives no autonomous escape roll.
/// A paid attempt frees it without moving. Dismount onto a second web.
#[test]
fn animal_mount_consumes_web_before_player_and_stays_behind_on_dismount() {
    let save = native(rider()).unwrap();
    let mut w = mounted_world(&save, true);
    w.mount_animal(East).unwrap();
    assert_eq!(w.speed(), 300);
    assert_eq!(w.movement_cost(100, false, false), 34);
    let from = w.player();
    let target = from.neighbor(East).unwrap();
    w.add_field(target, Web, 3).unwrap();
    let stamina = w.survivor().unwrap().stamina;
    let before = w.elapsed_moves();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    assert_eq!(w.elapsed_moves() - before, 12);
    assert_eq!(w.survivor().unwrap().stamina, stamina);
    assert_eq!(w.player(), target);
    assert_eq!(w.ridden_animal().unwrap().position, target);
    assert_eq!(w.field_at(target, Web), 0);
    assert_eq!((w.webbed(), w.mount_webbed(), w.speed()), (0, 3, 270));
    w.advance_time(300).unwrap();
    assert_eq!(w.mount_webbed(), 3);
    assert!(w.walking_route(from).is_none());
    assert!(w.set_posture(Posture::Prone).is_err());
    assert_eq!(w.apply(Action::ToggleRun), Outcome::Blocked);
    assert!(w.break_grab().unwrap());
    assert_eq!(w.player(), target);
    assert_eq!(w.mount_webbed(), 0);
    let landing = target.neighbor(South).unwrap();
    w.add_field(landing, Web, 1).unwrap();
    w.dismount_animal(South).unwrap();
    assert_eq!(w.player(), landing);
    assert_eq!(w.webbed(), 1);
    assert!(!w.is_riding());
    assert_eq!(w.monsters()[0].position, target);
    assert!(w.monsters()[0].saddled());
    let mut restored = mounted_world(&save, true);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&w), state(&restored));
}

/// BN temporary ids count even filtered monsters. A low-strength rider
/// escapes a level-three web with a horse's 2d12 and releases both actors.
#[test]
fn animal_mount_native_pair_validates_source_links_and_uses_mount_strength() {
    let mut raw = rider();
    raw["player"]["str_max"] = json!(1);
    raw["player"]["mounted_creature"] = json!(1);
    raw["player"]["effects"] = json!({"riding":effect("riding",1),"webbed":effect("webbed",3)});
    let mut m = raw["active_monsters"][0].take();
    m["pos_abs"] = json!([-7, -7, 0]);
    m["mounted_player_id"] = json!(7);
    m["effects"]["ridden"] = effect("ridden", 1);
    m["effects"]["webbed"] = effect("webbed", 2);
    raw["active_monsters"] =
        json!([{"typeid":"mon_zombie","hp":1,"pos_abs":[-9,-9,0],"friendly":8},m]);
    let save = native(raw.clone()).unwrap();
    let mut w = mounted_world(&save, true);
    assert_eq!((w.webbed(), w.mount_webbed()), (3, 2));
    let p = w.player();
    assert_eq!(w.apply(Action::Step(West)), Outcome::Waited);
    assert_eq!((w.webbed(), w.mount_webbed()), (0, 0));
    assert_eq!(w.player(), p);
    assert_eq!(w.apply(Action::Step(West)), Outcome::Moved);
    let mut copy = mounted_world(&save, true);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&copy), state(&w));
    for (path, bad) in [
        ("/player/mounted_creature", json!(0)),
        ("/active_monsters/1/mounted_player_id", json!(5)),
        ("/active_monsters/1/pos_abs", json!([-6, -7, 0])),
        ("/active_monsters/1/effects/ridden", json!({})),
        ("/player/effects/riding", json!({})),
    ] {
        let mut invalid = raw.clone();
        *invalid.pointer_mut(path).unwrap() = bad;
        assert!(native(invalid).is_err(), "{path}");
    }
}

/// The seed yields 16 then 2 against 1d8. A restored failed escape must
/// continue the same roll stream and keep the mount's slot and position.
#[test]
fn animal_mount_failed_escape_round_trips_and_forgeries_fail_atomically() {
    let mut raw = rider();
    raw["active_monsters"][0]["typeid"] = json!("mon_pig");
    raw["active_monsters"][0]["hp"] = json!(1);
    let save = native(raw).unwrap();
    let mut w = mounted_world(&save, true);
    w.mount_animal(East).unwrap();
    let target = w.player().neighbor(East).unwrap();
    w.add_field(target, Web, 3).unwrap();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    assert!(!w.break_grab().unwrap());
    let snapshot = state(&w);
    assert_eq!(w.mount_webbed(), 3);
    for (path, bad) in [
        ("/mounts/slot", json!(null)),
        ("/mounts/slot", json!(999)),
        ("/mounts/height", json!(222)),
        ("/mounts/rules", json!(0)),
        ("/zones/0/monsters/0/credit", json!(5)),
        ("/zones/0/monsters/0/position/x", json!(65)),
    ] {
        let mut altered = snapshot.clone();
        *altered.pointer_mut(path).unwrap() = bad;
        let invalid: WorldSnapshot = serde_json::from_value(altered).unwrap();
        let mut copy = mounted_world(&save, true);
        let before = state(&copy);
        assert!(
            copy.restore_snapshot(&invalid, |_| unreachable!()).is_err(),
            "{path}"
        );
        assert_eq!(state(&copy), before);
    }
    let original = w.snapshot().unwrap();
    let mut old = mounted_world(&save, false);
    assert!(old.restore_snapshot(&original, |_| unreachable!()).is_err());
    let mut restored = mounted_world(&save, true);
    restored
        .restore_snapshot(&original, |_| unreachable!())
        .unwrap();
    for world in [&mut w, &mut restored] {
        assert!(world.break_grab().unwrap());
        assert_eq!(world.player(), target);
        assert_eq!(world.apply(Action::Step(East)), Outcome::Moved);
    }
    assert_eq!(state(&w), state(&restored));
}

/// Kill a mounted pet through the ordinary field clock. Its harness
/// must fall once at the player's feet and the saved rider link must clear.
#[test]
fn animal_mount_death_releases_the_rider_and_drops_tack() {
    let mut raw = rider();
    raw["active_monsters"][0]["hp"] = json!(1);
    let save = native(raw).unwrap();
    let mut w = mounted_world(&save, true);
    w.mount_animal(East).unwrap();
    let at = w.player();
    w.add_field(at, Fire, 3).unwrap();
    w.advance_time(100).unwrap();
    assert!(!w.is_riding());
    assert!(w.monsters().is_empty());
    assert_eq!(
        w.instances()
            .filter(|it| it.position == Some(at) && w.item_id(it.kind) == "horse_tack")
            .count(),
        1
    );
    let mut copy = mounted_world(&save, true);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&w), state(&copy));
}

fn wild_animal(kind: &str, food: &str) -> Value {
    let mut raw = rider();
    raw["player"]["worn"] = json!([{"typeid":"backpack"}]);
    raw["player"]["inv"] = json!([{"typeid":food},{"typeid":"horse_tack"}]);
    raw["active_monsters"] = json!([{"typeid":kind, "friendly":0, "pos_abs":[-6,-7,0],"hp":1}]);
    raw
}

fn cared_world(save: &BnSave) -> World<'static> {
    let mut world = mounted_world(save, true);
    world.enable_animal_care().unwrap();
    world
}

/// Feeding spends one portion. Moving an actual saddle between rider and
/// horse must conserve their combined mass through a save and a remount.
#[test]
fn animal_care_tames_and_remounts_with_the_same_physical_saddle() {
    let save = native(wild_animal("mon_horse", "cattlefodder")).unwrap();
    let mut w = cared_world(&save);
    let info = w.animal_care(&w.monsters()[0]).unwrap();
    assert!(!info.tame && info.can_feed);
    let food = info.food_id.unwrap();
    let tack = info.tack_id.unwrap();
    let before = state(&w);
    assert!(w.toggle_animal_tack(East).is_err());
    assert!(w.mount_animal(East).is_err());
    assert_eq!(state(&w), before);
    w.feed_animal(East).unwrap();
    assert!(w.instance(food).is_none());
    assert_eq!(
        w.monsters()[0].attitude(w.player()),
        crt_core::MonsterAttitude::Friend
    );
    let fed = w.animal_care(&w.monsters()[0]).unwrap();
    assert!(fed.tame && !fed.can_feed);
    assert_eq!(fed.well_fed_seconds, 86400 - w.elapsed_moves() / 100);
    assert_eq!(fed.weight_mg + 300_000, info.weight_mg);
    assert!(!w.can_mount(East));
    let time = w.elapsed_moves();
    w.toggle_animal_tack(East).unwrap();
    assert_eq!(w.elapsed_moves(), time);
    assert!(w.instance(tack).is_none() && w.cargo_item(tack).is_some());
    assert_eq!(
        w.animal_care(&w.monsters()[0]).unwrap().weight_mg,
        fed.weight_mg
    );
    w.mount_animal(East).unwrap();
    let mut copy = cared_world(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&w), state(&copy));
    for world in [&mut w, &mut copy] {
        world.dismount_animal(West).unwrap();
        world.toggle_animal_tack(East).unwrap();
        assert_eq!(world.instance(tack).unwrap().position, None);
        assert!(world.cargo_item(tack).is_none());
        assert!(!world.can_mount(East));
        world.toggle_animal_tack(East).unwrap();
        world.mount_animal(East).unwrap();
        assert_eq!(
            world
                .animal_care(world.ridden_animal().unwrap())
                .unwrap()
                .tack_id,
            Some(tack)
        );
    }
    assert_eq!(state(&w), state(&copy));
}

/// The BN diet, tamer traits and skill gates must reject the wrong food,
/// a feral character and an untrained saddler without taking anything.
#[test]
fn animal_care_checks_species_traits_and_survival_before_spending() {
    for (kind, food, mutation, allowed) in [
        ("mon_horse", "dogfood", None, false),
        ("mon_horse", "cattlefodder", Some("PROF_FERAL"), false),
        ("mon_moose", "cattlefodder", None, false),
        ("mon_moose", "cattlefodder", Some("ANIMALEMPATH"), true),
        ("mon_dog", "dogfood", None, true),
        ("mon_zombie", "dogfood", None, false),
    ] {
        let mut raw = wild_animal(kind, food);
        if let Some(id) = mutation {
            raw["player"]["mutations"] = json!({(id):{}});
        }
        raw["player"]["skills"]["survival"] = json!(0);
        let save = native(raw).unwrap();
        let mut w = cared_world(&save);
        let before = state(&w);
        assert_eq!(w.feed_animal(East).is_ok(), allowed, "{kind} {mutation:?}");
        if !allowed {
            assert_eq!(state(&w), before);
        }
        let before = state(&w);
        assert!(w.toggle_animal_tack(East).is_err());
        assert_eq!(state(&w), before);
    }
}

/// Give the horse a loose spare and a distinct worn harness. Removing the
/// latter and putting it back must leave exactly two items after death.
#[test]
fn animal_care_recovers_native_tack_only_once_and_keeps_loose_cargo() {
    for reattach in [false, true] {
        let mut raw = rider();
        raw["player"]["worn"] = json!([{"typeid":"backpack"}]);
        let m = &mut raw["active_monsters"][0];
        m["inv"] = json!([{"typeid":"horse_tack"}]);
        m["hp"] = json!(1);
        m["effects"] = json!({"well_fed":effect("well_fed",1)});
        let save = native(raw).unwrap();
        let mut w = cared_world(&save);
        let before = w.animal_care(&w.monsters()[0]).unwrap();
        assert_eq!(before.well_fed_seconds, 1);
        assert!(before.removable);
        w.toggle_animal_tack(East).unwrap();
        let after = w.animal_care(&w.monsters()[0]).unwrap();
        assert_eq!(before.weight_mg, after.weight_mg);
        let id = after.tack_id.unwrap();
        if reattach {
            w.toggle_animal_tack(East).unwrap();
        }
        let mut copy = cared_world(&save);
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        let at = copy.monsters()[0].position;
        copy.add_field(at, Fire, 3).unwrap();
        copy.advance_time(100).unwrap();
        assert!(copy.monsters().is_empty());
        assert_eq!(
            copy.instances()
                .filter(|it| copy.item_id(it.kind) == "horse_tack")
                .count(),
            2
        );
        assert_eq!(copy.instance(id).unwrap().position, reattach.then_some(at));
        assert!(copy.cargo_item(id).is_none());
        let mut done = cared_world(&save);
        done.restore_snapshot(&copy.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(state(&done), state(&copy));
    }
}

/// A flag without physical equipment cannot mint a new saddle. A forged
/// animal deadline or an orphan cargo id must also fail on an untouched copy.
#[test]
fn animal_care_rejects_phantom_tack_and_cross_revision_state() {
    let mut raw = rider();
    raw["active_monsters"][0]
        .as_object_mut()
        .unwrap()
        .remove("tack_item");
    let mut w = cared_world(&native(raw).unwrap());
    let before = state(&w);
    assert!(w.toggle_animal_tack(East).is_err());
    assert_eq!(state(&w), before);
    let save = native(wild_animal("mon_horse", "cattlefodder")).unwrap();
    let mut w = cared_world(&save);
    w.feed_animal(East).unwrap();
    w.toggle_animal_tack(East).unwrap();
    let snapshot = state(&w);
    for (path, value) in [
        ("/mounts/care", json!(0)),
        ("/zones/0/monsters/0/timers/care/fed_until", json!(99999999)),
        ("/zones/0/monsters/0/timers/care/fed_until", json!(0)),
        ("/zones/0/monsters/0/timers/care/tack_removed", json!(true)),
        ("/zones/0/monsters/0/timers/care/tack", json!(null)),
        ("/zones/0/monsters/0/timers/care/tack", json!(9999)),
    ] {
        let mut row = snapshot.clone();
        *row.pointer_mut(path).unwrap() = value;
        let forged: WorldSnapshot = serde_json::from_value(row).unwrap();
        let mut fresh = cared_world(&save);
        let before = state(&fresh);
        assert!(
            fresh.restore_snapshot(&forged, |_| unreachable!()).is_err(),
            "{path}"
        );
        assert_eq!(state(&fresh), before);
    }
    let mut old = mounted_world(&save, true);
    assert!(old
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    let before = state(&old);
    assert!(old.feed_animal(East).is_err());
    assert_eq!(state(&old), before);
}

/// Mounting moves the rider silently. Compare the live field at both
/// positions with the field rebuilt from a partial-turn checkpoint.
#[test]
fn animal_mount_scent_is_current_before_the_first_step() {
    let save = native(rider()).unwrap();
    let initial = || {
        let mut w = mounted_world(&save, true);
        w.enable_senses(save.calendar()).unwrap();
        w
    };
    let mut w = initial();
    w.mount_animal(East).unwrap();
    for (elapsed, trail) in [(34, 160), (134, 159)] {
        if elapsed == 134 {
            w.dismount_animal(South).unwrap();
        }
        assert_eq!(w.elapsed_moves(), elapsed);
        let horse = w.monsters()[0].position;
        assert_eq!(w.scent_at(w.player()), 160);
        assert_eq!(w.scent_at(horse), trail);
        let mut copy = initial();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        for p in [horse, w.player()] {
            assert_eq!(copy.scent_at(p), w.scent_at(p));
        }
    }
}

fn leashed_horse(save: &BnSave) -> World<'static> {
    let mut w = cared_world(save);
    w.enable_native_rescue_dogs().unwrap();
    w.enable_native_animal_followers().unwrap();
    w.enable_native_pet_leashes().unwrap();
    w
}

/// Mounting undoes a tether without taking the leash. Removing both the
/// rope and saddle must not change which loose items fall when the pet dies.
#[test]
fn pet_leashes_preserve_mount_equipment_and_drop_each_instance_once() {
    use crt_core::LeashAction::{Attach, Remove};
    for refit in [false, true] {
        let mut raw = rider();
        raw["player"]["worn"] = json!([{"typeid":"backpack"}]);
        let m = &mut raw["active_monsters"][0];
        m["hp"] = json!(1);
        m["inv"] = json!([{"typeid":"rope_6"}]);
        m["tied_item"] = json!({"typeid":"rope_6"});
        m["battery_item"] = json!({"typeid":"light_battery_cell"});
        for name in ["pet", "leashed", "tied"] {
            m["effects"][name] = effect(name, 1);
        }
        let save = native(raw).unwrap();
        let mut w = leashed_horse(&save);
        assert!(w.pet_leash(&w.monsters()[0]).unwrap().tied);
        w.mount_animal(East).unwrap();
        let leash = w.pet_leash(w.ridden_animal().unwrap()).unwrap();
        assert!(leash.leashed && !leash.tied && leash.native_rope);
        assert!(w.leash_actions(East).is_empty());
        w.dismount_animal(West).unwrap();
        w.toggle_animal_tack(East).unwrap();
        let care = w.animal_care(&w.monsters()[0]).unwrap();
        let tack = care.tack_id.unwrap();
        w.interact_pet_leash(East, Remove).unwrap();
        let rope = w
            .instances()
            .find(|it| w.item_id(it.kind) == "rope_6" && it.position.is_none())
            .unwrap();
        assert_eq!(
            w.animal_care(&w.monsters()[0]).unwrap().weight_mg,
            care.weight_mg + w.dimensions(rope).0
        );
        if refit {
            w.interact_pet_leash(East, Attach(rope.id)).unwrap();
            w.toggle_animal_tack(East).unwrap();
        }
        let mut copy = leashed_horse(&save);
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(state(&copy), state(&w));
        let at = copy.monsters()[0].position;
        copy.add_field(at, Fire, 3).unwrap();
        copy.advance_time(100).unwrap();
        assert!(copy.monsters().is_empty());
        for id in [rope.id, tack] {
            assert_eq!(copy.instance(id).unwrap().position, refit.then_some(at));
            assert!(copy.cargo_item(id).is_none());
        }
        for (kind, count) in [("rope_6", 2), ("horse_tack", 1), ("light_battery_cell", 1)] {
            assert_eq!(
                copy.instances()
                    .filter(|it| copy.item_id(it.kind) == kind)
                    .count(),
                count
            );
        }
        let mut end = leashed_horse(&save);
        end.restore_snapshot(&copy.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(state(&end), state(&copy));
    }
}

#[path = "mounts/fear.rs"]
mod fear;

#[path = "mounts/stairs.rs"]
mod stairs;

#[path = "mounts/combat.rs"]
mod combat;

#[path = "mounts/push.rs"]
mod push;

#[path = "mounts/companions.rs"]
mod companions;

/// BN sets the temple traps off for the survivor on foot only. The same trap
/// is stepped on once on foot, so that the mounted case cannot pass because
/// the rule is off, and then on the horse with and without mounted travel.
#[test]
fn a_rider_does_not_set_off_the_temple_traps() {
    let temple_world = |id: &str, rides: bool, travel: bool| {
        let mut raw = rider();
        if !rides {
            raw["active_monsters"] = json!([]);
        }
        let files = Files::new();
        fs::remove_file(files.0.join("master.gsav")).unwrap();
        fs::remove_file(files.0.join("o.-1.-1")).unwrap();
        // The survivor is at 5,5; a rider first moves onto the horse at 6,5.
        files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
            "terrain":[["t_floor",144]],"traps":[[if rides { 7 } else { 6 },5,id]]}]));
        files.write("test.sav", raw);
        let save = files.load().unwrap();
        let mut w = mounted_world(&save, rides);
        if travel {
            w.enable_animal_care().unwrap();
            w.enable_mounted_travel().unwrap();
        }
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w.enable_settlement(save.calendar()).unwrap();
        w.enable_traps(8).unwrap();
        w
    };
    for id in ["tr_temple_flood", "tr_temple_toggle"] {
        let mut walker = temple_world(id, false, false);
        assert_eq!(walker.apply(Action::Step(East)), Outcome::Moved);
        assert!(walker.trap_event().unwrap().effect.is_some(), "{id}");
        for travel in [false, true] {
            let mut w = temple_world(id, true, travel);
            w.mount_animal(East).unwrap();
            assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
            assert!(w.is_riding());
            assert!(w.trap_event().map_or(true, |e| e.effect.is_none()), "{id}");
            assert!(w.timed_events().is_empty());
        }
    }
}

/// A rider cannot use a carrier. A saddled horse fits only the carrier of DinoMod. The save with the horse
/// inside opens again, and the horse comes out with its saddle.
#[test]
fn a_saddled_horse_stays_saddled_in_a_carrier() {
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
    let save = native(rider()).unwrap();
    let fresh = || {
        let mut w = mounted_world(&save, true);
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        let kind = data.item_kind("dino_carrier").unwrap();
        let carrier = w.give_starting_item(kind).unwrap();
        (w, carrier)
    };
    let (mut riding, carrier) = fresh();
    riding.mount_animal(East).unwrap();
    assert_eq!(
        riding.carrier_targets(carrier),
        Err(crt_core::CarrierDenial::Mounted)
    );
    let (mut w, carrier) = fresh();
    let horse = |w: &World<'_>| state(w)["zones"][0]["monsters"][0].clone();
    let before = horse(&w);
    assert!(before.is_object());
    let at = w.monsters()[0].position;
    let slot = w
        .item_uses()
        .into_iter()
        .find(|u| u.item == carrier)
        .unwrap()
        .slot;
    w.use_item_at(carrier, slot, at).unwrap();
    assert!(w.monsters().is_empty());
    let saved: WorldSnapshot = w.snapshot().unwrap();
    let mut back = fresh().0;
    back.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(state(&back), state(&w));
    back.use_item_at(carrier, slot, at).unwrap();
    assert_eq!(horse(&back), before);
    CATALOG.with(|c| c.set(None));
}
