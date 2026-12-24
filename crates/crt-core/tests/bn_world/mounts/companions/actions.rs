//! Companion actions run in imported worlds with the same clock, rules
//! and movement commands used by a real session.
use super::*;
use crt_core::{
    CellRecharge, CombatCondition, Direction::North, FieldKind, MilkUse, Point, SpecialAttack,
};
use std::collections::HashSet;

fn current(s: &BnSave) -> World<'static> {
    let mut w = game(s);
    w.enable_native_companion_actions().unwrap();
    w
}

fn restore(s: &BnSave, w: &World) -> World<'static> {
    resume_from(current(s), w)
}

fn dairy(charges: u16, tether: bool) -> Value {
    let mut raw = pen("mon_sheep", json!([]));
    let m = &mut raw["active_monsters"][0];
    m["ammo"] = json!({"milk_raw":charges});
    if tether {
        m["effects"]["tied"] = effect("tied", 1);
        m["tied_item"] = json!({"typeid":"rope_6"});
    }
    raw
}

/// Finish a native one-serving job without creating a temporary bottle.
/// Drinking and eating a real fresh portion must affect needs identically.
#[test]
fn fresh_milk_drinks_one_serving_and_only_releases_a_work_tie() {
    // MANDIBLES halves the time of the drink, as for a bottle.
    for (tether, mouth) in [(false, false), (true, false), (false, true)] {
        let mut raw = dairy(1, tether);
        if mouth {
            raw["player"]["mutations"] = json!({"MANDIBLES":{}});
        }
        raw["active_monsters"][0]["effects"]["tied"] = effect("tied", 1);
        raw["player"]["activity"] = json!({"type":"ACT_MILK","moves_left":0,"moves_total":0,
            "coords":[[-6,-7,0]],"targets":[],"str_values":if tether {json!([])} else {json!(["temp_tie"])}});
        let s = native(raw).unwrap();
        let mut w = restore(&s, &current(&s));
        assert!(w.livestock(East).unwrap().can_drink);
        let before = state(&w);
        let mut other = w.clone();
        other.cancel_animal_work().unwrap();
        let at = other.player().neighbor(South).unwrap();
        let id = other.place_single_by_id(at, "milk_raw").unwrap();
        let milk = other.instance(id).unwrap().kind;
        assert_eq!(
            other.apply(Action::ConsumeAnyway(id)),
            Outcome::Consumed(milk)
        );
        let report = w.finish_milking(MilkUse::Drink).unwrap();
        assert_eq!(report.produced, 1);
        assert_eq!(report.elapsed_moves, other.elapsed_moves());
        assert_eq!(w.has_mutation("MANDIBLES"), mouth);
        assert_eq!(state(&w)["needs"], state(&other)["needs"]);
        assert_eq!(
            state(&w)["inventory"]["last_id"],
            before["inventory"]["last_id"]
        );
        let mut w = restore(&s, &w);
        assert_eq!(tied(&w), tether);
        assert_eq!(w.livestock(East).unwrap().charges, 0);
        assert!(w.finish_milking(MilkUse::Drink).is_err());
        assert!(ids(&w, "milk_raw").is_empty());
    }
}

/// Invalid destinations are free, even after saving with a completed
/// ACT_MILK. Cancellation returns all milk and retains a real rope.
#[test]
fn unassigned_milk_rejects_bad_amounts_and_distant_pours_atomically() {
    for tether in [false, true] {
        let s = native(dairy(5, tether)).unwrap();
        let mut w = current(&s);
        w.start_animal_work(East, AnimalProduct::Milk, None)
            .unwrap();
        let result = w.continue_animal_work(u32::MAX).unwrap();
        assert!(!result.finished && !result.interrupted && tied(&w));
        let mut w = restore(&s, &w);
        let here = w.player();
        let far = here.neighbor(South).unwrap().neighbor(South).unwrap();
        let before = state(&w);
        for (at, charges) in [(here, 0), (here, 6), (far, 1)] {
            assert!(w.finish_milking(MilkUse::Ground { at, charges }).is_err());
            assert_eq!(state(&w), before);
        }
        w.cancel_animal_work().unwrap();
        let w = restore(&s, &w);
        assert_eq!(tied(&w), tether);
        assert_eq!(w.livestock(East).unwrap().charges, 5);
        assert!(ids(&w, "milk_raw").is_empty());
    }
}

/// Check the spill depth and remaining yield after a partial pour and
/// after emptying the animal at the player's feet. Neither creates loot.
#[test]
fn pouring_milk_charges_one_transfer_and_never_creates_a_container() {
    let s = native(dairy(5, false)).unwrap();
    for (at_feet, charges) in [(false, 2), (true, 5)] {
        let mut w = current(&s);
        w.start_animal_work(East, AnimalProduct::Milk, None)
            .unwrap();
        let progress = w.continue_animal_work(3).unwrap();
        assert_eq!(progress.elapsed_moves, 300);
        let mut w = restore(&s, &w);
        let at = if at_feet {
            w.player()
        } else {
            w.player().neighbor(North).unwrap()
        };
        let mut copy = w.clone();
        let mut no_transfer = w.clone();
        no_transfer.continue_animal_work(u32::MAX).unwrap();
        let cost = no_transfer.elapsed_cost(100);
        let dest = MilkUse::Ground { at, charges };
        let report = w.finish_milking(dest).unwrap();
        assert!(report.finished && !report.interrupted);
        assert_eq!((report.produced, report.milk_use), (charges, Some(dest)));
        assert_eq!(
            w.elapsed_moves(),
            no_transfer.elapsed_moves() + u64::from(cost)
        );
        assert_eq!(report, copy.finish_milking(dest).unwrap());
        assert_eq!(state(&copy), state(&w));
        let w = restore(&s, &w);
        assert!(!tied(&w));
        assert_eq!(w.livestock(East).unwrap().charges, 5 - charges);
        assert!(ids(&w, "bottle_plastic").is_empty());
        assert!(ids(&w, "milk_raw").is_empty());
        assert_eq!(w.field_at(at, FieldKind::Milk), if at_feet { 2 } else { 1 });
        assert_eq!(
            w.field_at(w.player(), FieldKind::Milk),
            if at_feet { 2 } else { 0 }
        );
    }
}

