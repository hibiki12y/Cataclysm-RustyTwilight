use super::*;
use crate::catalog::checkout::data as catalog;
use crate::{
    Action, AttackSource, BodyPart, Calendar, Catalog, Cell, Direction::East, Outcome, Survivor,
    TrapPlacement, WorldSnapshot,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const START: Point = Point { x: 1, y: 1 };
const EAST: Point = Point { x: 2, y: 1 };
const BEYOND: Point = Point { x: 3, y: 1 };

fn level(terrain: &str, id: &'static str) -> World<'static> {
    let data = catalog();
    let floor = Cell {
        terrain: data.terrain("t_floor").unwrap(),
        furniture: None,
    };
    let mut cells = vec![floor; 21];
    cells[9].terrain = data.terrain(terrain).unwrap();
    let mut map = Map::from_cells(data, 7, 3, cells);
    if !id.is_empty() {
        assert!(data.trap(id).is_some());
        map.initial_traps.push(TrapPlacement { position: EAST, id });
    }
    World::new(map, START).unwrap()
}

fn initial(terrain: &str, id: &'static str) -> World<'static> {
    armed(level(terrain, id))
}
fn armed(mut w: World<'static>) -> World<'static> {
    w.set_survivor(Survivor::new(catalog())).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w
}
fn trapped(id: &'static str, seed: u64) -> World<'static> {
    let mut w = initial("t_floor", id);
    w.enable_traps(seed).unwrap();
    w
}
fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// A hidden mine must not change route estimates or leak to the player when a preview crosses it.
/// Waiting discovers the same tile and then excludes it from automatic travel.
#[test]
fn hidden_until_searched_and_planning_does_not_roll() {
    let mut w = trapped("tr_landmine_buried", 40);
    assert!(!w.trap_alert());
    assert!(w.known_traps().next().is_none());
    assert!(!w.can_disarm_trap(EAST));
    let before = saved(&w);
    assert_eq!(w.walking_route(EAST).unwrap().steps, [East]);
    let mut trial = w.navigation_copy();
    assert_eq!(trial.apply(Action::Step(East)), Outcome::Moved);
    assert_eq!(trial.damage_taken(), 0);
    assert_eq!(saved(&w), before);
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    assert_eq!(w.trap_event().unwrap().outcome, TrapOutcome::Spotted);
    assert!(w.trap_alert());
    assert!(w.can_disarm_trap(EAST));
    assert!(w.walking_route(EAST).is_none());
    assert!(!w.walking_route(BEYOND).unwrap().steps.starts_with(&[East]));
    w.apply(Action::Wait);
    assert!(w.trap_event().is_none());
}

/// Two independent streams let the same nailboard be safely crossed or cut both legs.
/// A successful disarm creates a physical item only once, even after reloading a parked floor.
#[test]
fn known_board_can_be_avoided_or_cut_and_recovered_once() {
    let mut avoided = trapped("tr_nailboard", 0);
    assert_eq!(avoided.apply(Action::Step(East)), Outcome::Moved);
    assert_eq!(avoided.trap_event().unwrap().outcome, TrapOutcome::Avoided);
    assert!(avoided.dangerous_trap(EAST));
    assert_eq!(avoided.damage_taken(), 0);
    let mut hurt = trapped("tr_nailboard", 8);
    assert_eq!(hurt.apply(Action::Step(East)), Outcome::Moved);
    assert_eq!(hurt.trap_event().unwrap().outcome, TrapOutcome::Triggered);
    for leg in [BodyPart::LegL, BodyPart::LegR] {
        let part = hurt.injuries().unwrap().part(leg);
        assert!((6..=10).contains(&(part.max_hp - part.hp)));
    }
    assert!(hurt
        .combat_report()
        .unwrap()
        .attacks
        .iter()
        .all(|a| a.source == AttackSource::Trap));
    let mut loaded = trapped("tr_nailboard", 8);
    loaded
        .restore_snapshot(&hurt.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&loaded), saved(&hurt));
    let mut w = trapped("tr_nailboard", 8);
    assert_eq!(w.disarm_trap(EAST).unwrap(), TrapOutcome::Disarmed);
    assert_eq!(w.trap_event().unwrap().recovered, 1);
    let item = w.instances().next().unwrap();
    assert_eq!(item.position, Some(EAST));
    assert_eq!(w.item_id(item.kind), "board_trap");
    w.enter_zone("cellar", Some(level("t_floor", "tr_nailboard")))
        .unwrap();
    assert!(w.dangerous_trap(EAST));
    assert!(w.items_at(EAST).is_empty());
    let mut fresh = trapped("tr_nailboard", 8);
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |id| {
            assert_eq!(id, "cellar");
            Ok(level("t_floor", "tr_nailboard"))
        })
        .unwrap();
    assert_eq!(saved(&fresh), saved(&w));
    fresh.enter_zone("valley", None).unwrap();
    assert!(fresh.known_trap(EAST).is_none());
    assert_eq!(fresh.instance(item.id).unwrap().position, Some(EAST));
    let before = saved(&fresh);
    assert!(fresh.disarm_trap(EAST).is_err());
    assert_eq!(saved(&fresh), before);
}

/// A built-in pit wins over a removable board on the same tile and remains after the fall.
#[test]
fn terrain_pits_injure_and_cannot_be_disarmed() {
    for (terrain, id) in [
        ("t_pit", "tr_pit"),
        ("t_pit_spiked", "tr_spike_pit"),
        ("t_pit_glass", "tr_glass_pit"),
        ("t_lava", "tr_lava"),
    ] {
        let mut w = initial(terrain, "tr_nailboard");
        w.enable_traps(8).unwrap();
        assert_eq!(w.known_trap(EAST).unwrap().id, id);
        assert!(w.disarm_trap(EAST).is_err());
        assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
        assert_eq!(w.trap_event().unwrap().outcome, TrapOutcome::Triggered);
        assert!(w.damage_taken() > 0, "{terrain}");
        assert_eq!(w.known_trap(EAST).unwrap().id, id);
        if terrain != "t_lava" {
            assert!(w.elapsed_moves() >= 400);
        }
    }
}

/// The BN alarm can be salvaged, almost disarmed or set off in the survivor's face.
/// Its trigger produces noise at the trap and a reusable can alarm.
#[test]
fn can_alarm_distinguishes_three_disarm_outcomes() {
    for (seed, outcome) in [
        (9, TrapOutcome::Disarmed),
        (30, TrapOutcome::Failed),
        (8, TrapOutcome::Misfire),
    ] {
        let mut w = trapped("tr_can_alarm", seed);
        assert_eq!(w.disarm_trap(EAST).unwrap(), outcome);
        assert_eq!(w.trap_event().unwrap().outcome, outcome);
        assert_eq!(w.elapsed_moves(), 100);
        assert_eq!(
            w.sound_at(EAST),
            if outcome == TrapOutcome::Misfire {
                25
            } else {
                0
            }
        );
        if outcome == TrapOutcome::Failed {
            assert!(w.dangerous_trap(EAST));
            assert!(w.items_at(EAST).is_empty());
        } else {
            assert!(!w.dangerous_trap(EAST));
            assert_eq!(w.item_id(w.item_at(EAST).unwrap()), "can_alarm_trap");
        }
        let mut fresh = trapped("tr_can_alarm", seed);
        fresh
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(saved(&fresh), saved(&w));
    }
}

/// A triggered jaw trap costs escape time. Spent glass caltrops leave three shards,
/// while dismantling a loaded shotgun returns live shells rather than spent hulls.
#[test]
fn one_shot_traps_have_separate_trigger_and_disarm_loot() {
    let mut w = trapped("tr_beartrap", 8);
    w.apply(Action::Step(East));
    assert_eq!(w.elapsed_moves(), 400);
    assert!(w.damage_taken() >= 30);
    assert!(w.known_trap(EAST).is_none());
    let mut glass = trapped("tr_caltrops_glass", 8);
    glass.apply(Action::Step(East));
    assert_eq!(glass.sound_at(EAST), 60);
    assert_eq!(
        glass.items_at(EAST),
        &[(catalog().item_kind("glass_shard").unwrap(), 3)]
    );
    for (triggered, ammo) in [(true, "shot_hull"), (false, "shot_00")] {
        let mut gun = trapped("tr_shotgun_2", 8);
        if triggered {
            gun.apply(Action::Step(East));
        } else {
            assert_eq!(gun.disarm_trap(EAST).unwrap(), TrapOutcome::Disarmed);
        }
        assert!(gun
            .items_at(EAST)
            .contains(&(catalog().item_kind(ammo).unwrap(), 2)));
        assert!(gun.known_trap(EAST).is_none());
    }
}

/// Both BN mine variants use the combat blast path and remove their placement even on death.
#[test]
fn mines_and_boobytraps_damage_every_exposed_actor() {
    for (id, seed) in [
        ("tr_landmine", 8),
        ("tr_landmine_buried", 8),
        ("tr_boobytrap", 41),
    ] {
        let mut w = trapped(id, seed);
        w.spawn_monster(BEYOND, "mon_zombie").unwrap();
        w.apply(Action::Step(East));
        assert_eq!(w.trap_event().unwrap().outcome, TrapOutcome::Triggered);
        assert!(w.damage_taken() > 0 && w.monsters().is_empty(), "{id}");
        assert_eq!(w.kills(), 1);
        assert_eq!(w.sound_at(EAST), 150);
        assert!(w.known_trap(EAST).is_none());
        assert!(w
            .combat_report()
            .unwrap()
            .attacks
            .iter()
            .all(|a| a.source == AttackSource::Blast));
        let mut restored = trapped(id, seed);
        restored.spawn_monster(BEYOND, "mon_zombie").unwrap();
        restored
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(saved(&restored), saved(&w));
    }
}

/// A pursuing zombie steps on the trap before attacking. A flying actor on the same
/// square never spends the trap or changes its random stream.
#[test]
fn pursuit_fires_traps_and_real_kills_leave_bodies() {
    let mut w = trapped("tr_dissector", 8);
    w.spawn_monster(BEYOND, "mon_zombie").unwrap();
    w.enable_lifecycle(42).unwrap();
    for _ in 0..4 {
        w.apply(Action::Wait);
        if w.trap_event().is_some() {
            break;
        }
    }
    assert_eq!(
        w.trap_event().unwrap().monster.as_deref(),
        Some("mon_zombie")
    );
    assert_eq!(w.kills(), 1);
    assert_eq!(w.corpses().next().unwrap().position, EAST);
    assert_eq!(w.damage_taken(), 0);
    let mut flying = trapped("tr_landmine", 8);
    flying.spawn_monster(EAST, "mon_manhack").unwrap();
    assert!(!flying.can_disarm_trap(EAST));
    let before = saved(&flying);
    flying.on_monster_trap(0, 0);
    assert_eq!(saved(&flying), before);
}

/// Capture known, spent and observed state separately. A changed seed, layout, duplicate
/// key, hidden id or impossible report must fail before replacing the initial world.
#[test]
fn altered_trap_saves_are_rejected_atomically() {
    let mut w = trapped("tr_nailboard", 8);
    w.disarm_trap(EAST).unwrap();
    let original = saved(&w);
    let mut target = trapped("tr_nailboard", 8);
    let before = saved(&target);
    // A local event still uses the old save shape. An explicit origin
    // must name an adjacent foreign map, never this map or an unknown one.
    assert!(original["traps"]["last"].get("zone").is_none());
    let old: WorldSnapshot = serde_json::from_value(original.clone()).unwrap();
    let mut loaded = target.clone();
    loaded.restore_snapshot(&old, |_| unreachable!()).unwrap();
    assert!(loaded.trap_event().unwrap().zone.is_none());
    assert_eq!(saved(&loaded), original);
    for zone in [w.active_zone(), "missing"] {
        let mut altered = original.clone();
        altered["traps"]["last"]["zone"] = json!(zone);
        let snap: WorldSnapshot = serde_json::from_value(altered).unwrap();
        assert!(target.restore_snapshot(&snap, |_| unreachable!()).is_err());
        assert_eq!(saved(&target), before);
    }
    for (pointer, value) in [
        ("/traps/areas/valley/known", json!([[9, "tr_nailboard"]])),
        ("/traps/areas/valley/removed", json!([9, 9])),
        ("/traps/areas/valley/removed", json!([10])),
        ("/traps/areas/valley/layout", json!(0)),
        ("/traps/areas", json!({})),
        ("/traps/last/id", json!("tr_landmine")),
        ("/traps/last/recovered", json!(0)),
        ("/traps/last/position/x", json!(65535)),
        ("/traps/last/monster", json!("mon_zombie")),
        ("/traps", Value::Null),
    ] {
        let mut altered = original.clone();
        *altered.pointer_mut(pointer).unwrap() = value;
        let snap: WorldSnapshot = serde_json::from_value(altered).unwrap();
        assert!(
            target.restore_snapshot(&snap, |_| unreachable!()).is_err(),
            "{pointer}"
        );
        assert_eq!(saved(&target), before);
    }
    let snap = w.snapshot().unwrap();
    for mut other in [
        trapped("tr_nailboard", 7),
        trapped("tr_glass", 8),
        initial("t_floor", "tr_nailboard"),
    ] {
        assert!(other.restore_snapshot(&snap, |_| unreachable!()).is_err());
    }
}

/// Campaigns predating traps ignore placement changes and serialize no new state.
/// Opting into trap rules makes the same change an incompatibility.
#[test]
fn old_worlds_keep_their_map_identity_and_movement() {
    let mut old = initial("t_floor", "tr_landmine");
    old.apply(Action::Step(East));
    assert_eq!(old.damage_taken(), 0);
    assert!(saved(&old).get("traps").is_none());
    let mut legacy = initial("t_floor", "tr_beartrap");
    legacy
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&legacy), saved(&old));
    let mut upgraded = trapped("tr_landmine", 8);
    assert!(upgraded
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}

/// Bootstrap a below-ground start without identifying traps on the transit floor.
/// Re-enter through a paid crossing and keep the lethal mine report and full cost.
#[test]
fn starts_only_observe_the_final_floor_and_paid_landings_trigger() {
    let mut w = initial("t_floor", "tr_landmine");
    w.prepare_traps(8).unwrap();
    w.enter_zone_at("shaft", Some(level("t_floor", "tr_nailboard")), START)
        .unwrap();
    assert!(w.known_traps().next().is_none());
    w.finish_start_observation().unwrap();
    assert_eq!(w.known_trap(EAST).unwrap().id, "tr_nailboard");
    w.enter_zone_at("valley", None, EAST).unwrap();
    assert!(w.known_traps().next().is_none());
    w.advance_travel(100).unwrap();
    assert_eq!(w.elapsed_moves(), 100);
    assert_eq!(w.trap_event().unwrap().outcome, TrapOutcome::Triggered);
    assert_eq!(w.hp(), 0);
    let mut fresh = initial("t_floor", "tr_landmine");
    fresh.prepare_traps(8).unwrap();
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| {
            Ok(level("t_floor", "tr_nailboard"))
        })
        .unwrap();
    assert_eq!(saved(&fresh), saved(&w));
}

/// A fake discovery cannot reveal a missing, duplicate, out-of-bounds or mismatched trap.
/// Earlier combat snapshots also reject a new trap damage record.
#[test]
fn knowledge_and_damage_reports_are_bound_to_enabled_traps() {
    let pristine = trapped("tr_nailboard", 8);
    let mut saved_state = saved(&pristine);
    for known in [
        json!([[9, "tr_landmine"]]),
        json!([[9, "tr_nailboard"], [9, "tr_nailboard"]]),
        json!([[21, "tr_nailboard"]]),
        json!([[8, "tr_nailboard"]]),
    ] {
        saved_state["traps"]["areas"]["valley"]["known"] = known;
        let snapshot = serde_json::from_value(saved_state.clone()).unwrap();
        assert!(pristine
            .clone()
            .restore_snapshot(&snapshot, |_| unreachable!())
            .is_err());
    }
    let mut hurt = pristine.clone();
    hurt.apply(Action::Step(East));
    let mut altered = saved(&hurt);
    altered.as_object_mut().unwrap().remove("traps");
    let snapshot = serde_json::from_value(altered).unwrap();
    let mut legacy = initial("t_floor", "tr_nailboard");
    assert!(legacy
        .restore_snapshot(&snapshot, |_| unreachable!())
        .is_err());
}

/// A trap can still deal the primary hit when the spellbook cannot represent
/// its secondary status. Use the original damage type and random power interval.
#[test]
fn spell_traps_deal_their_catalog_damage_and_seed_fire() {
    use crate::DamageType::*;
    for (id, kind, range) in [
        ("tr_tripwire_incendiary", Heat, 20..=30),
        ("tr_tripwire_acid", Acid, 15..=25),
        ("tr_tripwire_shock", Electric, 25..=40),
        ("tr_snare_spear", Stab, 25..=45),
        ("tr_emp", Electric, 5..=15),
    ] {
        let mut w = trapped(id, 56);
        w.apply(Action::Step(East));
        let hit = &w.combat_report().unwrap_or_else(|| panic!("{id}")).attacks[0].damage[0];
        assert_eq!(hit.kind, kind);
        assert!(range.contains(&hit.dealt), "{id}");
    }
    let mut w = initial("t_floor", "tr_mine_incendiary");
    w.enable_environment(Calendar::default(), 8).unwrap();
    w.enable_traps(8).unwrap();
    w.apply(Action::Step(East));
    for at in [START, EAST, BEYOND] {
        assert!(w.field_at(at, crate::FieldKind::Fire) > 0);
    }
}

/// The central mine can see and damage the survivor, but the intact wall shields
/// a second actor. This uses the same line of effect as an explosive cartridge.
#[test]
fn wall_between_a_mine_and_target_stops_fragments() {
    let base = level("t_floor", "tr_landmine");
    let mut cells = vec![base.map().at(START).unwrap(); 21];
    cells[10].terrain = catalog().terrain("t_wall").unwrap();
    let mut map = Map::from_cells(catalog(), 7, 3, cells);
    map.initial_traps = base.map.initial_traps.clone();
    let mut w = armed(World::new(map, START).unwrap());
    w.enable_traps(8).unwrap();
    w.spawn_monster(Point { x: 4, y: 1 }, "mon_zombie").unwrap();
    let hp = w.monsters()[0].hp;
    w.apply(Action::Step(East));
    assert_eq!(w.monsters()[0].hp, hp);
    assert!(w.damage_taken() > 0);
}

/// A real vehicle covering a mine prevents disarming it or stepping on it.
/// Boarding and exiting the bike never consumes the mine under its wheels.
#[test]
fn vehicle_mounts_keep_covered_traps_intact() {
    use crate::vehicles::VehicleAction::{Board, Exit};
    let mut w = trapped("tr_landmine", 8);
    w.enable_vehicles(catalog().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    let bike = w.spawn_vehicle("bicycle", BEYOND, East, 0).unwrap();
    assert!(w.vehicle_at(EAST).is_some());
    assert!(!w.can_disarm_trap(EAST));
    w.vehicle_action(bike, Board).unwrap();
    assert_eq!(w.damage_taken(), 0);
    w.vehicle_action(bike, Exit).unwrap();
    assert!(w.dangerous_trap(EAST));
    assert!(w.trap_event().is_none());
}

/// After crossing floors a pursuing zombie must hit the landing trap exactly once.
/// The saved corpse remains linked to its original spawn slot on the upper floor.
#[test]
fn a_pursuer_can_die_on_a_stair_landing_and_stay_dead_on_restore() {
    let mut fresh = initial("t_stairs_down", "");
    fresh.enable_monster_tactics().unwrap();
    fresh.enable_advanced_tactics().unwrap();
    fresh.enable_lifecycle(42).unwrap();
    fresh
        .spawn_monster(Point { x: 4, y: 1 }, "mon_zombie")
        .unwrap();
    fresh.enable_traps(8).unwrap();
    let mut w = fresh.clone();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    let lower = || level("t_stairs_up", "tr_dissector");
    w.enter_zone_at("level/0/0/-1", Some(lower()), EAST)
        .unwrap();
    assert_eq!(w.approaching_monsters(), 1);
    // A direct interaction with that parked floor supersedes the stair
    // chase even partway through a turn. The new clock must still reload.
    let mut contacted = w.clone();
    contacted.advance_time(1).unwrap();
    contacted.touch_parked_area("valley");
    assert_eq!(contacted.approaching_monsters(), 0);
    let mut restored = fresh.clone();
    restored
        .restore_snapshot(&contacted.snapshot().unwrap(), |_| Ok(lower()))
        .unwrap();
    assert_eq!(saved(&restored), saved(&contacted));
    w.advance_travel(100).unwrap();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    w.advance_time(800).unwrap();
    assert_eq!(w.approaching_monsters(), 0);
    assert_eq!(w.kills(), 1);
    assert_eq!(w.corpses().next().unwrap().position, EAST);
    assert!(w.monsters().is_empty());
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| Ok(lower()))
        .unwrap();
    assert_eq!(saved(&fresh), saved(&w));
}

/// What: a hallucination that hunts the survivor stays behind on the stairs.
/// Why: it is no creature of its floor, so the save could not say where it came
/// from. How: imagine a zombie beside the stairs, go down and save.
#[test]
fn a_hallucination_does_not_follow_over_the_stairs() {
    let mut fresh = initial("t_stairs_down", "");
    fresh.enable_wave(crate::Wave::CURRENT).unwrap();
    fresh.enable_monster_tactics().unwrap();
    fresh.enable_advanced_tactics().unwrap();
    fresh.enable_lifecycle(42).unwrap();
    let mut w = fresh.clone();
    w.spawn_hallucination("mon_zombie", Point { x: 4, y: 1 })
        .unwrap();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    let lower = || level("t_stairs_up", "");
    w.enter_zone_at("level/0/0/-1", Some(lower()), EAST)
        .unwrap();
    assert_eq!(w.approaching_monsters(), 0);
    w.advance_time(800).unwrap();
    assert!(w.monsters().is_empty());
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| Ok(lower()))
        .unwrap();
    assert_eq!(saved(&fresh), saved(&w));
}