/// A real basin retains all five portions after saving. An ordinary
/// floor uses the inherited spill_field and cannot be picked up for drinking.
#[test]
fn a_bathtub_holds_loose_milk_instead_of_a_spill_field() {
    let files = Files::new();
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",144]],"furniture":[[4,5,"f_bathtub"]]}]));
    files.write("test.sav", dairy(5, false));
    let s = files.load().unwrap();
    let mut w = current(&s);
    let at = w.player().neighbor(West).unwrap();
    w.start_animal_work(East, AnimalProduct::Milk, None)
        .unwrap();
    w.finish_milking(MilkUse::Ground { at, charges: 5 })
        .unwrap();
    let w = restore(&s, &w);
    assert_eq!(w.field_at(at, FieldKind::Milk), 0);
    assert!(ids(&w, "bottle_plastic").is_empty());
    let portions = ids(&w, "milk_raw")
        .iter()
        .map(|&id| {
            assert_eq!(w.instance(id).unwrap().position, Some(at));
            assert!(w.contents(id).is_none());
            assert!(w.food(id).unwrap().age_seconds <= 2);
            w.pack_charges(id).unwrap()
        })
        .sum::<u16>();
    assert_eq!(portions, 5);
}

/// BN keeps loose milk in a bathtub. Import it loose with its saved rot
/// and check a reload. Milk on the floor beside it, and the same tub in a
/// save from before v0.199.0, still use the default jug as before.
#[test]
fn imported_bathtub_milk_stays_loose_only_in_the_new_revision() {
    let files = Files::new();
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    let milk = |n: u16| json!([{"typeid":"milk_raw","charges":n,"rot":600,"active":true}]);
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",144]],"furniture":[[4,5,"f_bathtub"]],
        "items":[4,5,milk(5),5,6,milk(2)]}]));
    files.write("test.sav", dairy(0, false));
    let s = files.load().unwrap();
    let jugs = |w: &World| {
        ids(w, "jug_plastic")
            .into_iter()
            .map(|id| {
                let stack = w.contents(id).unwrap();
                assert_eq!(w.item_id(stack.kind), "milk_raw");
                (w.instance(id).unwrap().position.unwrap(), stack.charges)
            })
            .collect::<Vec<_>>()
    };
    let w = current(&s);
    let (basin, floor) = (
        w.player().neighbor(West).unwrap(),
        w.player().neighbor(South).unwrap(),
    );
    let w = restore(&s, &w);
    let loose = ids(&w, "milk_raw")
        .into_iter()
        .filter(|&id| w.instance(id).unwrap().position == Some(basin))
        .map(|id| {
            assert!(w.contents(id).is_none());
            assert_eq!(w.food(id).unwrap().age_seconds, 600);
            w.pack_charges(id).unwrap()
        })
        .sum::<u16>();
    assert_eq!(loose, 5);
    assert_eq!(jugs(&w), [(floor, 2)]);
    let mut old = serde_json::to_value(&s).unwrap();
    rewind(&mut old, "0.198.0");
    let old: BnSave = serde_json::from_value(old).unwrap();
    let mut legacy = jugs(&game(&old));
    legacy.sort_unstable_by_key(|(p, _)| (p.x, p.y));
    assert_eq!(legacy, [(basin, 5), (floor, 2)]);
}

/// Every `LIQUIDCONT` square is a basin, not only a tub. Toilet water and
/// a large gas pump reserve must import loose without failing the world.
#[test]
fn toilet_water_and_pump_fuel_import_loose() {
    let files = Files::new();
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",77],"t_gas_pump",["t_floor",66]],
        "furniture":[[4,5,"f_toilet"]],
        "items":[4,5,[{"typeid":"water","charges":24}],
            5,6,[{"typeid":"gasoline","charges":30000}]]}]));
    files.write("test.sav", dairy(0, false));
    let s = files.load().unwrap();
    let w = restore(&s, &current(&s));
    let loose = |id: &str, at| {
        ids(&w, id)
            .into_iter()
            .filter(|&i| w.instance(i).unwrap().position == Some(at))
            .map(|i| {
                assert!(w.contents(i).is_none());
                u32::from(w.pack_charges(i).unwrap())
            })
            .sum::<u32>()
    };
    assert_eq!(loose("water", w.player().neighbor(West).unwrap()), 24);
    assert_eq!(
        loose("gasoline", w.player().neighbor(South).unwrap()),
        30000
    );
}

/// A tub can also hold a liquid that BN tagged for a mission. Only plain
/// charges stay loose, so the tagged milk must still import in its default
/// jug instead of failing the whole world.
#[test]
fn tagged_bathtub_milk_keeps_the_default_vessel() {
    let files = Files::new();
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",144]],"furniture":[[4,5,"f_bathtub"]],
        "items":[4,5,[{"typeid":"milk_raw","charges":3,"mission_id":7}]]}]));
    files.write("test.sav", dairy(0, false));
    let s = files.load().unwrap();
    let w = current(&s);
    let basin = w.player().neighbor(West).unwrap();
    let jugs = ids(&w, "jug_plastic");
    assert_eq!(jugs.len(), 1);
    assert_eq!(w.instance(jugs[0]).unwrap().position, Some(basin));
    assert_eq!(w.contents(jugs[0]).unwrap().charges, 3);
    assert!(ids(&w, "milk_raw")
        .into_iter()
        .all(|id| w.instance(id).unwrap().position.is_none()));
}

/// Four separate quarter-litre pours deepen one existing patch before
/// reaching a new square. A full cow yield spreads ten litres over four.
#[test]
fn milk_spills_deepen_and_expand_only_over_open_ground() {
    let s = native(dairy(5, false)).unwrap();
    let mut w = current(&s);
    let at = w.player();
    for n in 1..=4 {
        w.start_animal_work(East, AnimalProduct::Milk, None)
            .unwrap();
        w.finish_milking(MilkUse::Ground { at, charges: 1 })
            .unwrap();
        w = restore(&s, &w);
        assert_eq!(w.field_at(at, FieldKind::Milk), n.min(3));
        let around: u8 = crt_core::Direction::ALL
            .into_iter()
            .map(|dir| w.field_at(at.neighbor(dir).unwrap(), FieldKind::Milk))
            .sum();
        assert_eq!(around, u8::from(n == 4));
    }
    let mut raw = pen("mon_cow", json!([]));
    raw["active_monsters"][0]["ammo"] = json!({"milk_raw":40});
    let s = native(raw).unwrap();
    let mut w = current(&s);
    let at = w.player();
    w.start_animal_work(East, AnimalProduct::Milk, None)
        .unwrap();
    w.finish_milking(MilkUse::Ground { at, charges: 40 })
        .unwrap();
    let w = restore(&s, &w);
    let mut depths = std::iter::once(at)
        .chain(
            crt_core::Direction::ALL
                .into_iter()
                .map(|dir| at.neighbor(dir).unwrap()),
        )
        .map(|p| w.field_at(p, FieldKind::Milk))
        .filter(|n| *n > 0)
        .collect::<Vec<_>>();
    depths.sort_unstable();
    assert_eq!(depths, [1, 3, 3, 3]);
    assert_eq!(w.field_at(at, FieldKind::Milk), 3);
    assert!(ids(&w, "milk_raw").is_empty());
}

/// A powered cell must keep its own position in the global twelve-minute
/// schedule across detach, reattach and a save one move before a boundary.
#[test]
fn charge_ticks_follow_the_physical_cell_and_stop_at_capacity() {
    let mut raw = pen(
        "mon_mech_lifter",
        json!([
            {"typeid":CELL,"charges":99501,"item_vars":{"relic_was_in_inventory":"1"}}
        ]),
    );
    raw["turn"] = json!(43919);
    let s = native(raw).unwrap();
    let mut w = current(&s);
    let id = ids(&w, CELL)[0];
    let change = MechAction::Insert(id);
    w.change_mech_battery(East, change).unwrap();
    w.advance_time(99).unwrap();
    let mut w = restore(&s, &w);
    assert_eq!(
        w.next_mech_charge(id),
        Some(CellRecharge {
            in_moves: 1,
            gain: 200
        })
    );
    w.change_mech_battery(East, MechAction::Remove).unwrap();
    w.advance_time(1).unwrap();
    assert_eq!(w.battery(id).unwrap().charges, 99701);
    assert_eq!(w.next_mech_charge(id).unwrap().in_moves, 72000);
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    w.change_mech_battery(East, change).unwrap();
    let mut w = restore(&s, &w);
    let tick = w.next_mech_charge(id).unwrap();
    w.advance_time(tick.in_moves as u32).unwrap();
    assert_eq!(
        w.mech_status(&w.monsters()[0]).unwrap().charges,
        Some(99901)
    );
    assert_eq!(w.next_mech_charge(id).unwrap().gain, 99);
    w.advance_time(144000).unwrap();
    let w = restore(&s, &w);
    assert_eq!(
        w.mech_status(&w.monsters()[0]).unwrap().charges,
        Some(100000)
    );
    assert_eq!(w.next_mech_charge(id), None);
    assert_eq!(
        state(&w)["inventory"]["cargo"][0]["object"]["relic_turn"],
        45360
    );
}

/// An empty mech regains mobility on the first due tick. The native
/// last-process variable may cover several missed intervals, never a future one.
#[test]
fn mounted_empty_cell_catches_up_once_and_rejects_forged_clocks() {
    let mut raw = frame("mon_mech_lifter", 0);
    raw["turn"] = json!(43919);
    raw["active_monsters"][0]["battery_item"]["item_vars"] = json!({"last_relic_process":"41760"});
    let s = native(raw.clone()).unwrap();
    let mut w = current(&s);
    assert_eq!(w.apply(Action::Step(East)), Outcome::Blocked);
    w.advance_time(100).unwrap();
    assert_eq!(w.mech_charge(), Some(600));
    let mut w = restore(&s, &w);
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    assert_eq!(w.mech_charge(), Some(598));
    let before = state(&w);
    let mut bad = before.clone();
    bad["inventory"]["cargo"][0]["object"]["relic_turn"] = json!(999999);
    let snap = serde_json::from_value(bad).unwrap();
    assert!(current(&s)
        .restore_snapshot(&snap, |_| unreachable!())
        .is_err());
    raw["active_monsters"][0]["battery_item"]["item_vars"]["last_relic_process"] = json!("43920");
    assert!(native(raw).is_err());
}

/// Carried, untouched floor and installed packs have different first
/// ticks. Long waits and separate steps must agree on each physical level.
#[test]
fn carried_and_never_held_cells_have_distinct_first_ticks() {
    let files = Files::new();
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    let mut raw = frame("mon_mech_lifter", 100);
    raw["turn"] = json!(43919);
    raw["player"]["worn"] = json!([{"typeid":"backpack"}]);
    raw["player"]["inv"] = json!([{"typeid":CELL,"charges":3}]);
    files.map(
        &json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]],
        "items":[4,5,[{"typeid":CELL,"charges":7}]]}]),
    );
    files.write("test.sav", raw);
    let s = files.load().unwrap();
    let mut w = current(&s);
    let mut copy = current(&s);
    w.advance_time(72100).unwrap();
    copy.advance_time(100).unwrap();
    let mut copy = restore(&s, &copy);
    copy.advance_time(72000).unwrap();
    for world in [&w, &copy] {
        assert_eq!(world.mech_charge(), Some(12500));
        assert_eq!(ids(world, CELL).len(), 2);
        for id in ids(world, CELL) {
            let loose = world.instance(id).unwrap().position.is_some();
            assert_eq!(
                world.battery(id).unwrap().charges,
                if loose { 12407 } else { 403 }
            );
        }
        restore(&s, world);
    }
}