/// A failed placement in an already full ground stack must not partially salvage
/// the shotgun, consume moves, remove the trap or change the next random roll.
#[test]
fn full_ground_stack_rolls_back_every_part_of_disarming() {
    let mut w = trapped("tr_shotgun_2", 8);
    let ammo = catalog().item_kind("shot_00").unwrap();
    w.place_item(EAST, ammo, u16::MAX).unwrap();
    let before = saved(&w);
    assert!(w.disarm_trap(EAST).is_err());
    assert_eq!(saved(&w), before);
    assert!(w.can_disarm_trap(EAST));
}

mod deployment;
mod strange;
mod utilities;

/// BN `check_empty` refuses every trap, a benign or a hidden one too, also
/// while the trap rules are off. A removed trap refuses nothing, and a
/// construction without `check_empty` does not ask.
#[test]
fn check_empty_refuses_every_trap_until_it_is_removed() {
    let trap = "trap on the construction site";
    let asked = |w: &World<'_>, id: &str| {
        let recipes = catalog().recipe_catalog().unwrap();
        w.construction_preview(EAST, id, &BTreeMap::new(), recipes)
            .map_or_else(|e| e.to_string(), |_| String::new())
    };
    let ready = |mut w: World<'static>| {
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        let mut w = armed(w);
        w.enable_settlement(Calendar::default()).unwrap();
        w
    };
    assert!(catalog().trap("tr_rollmat").unwrap().benign);
    for id in ["tr_rollmat", "tr_landmine_buried"] {
        let mut w = ready(level("t_floor", id));
        assert_eq!(asked(&w, "constr_firering"), trap, "{id}, rules off");
        w.enable_traps(0).unwrap();
        assert_eq!(asked(&w, "constr_firering"), trap, "{id}");
        let key = index(&w.map, EAST);
        w.trap_area_mut().remove(key);
        // The floor can burn: the next condition of the fire ring.
        assert_eq!(asked(&w, "constr_firering"), "flammable construction site");
    }
    // A fence post does not ask for an empty tile.
    let plain = catalog().construction("constr_fence_post").unwrap();
    assert!(!plain.check_empty);
    let w = ready(level("t_floor", "tr_rollmat"));
    assert_ne!(asked(&w, "constr_fence_post"), trap);
}