/// The same spawn slot is legal on both floors. While upstairs, an
/// installed cell and a loose one downstairs must each see exactly one tick.
#[test]
fn parked_ground_and_installed_packs_recharge_before_travel() {
    use crt_core::overmap::Vertical::Down;
    let files = stairs::column("mon_mech_lifter", "t_stairs_down", "t_stairs_up");
    let mut raw = frame("mon_mech_lifter", 1234);
    raw["turn"] = json!(43919);
    raw["active_monsters"][0]["battery_item"]["item_vars"] = json!({"last_relic_process":"43200"});
    raw["active_monsters"].as_array_mut().unwrap().push(json!({
        "typeid":"mon_mech_lifter","friendly":-1,"pos_abs":[-5,-7,-1],"hp":70,
        "battery_item":{"typeid":CELL,"charges":12345,"item_vars":{"last_relic_process":43200}},
        "effects":{"pet":effect("pet",1)}
    }));
    let lower = json!([{"coordinates":[-1,-1,-1],"version":30,
        "terrain":[["t_floor",66],"t_stairs_up",["t_floor",77]],
        "items":[5,6,[{"typeid":CELL,"charges":99701,"item_vars":{"relic_was_in_inventory":"true"}}]]}]);
    let path = files.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    fs::write(path, lower.to_string()).unwrap();
    files.write("test.sav", raw);
    let s = files.load().unwrap();
    let mut w = current(&s);
    w.advance_time(100).unwrap();
    assert_eq!(w.mech_charge(), Some(1434));
    let mut w = restore(&s, &w);
    w.travel_native(Down).unwrap();
    let w = restore(&s, &w);
    assert_eq!(w.mech_charge(), Some(1431));
    let other = w.monsters().iter().find(|m| m.hp == 70).unwrap();
    assert_eq!(w.mech_status(other).unwrap().charges, Some(12545));
    let loose = ids(&w, CELL);
    assert_eq!(loose.len(), 1);
    assert_eq!(w.battery(loose[0]).unwrap().charges, 99901);
}

/// One outdoor submap with a configurable obstacle two squares east.
/// No map files survive the import.
fn arena(raw: Value, obstacle: &str) -> BnSave {
    arena_at(raw, obstacle, 0)
}

/// The same with the obstacle some squares farther east.
fn arena_at(raw: Value, obstacle: &str, farther: usize) -> BnSave {
    let files = Files::new();
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_grass",67+farther],obstacle,["t_grass",76-farther]]}]));
    files.write("test.sav", raw);
    files.load().unwrap()
}

fn outside(s: &BnSave) -> World<'static> {
    let mut w = current(s);
    w.enable_senses(s.calendar()).unwrap();
    w.enable_settlement(s.calendar()).unwrap();
    w
}

fn hulk(x: i8, y: i8, hp: u16) -> Value {
    json!({"typeid":"mon_zombie_hulk","hp":hp,"pos_abs":[x,y,0],"speed":1,"moves":0})
}

fn throw_target(
    direction: crt_core::Direction,
    obstacle: &str,
    other: Option<Value>,
) -> (BnSave, World<'static>) {
    let mut raw = frame("mon_mech_lifter", 90001);
    let actors = raw["active_monsters"].as_array_mut().unwrap();
    // Put the second creature first so its death shifts the flung one's index.
    actors.extend(other);
    actors.push(hulk(-6, if direction == East { -7 } else { -6 }, 480));
    let s = arena(raw, obstacle);
    let base = outside(&s);
    for seed in 0..64 {
        let mut w = base.clone();
        w.seed_combat(seed);
        let mut replay = w.clone();
        let result = w.apply(Action::Step(direction));
        let Some(hit) = w.combat_report().and_then(|r| r.attacks.first()) else {
            continue;
        };
        if hit.trajectory.is_none() {
            continue;
        }
        assert_eq!(result, Outcome::Hit);
        assert_eq!(hit.attacker, Combatant::Monster("mon_mech_lifter".into()));
        assert_eq!(hit.defender, Combatant::Monster("mon_zombie_hulk".into()));
        assert_eq!(w.mech_charge(), Some(89996));
        assert_eq!(replay.apply(Action::Step(direction)), result);
        assert_eq!(state(&w), state(&replay));
        return (s, w);
    }
    panic!("expected a successful hydraulic attack");
}

/// Compare a bulkhead and a breakable window with a diagonal fling.
/// The imported submap ends before the edge of the surrounding rock.
#[test]
fn hydraulic_landings_respect_walls_breakage_and_diagonal_edges() {
    use crt_core::Direction::SouthEast;
    for (dir, wall) in [
        (SouthEast, "t_grass"),
        (East, "t_wall_bulkhead"),
        (East, "t_wall_glass"),
    ] {
        let (s, w) = throw_target(dir, wall, None);
        let w = resume_from(outside(&s), &w);
        let report = &w.combat_report().unwrap().attacks[0];
        let path = report.trajectory.as_ref().unwrap();
        let origin = w.player().neighbor(dir).unwrap();
        let next = origin.neighbor(dir).unwrap();
        assert_eq!((path.origin, path.aim), (origin, None));
        assert_eq!(path.path.first(), Some(&next));
        let target = w
            .monsters()
            .iter()
            .find(|m| m.kind.id() == "mon_zombie_hulk")
            .unwrap();
        assert_eq!(target.position, path.landing);
        let loss = report.damage.iter().map(|d| d.dealt).sum::<u16>();
        assert!(loss > 0);
        assert_eq!(480 - target.hp, loss);
        if wall == "t_wall_bulkhead" {
            assert_eq!(path.path, [next]);
            assert_eq!(path.landing, origin);
            assert!(w.map().standing_cost(next).is_none());
        } else {
            // The player starts at (5, 5) in the 12×12 saved submap.
            let edge = Point {
                x: w.player().x + 6,
                y: w.player().y + if dir == SouthEast { 6 } else { 0 },
            };
            assert_eq!(path.landing, edge);
            let rock = edge.neighbor(dir).unwrap();
            assert_eq!(path.path.last(), Some(&rock));
            assert!(w.map().standing_cost(rock).is_none());
            assert!(w.map().standing_cost(next).is_some());
            if wall == "t_wall_glass" {
                assert!(report.damage.len() >= 2);
            }
        }
    }
}

/// Both bodies receive the same collision impulse. If the blocker dies
/// the heavier target keeps moving and the pilot gets just the one kill.
#[test]
fn hydraulic_creature_collisions_stop_or_continue_after_a_kill() {
    for hp in [1, 480] {
        let (s, w) = throw_target(East, "t_grass", Some(hulk(-5, -7, hp)));
        let w = resume_from(outside(&s), &w);
        let attacks = &w.combat_report().unwrap().attacks;
        assert_eq!(attacks.len(), 2);
        let path = attacks[0].trajectory.as_ref().unwrap();
        let contact = path.origin.neighbor(East).unwrap();
        assert_eq!(path.path[0], contact);
        let first = attacks[0].damage[0];
        let second = attacks[1].damage[0];
        assert_eq!((first.raw, first.blocked), (second.raw, second.blocked));
        assert_eq!(second.dealt, first.dealt.min(hp));
        assert_eq!(w.kills(), u32::from(hp == 1));
        if hp == 1 {
            assert!(path.landing.x > contact.x);
            assert_eq!(w.monsters().len(), 2);
        } else {
            assert_eq!(path.landing, path.origin);
            assert_eq!(w.monsters().len(), 3);
            assert_eq!(w.monsters()[1].hp, hp - second.dealt);
        }
        let thrown = w.monsters().last().unwrap();
        assert_eq!(thrown.position, path.landing);
        assert_eq!(thrown.hp, 480 - first.dealt);
    }
}

/// Throw a hulk into a boomer on its last hit point with zombies around it.
/// The start time decides who staggers. Return every world in which the
/// boomer died, after a check that it loads again.
fn throws_into_a_boomer(obstacle: &str, hp: u16) -> Vec<World<'static>> {
    let mut raw = frame("mon_mech_lifter", 90001);
    let actors = raw["active_monsters"].as_array_mut().unwrap();
    let slow = |kind: &str, [x, y]: [i8; 2], hp: u16| json!({"typeid":kind,"hp":hp,"pos_abs":[x,y,0],"speed":1,"moves":0});
    actors.push(slow("mon_boomer", [-5, -7], 1));
    for at in [[-5, -8], [-4, -8], [-5, -6], [-4, -6]] {
        actors.push(slow("mon_zombie", at, 80));
    }
    actors.push(hulk(-6, -7, hp));
    let s = arena_at(raw, obstacle, 1);
    let mut start = outside(&s);
    start.enable_wave(crt_core::Wave::CURRENT).unwrap();
    start.enable_death_effects().unwrap();
    (0..160)
        .filter_map(|wait| {
            let mut w = start.clone();
            w.advance_time(wait).unwrap();
            w.seed_combat(u64::from(wait));
            w.apply(Action::Step(East));
            let attacks = &w.combat_report().filter(|_| w.kills() > 0)?.attacks;
            // A weak hulk can die of the blow without a flight.
            let collision = attacks.get(1)?;
            assert_eq!(collision.defender, Combatant::Monster("mon_boomer".into()));
            let squares: HashSet<_> = w.monsters().iter().map(|m| m.position).collect();
            assert_eq!(
                squares.len(),
                w.monsters().len(),
                "{obstacle} after {wait} moves"
            );
            resume_from(start.clone(), &w);
            Some(w)
        })
        .collect()
}

/// In some deaths of the boomer a zombie staggers onto its square before the
/// hulk gets there. The hulk then hits the zombie instead of sharing its
/// square, in front of a bulkhead as well as on open ground.
#[test]
fn a_flung_creature_never_lands_on_a_neighbor_of_the_burst() {
    for obstacle in ["t_wall_bulkhead", "t_grass"] {
        let hits_a_zombie = |w: &World<'static>| {
            let attacks = &w.combat_report().unwrap().attacks;
            attacks
                .get(2)
                .is_some_and(|a| a.defender == Combatant::Monster("mon_zombie".into()))
        };
        let throws = throws_into_a_boomer(obstacle, 480);
        assert!(throws.iter().any(hits_a_zombie), "{obstacle}");
        assert!(throws.iter().any(|w| !hits_a_zombie(w)), "{obstacle}");
    }
}

/// The burst reaches the thrown creature too, but cannot push it off its
/// line. One that the collision kills falls in front of the boomer in every
/// throw, and a save refuses a report that leads anywhere else.
#[test]
fn a_burst_never_staggers_a_creature_in_its_flight() {
    let throws = throws_into_a_boomer("t_grass", 1);
    assert!(throws.len() > 20, "{}", throws.len());
    for w in throws {
        let path = w.combat_report().unwrap().attacks[0].trajectory.as_ref();
        let path = path.unwrap();
        assert_eq!(path.landing, path.origin);
    }
}

/// A frontier tile with a storey above it. The mech stands upstairs beside
/// the stairs, and `below` and `above` are the terrain of both floors.
fn storeys(below: Value, above: Value, others: Vec<Value>) -> World<'static> {
    let files = Files::new();
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],"terrain":below}]));
    let folder = files.0.join("maps/-1.-1.1");
    fs::create_dir_all(&folder).unwrap();
    let above = json!([{"version":30,"coordinates":[-1,-1,1],"terrain":above}]);
    fs::write(folder.join("-1.-1.1.map"), above.to_string()).unwrap();
    let mut raw = frame("mon_mech_lifter", 90001);
    raw["player"]["abs_pos"] = json!([-7, -7, 1]);
    raw["player"]["str_max"] = json!(20);
    raw["active_monsters"][0]["pos_abs"] = json!([-7, -7, 1]);
    raw["active_monsters"]
        .as_array_mut()
        .unwrap()
        .extend(others);
    files.write("test.sav", raw);
    let s = files.load().unwrap();
    let w = fear::game_with(&s, |w| {
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w.enable_senses(s.calendar()).unwrap();
        w.enable_settlement(s.calendar()).unwrap();
    });
    let mut w = with_companions(combat::complete(w));
    w.enable_native_companion_actions().unwrap();
    w
}