/// Checks: `search_traps()` records every trap spotted during one scan in
/// `spotted_traps()` while keeping `trap_event()` as the final event.
/// Why: #388 overwrote `state.last` so simultaneous discoveries lost all but
/// the last warning from the message log. How: place `tr_landmine_buried` and
/// `tr_tripwire` adjacent to a high-perception survivor and call `search_traps`.
#[test]
fn search_traps_keeps_all_simultaneously_spotted_traps() {
    let data = catalog();
    let floor = Cell {
        terrain: data.terrain("t_pavement").unwrap(),
        furniture: None,
    };
    let mut map = Map::from_cells(data, 7, 3, vec![floor; 21]);
    map.initial_traps.push(TrapPlacement {
        position: Point { x: 2, y: 0 },
        id: "tr_landmine_buried",
    });
    map.initial_traps.push(TrapPlacement {
        position: Point { x: 2, y: 2 },
        id: "tr_tripwire",
    });
    let mut w = World::new(map, START).unwrap();
    w.set_survivor(Survivor::new(catalog())).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
    let mut profile = crate::character::CharacterProfile::valley(w.survivor.unwrap(), 0);
    profile.stats.perception = 20;
    w.enable_training(&profile).unwrap();
    w.prepare_traps(42).unwrap();
    let pass = w.sight_pass();
    assert!(w.can_see_with(&pass, Point { x: 2, y: 0 }));
    assert!(w.can_see_with(&pass, Point { x: 2, y: 2 }));
    w.search_traps();
    let spotted: Vec<&str> = w.spotted_traps().iter().map(|e| e.id.as_str()).collect();
    assert_eq!(spotted.len(), 2, "{spotted:?}");
    assert!(spotted.contains(&"tr_landmine_buried"), "{spotted:?}");
    assert!(spotted.contains(&"tr_tripwire"), "{spotted:?}");
    assert_eq!(
        w.trap_event().map(|e| e.id.as_str()),
        spotted.last().copied()
    );
    // A subsequent scan with no new traps clears the previous scan's list,
    // as does `clear_action_feedback()` before any non-scanning action.
    let mut w2 = w.clone();
    w.search_traps();
    assert!(w.spotted_traps().is_empty());
    assert_eq!(w2.spotted_traps().len(), 2);
    w2.clear_action_feedback();
    assert!(w2.spotted_traps().is_empty());
}