/// Throw a hulk into a wall that carries a zombie on the storey above. The
/// zombie falls onto the square of the broken wall while the hulk is still in
/// front of it, so the hulk has to hit the zombie and cannot share its
/// square, with a bulkhead behind the wall that stops the flight.
#[test]
fn a_flung_creature_hits_whoever_falls_in_its_way() {
    let zombie = json!({"typeid":"mon_zombie","hp":80,"pos_abs":[-5,-7,1],"speed":1,"moves":0});
    let fresh = storeys(
        json!([
            ["t_grass", 65],
            "t_stairs_up",
            "t_grass",
            "t_wall",
            "t_wall_bulkhead",
            ["t_grass", 75]
        ]),
        json!([
            ["t_flat_roof", 53],
            ["t_wall", 4],
            ["t_flat_roof", 8],
            "t_stairs_down",
            "t_wall",
            "t_flat_roof",
            "t_wall",
            ["t_flat_roof", 9],
            ["t_wall", 4],
            ["t_flat_roof", 62]
        ]),
        vec![hulk(-6, -7, 480), zombie],
    );
    let mut start = fresh.clone();
    start
        .travel_native(crt_core::overmap::Vertical::Down)
        .unwrap();
    let wall = Point {
        x: start.player().x + 2,
        y: start.player().y,
    };
    let mut struck = 0;
    for seed in 0..200 {
        let mut w = start.clone();
        w.seed_combat(seed);
        w.apply(Action::Step(East));
        if w.map().at(wall).unwrap().terrain.id == "t_wall" {
            continue;
        }
        let squares: HashSet<_> = w.monsters().iter().map(|m| m.position).collect();
        assert_eq!(squares.len(), w.monsters().len(), "{seed}");
        let attacks = &w.combat_report().unwrap().attacks;
        let zombie = Combatant::Monster("mon_zombie".into());
        if attacks.iter().any(|a| a.defender == zombie) {
            struck += 1;
            resume_from(fresh.clone(), &w);
        }
    }
    assert!(struck > 0);
}

/// The same with a body in an imported house. Kill a zombie upstairs, break
/// the window frame under it and wait until it rises on the ground floor.
#[test]
fn a_body_falls_through_an_imported_floor() {
    use crt_core::overmap::Vertical::Down;
    let zombie = json!({"typeid":"mon_zombie","hp":1,"pos_abs":[-6,-7,1],"speed":1,"moves":0});
    let fresh = storeys(
        json!([
            ["t_grass", 65],
            "t_stairs_up",
            "t_window_empty",
            ["t_grass", 77]
        ]),
        json!([["t_flat_roof", 65], "t_stairs_down", ["t_flat_roof", 78]]),
        vec![zombie],
    );
    let at = fresh.player().neighbor(East).unwrap();
    let mut w = (0..200)
        .find_map(|seed| {
            let mut w = fresh.clone();
            w.seed_combat(seed);
            w.apply(Action::Step(East));
            let body = w
                .corpses()
                .any(|c| c.position == at && c.revive_at.is_some());
            body.then_some(w)
        })
        .expect("a body upstairs");
    w.travel_native(Down).unwrap();
    for _ in 0..50 {
        if w.map().at(at).unwrap().terrain.id != "t_window_empty" {
            break;
        }
        w.bash_at(at).unwrap();
    }
    assert_eq!(w.corpses().next().unwrap().position, at);
    let mut w = resume_from(fresh.clone(), &w);
    for _ in 0..420 {
        if w.corpses().next().is_none() {
            break;
        }
        w.advance_time(6000).unwrap();
    }
    assert_eq!(w.corpses().count(), 0);
    let risen = w.monsters().iter().find(|m| m.kind.id() == "mon_zombie");
    assert!(w.map().standing_cost(risen.unwrap().position).is_some());
    resume_from(fresh, &w);
}

fn shooter(kind: &str, mount: &str, aggro: bool, blocker: Option<Value>) -> Value {
    let mut raw = hostile(mount, true, aggro);
    let rows = raw["active_monsters"].as_array_mut().unwrap();
    let mut actor = rows.pop().unwrap();
    let (id, moves, hp) = match kind {
        "mon_biollante" => ("SPIT_SAP", 149, 120),
        "mon_boomer" => ("BOOMER", 249, 40),
        "mon_slug_giant" => ("ACID", 299, 110),
        _ => unreachable!(),
    };
    actor["typeid"] = json!(kind);
    actor["hp"] = json!(hp);
    actor["pos_abs"] = json!([-4, -7, 0]);
    actor["moves"] = json!(moves);
    actor["special_attacks"] = json!({(id):{"cooldown":0,"enabled":true}});
    rows.extend(blocker);
    rows.push(actor);
    raw
}

/// A rooted spitter can shoot despite having no walking action. A lethal
/// interception removes an earlier slot without hurting the intended target.
#[test]
fn sap_interception_keeps_the_shooters_cooldown_and_never_credits_the_rider() {
    let raw = shooter("mon_biollante", "mon_horse", false, Some(hulk(-5, -7, 1)));
    let s = arena(raw, "t_grass");
    let base = outside(&s);
    let mut intercepted = false;
    let mut through = false;
    for seed in 0..64 {
        let mut w = base.clone();
        w.seed_combat(seed);
        w.advance_time(50).unwrap();
        assert_eq!(w.last_special_attack(), Some(SpecialAttack::SpitSap));
        let hit = &w.combat_report().unwrap().attacks[0];
        let path = hit.trajectory.as_ref().unwrap();
        assert_eq!(path.aim, Some(w.player()));
        assert_eq!(hit.aimed_mount.as_deref(), Some("mon_horse"));
        let actor = w.monsters().last().unwrap();
        assert_eq!(actor.position, path.origin);
        assert_eq!(actor.special_ready_at(SpecialAttack::SpitSap), Some(450));
        if hit.defender == Combatant::Monster("mon_zombie_hulk".into()) && w.monsters().len() == 2 {
            assert_eq!(hit.result, HitResult::Hit);
            assert_eq!(path.path, [path.origin.neighbor(West).unwrap()]);
            assert_eq!(path.landing, path.path[0]);
            assert_eq!(w.kills(), 0);
            assert_eq!((w.ridden_animal().unwrap().hp, w.damage_taken()), (40, 0));
            intercepted = true;
            resume_from(outside(&s), &w);
        } else if hit.result == HitResult::Hit && path.landing == w.player() {
            assert_eq!(w.monsters().len(), 3);
            assert_eq!(w.monsters()[1].hp, 1);
            through = true;
        }
        if intercepted && through {
            return;
        }
    }
    panic!("missing interception or pass-through");
}

/// A resident in the way of a spit at a mount can be hit by it. The report
/// still names the mount that was aimed at, and the game opens again from it.
#[test]
fn a_resident_who_intercepts_a_shot_at_a_mount_is_saved() {
    let raw = shooter("mon_slug_giant", "mon_horse", false, None);
    let s = arena(raw, "t_grass");
    let start = || {
        let mut w = outside(&s);
        let shooter = w.monsters().last().unwrap().position;
        let between = shooter.neighbor(West).unwrap();
        w.spawn_npc("survivor_camper", between).unwrap();
        w
    };
    let base = start();
    let found = (0..96).any(|seed| {
        let mut w = base.clone();
        w.seed_combat(seed);
        w.advance_time(50).unwrap();
        let hit = &w.combat_report().unwrap().attacks[0];
        let struck = hit.defender == Combatant::Resident(1) && hit.result == HitResult::Hit;
        if struck {
            assert_eq!(hit.aimed_mount.as_deref(), Some("mon_horse"));
            assert!(hit.part.is_some());
            resume_from(start(), &w);
        }
        struck
    });
    assert!(found);
}

/// Only the actual defender gets the coating. A closed cockpit keeps
/// the pilot safe even when a normal mount would have diverted the shot.
#[test]
fn sap_affects_one_defender_and_can_expire_after_resuming() {
    for mount in ["mon_horse", "mon_mech_recon"] {
        let s = arena(shooter("mon_biollante", mount, false, None), "t_grass");
        let base = outside(&s);
        let mut seen = [false; 2];
        for seed in 0..48 {
            let mut w = base.clone();
            w.seed_combat(seed);
            w.advance_time(50).unwrap();
            let hit = &w.combat_report().unwrap().attacks[0];
            assert_eq!(hit.aimed_mount.as_deref(), Some(mount));
            let rider = hit.defender == Combatant::Player;
            assert!(!rider || mount == "mon_horse");
            if hit.result != HitResult::Hit || seen[usize::from(rider)] {
                continue;
            }
            let dealt = hit.damage[0].dealt;
            if mount == "mon_horse" && dealt == 0 {
                continue;
            }
            seen[usize::from(rider)] = true;
            let mut w = resume_from(outside(&s), &w);
            assert_eq!(w.damage_taken(), if rider { dealt } else { 0 });
            let coating = w
                .combat_conditions()
                .get(&CombatCondition::Sapped)
                .copied()
                .unwrap_or_default();
            let animal = w
                .ridden_animal()
                .unwrap()
                .sap_until()
                .saturating_sub(w.elapsed_moves());
            assert_eq!(coating + animal, u64::from(dealt) * 100);
            if rider {
                assert_eq!(animal, 0);
            } else {
                assert_eq!(coating, 0);
                if dealt > 0 {
                    assert_eq!(w.speed() + 25, base.speed());
                }
            }
            if dealt > 0 {
                w.advance_time(u32::from(dealt) * 100).unwrap();
                assert!(!w.combat_conditions().contains_key(&CombatCondition::Sapped));
                assert!(w.ridden_animal().unwrap().sap_until() <= w.elapsed_moves());
                resume_from(outside(&s), &w);
            }
            if mount == "mon_horse" && seen == [true, true] {
                break;
            }
        }
        assert_eq!(seen, [true, mount == "mon_horse"]);
    }
}

/// A wild glob can splash without ever hitting its original defender.
/// A near miss through the aimed square must not reroll as an incidental hit.
#[test]
fn acid_misses_splash_at_the_endpoint_and_direct_hits_choose_one_body() {
    let mut cases = [false; 4];
    // A horse fills its square. A smaller rider can be missed by less
    // than one square, so the same aimed tile still appears in the path.
    for aims_at_rider in [false, true] {
        let s = arena(
            shooter("mon_slug_giant", "mon_horse", aims_at_rider, None),
            "t_grass",
        );
        let base = outside(&s);
        for seed in 0..96 {
            let mut w = base.clone();
            w.seed_combat(seed);
            w.advance_time(50).unwrap();
            let report = &w.combat_report().unwrap().attacks[0];
            assert_eq!(report.source, AttackSource::Projectile);
            assert_eq!(
                report.aimed_mount.as_deref(),
                (!aims_at_rider).then_some("mon_horse")
            );
            let trail = report.trajectory.as_ref().unwrap();
            assert_eq!(trail.aim, Some(w.player()));
            assert_eq!(w.field_at(trail.landing, FieldKind::Acid), 2);
            let rider = report.defender == Combatant::Player;
            let loss = 40 - w.ridden_animal().unwrap().hp;
            let case = if report.result == HitResult::Hit {
                assert_eq!(trail.landing, w.player());
                assert_eq!(loss + w.damage_taken(), report.damage[0].dealt);
                assert_eq!(if rider { loss } else { w.damage_taken() }, 0);
                if aims_at_rider {
                    assert!(rider);
                    continue;
                }
                usize::from(rider)
            } else {
                assert_eq!(loss + w.damage_taken(), 0);
                assert!(report.damage.is_empty());
                if report.result == HitResult::Dodge {
                    continue;
                }
                assert!(report.dodge_roll >= report.attack_roll);
                if trail.path.contains(&w.player()) {
                    assert!(aims_at_rider);
                    assert_eq!(trail.landing, w.player());
                    3
                } else {
                    2
                }
            };
            if !cases[case] {
                resume_from(outside(&s), &w);
                cases[case] = true;
            }
            if cases == [true; 4] {
                return;
            }
            if !aims_at_rider && cases[..3] == [true; 3] {
                break;
            }
        }
    }
    panic!("missing acid trajectories {cases:?}");
}

/// Transparent glass stops bile, and in a game of 0.209.0 also sap. With the
/// cover rules the sap breaks through the glass, as every shot in BN does. An
/// intervening creature cannot stop a boomer spray, and a diverted mount roll
/// never fires for the spray.
#[test]
fn bile_leaves_a_line_and_glass_intercepts_visible_attacks() {
    for (kind, wall, older) in [
        ("mon_boomer", false, false),
        ("mon_boomer", true, false),
        ("mon_biollante", true, true),
        ("mon_biollante", true, false),
    ] {
        let occupant = (!wall).then(|| hulk(-5, -7, 480));
        let raw = shooter(kind, "mon_horse", false, occupant);
        let s = arena(raw, if wall { "t_wall_glass" } else { "t_grass" });
        let s = if older { crate::before_cover(&s) } else { s };
        let mut w = outside(&s);
        w.advance_time(50).unwrap();
        let w = resume_from(outside(&s), &w);
        let attack = &w.combat_report().unwrap().attacks[0];
        let path = attack.trajectory.as_ref().unwrap();
        let contact = path.origin.neighbor(West).unwrap();
        if kind == "mon_biollante" && !older {
            assert!(path.path.contains(&contact));
            assert_eq!(path.landing, w.player());
            continue;
        }
        assert_eq!(attack.defender, Combatant::Monster("mon_horse".to_owned()));
        assert_eq!(w.damage_taken(), 0);
        assert_eq!(w.ridden_animal().unwrap().hp, 40);
        if wall {
            assert_eq!(attack.result, HitResult::Miss);
            assert_eq!(path.path, [contact]);
            assert_eq!(path.landing, path.origin);
        } else {
            assert_eq!(path.path.len(), 3);
            assert_eq!(path.landing, w.player());
        }
        let intensity = if kind != "mon_boomer" {
            0
        } else if wall {
            3
        } else {
            1
        };
        assert_eq!(w.field_at(contact, FieldKind::Bile), intensity);
        assert_eq!(w.field_at(w.player(), FieldKind::Bile), u8::from(!wall));
    }
}

/// Reject out-of-bounds, discontinuous and impossible endpoint edits
/// even when the attacker and original creature ids are real.
#[test]
fn trajectory_edits_and_cross_revision_restores_are_rejected() {
    let s = arena(shooter("mon_biollante", "mon_horse", true, None), "t_grass");
    let mut w = outside(&s);
    w.advance_time(50).unwrap();
    let before = state(&w);
    for key in ["landing", "origin", "aim", "path"] {
        let mut raw = before.clone();
        let path = &mut raw["combat"]["report"]["attacks"][0]["trajectory"];
        let invalid = json!(Point { x: 999, y: 999 });
        if key == "path" {
            path[key][0] = invalid;
        } else {
            path[key] = invalid;
        }
        let snap: WorldSnapshot = serde_json::from_value(raw).unwrap();
        assert!(outside(&s)
            .restore_snapshot(&snap, |_| unreachable!())
            .is_err());
    }
    let mut old = game(&s);
    old.enable_senses(s.calendar()).unwrap();
    old.enable_settlement(s.calendar()).unwrap();
    old.advance_time(50).unwrap();
    assert!(old.combat_report().is_none());
    for (mut fresh, other) in [(old.clone(), &w), (outside(&s), &old)] {
        let snap = serde_json::from_value(state(other)).unwrap();
        assert!(fresh.restore_snapshot(&snap, |_| unreachable!()).is_err());
    }
}

/// Compare the same three-by-three diagonal in both distance modes.
/// It is just inside spray range in square mode and too far in circular mode.
#[test]
fn boomer_diagonal_range_uses_the_world_distance_setting() {
    use crt_core::Distance;
    let mut raw = shooter("mon_boomer", "mon_horse", true, None);
    raw["active_monsters"][1]["pos_abs"] = json!([-4, -4, 0]);
    let s = arena(raw, "t_grass");
    for (mode, fires) in [(Distance::Square, true), (Distance::Circular, false)] {
        let mut w = outside(&s);
        w.distance = mode;
        w.advance_time(50).unwrap();
        assert_eq!(
            w.last_special_attack() == Some(SpecialAttack::Boomer),
            fires
        );
        assert_eq!(w.field_at(w.player(), FieldKind::Bile), u8::from(fires));
        let mut fresh = outside(&s);
        fresh.distance = mode;
        resume_from(fresh, &w);
    }
}

/// A save can contain the coating even with no fresh combat record.
/// Verify its deadline and the imported acid and bile on another square.
#[test]
fn native_fields_and_sap_clocks_resume_without_reapplying_the_hit() {
    let files = Files::new();
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    let mut raw = dairy(5, false);
    let sap = json!({"12":{"eff_type":"sap","bp":"num_bp","intensity":1,"duration":3}});
    raw["player"]["effects"] = json!({"sap":sap});
    raw["active_monsters"][0]["effects"]["sap"] = sap;
    files.map(
        &json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_grass",144]],
        "fields":[4,5,["fd_acid",2,0,"fd_bile",1,0]]}]),
    );
    files.write("test.sav", raw);
    let s = files.load().unwrap();
    let mut w = current(&s);
    let at = w.player().neighbor(West).unwrap();
    assert_eq!(w.field_at(at, FieldKind::Acid), 2);
    assert_eq!(w.field_at(at, FieldKind::Bile), 1);
    w.advance_time(150).unwrap();
    let mut w = restore(&s, &w);
    assert_eq!(w.combat_conditions()[&CombatCondition::Sapped], 150);
    assert_eq!(w.monsters()[0].sap_until(), 300);
    w.advance_time(150).unwrap();
    let w = restore(&s, &w);
    assert!(!w.combat_conditions().contains_key(&CombatCondition::Sapped));
    assert_eq!(w.damage_taken(), 0);
}
