//! Check a live component through public actions. Each vehicle consists
//! of one ordinary frame, named working parts and a physical cable spool.
use super::*;

fn empty() -> World<'static> {
    let mut w = game(true);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_vehicle_assembly().unwrap();
    w.enable_compartment_cooling().unwrap();
    w.enable_vehicle_cables().unwrap();
    w
}

fn station(energy: &[u64], extras: &[&[&str]]) -> World<'static> {
    let mut w = empty();
    let mut saved = state(&w);
    let cars = [p(10, 9), p(9, 8), p(9, 10), p(8, 9)];
    let fleet = energy
        .iter()
        .enumerate()
        .map(|(i, j)| {
            let parts = ["frame_vertical", "storage_battery"]
                .into_iter()
                .chain(extras.get(i).copied().unwrap_or_default().iter().copied())
                .map(|name| json!({"part":name,"offset":[0,0],"hp":1,"fuel":null,"charges":0}))
                .collect::<Vec<_>>();
            json!({"id":i+1,"prototype":"none","zone":w.active_zone(),
            "origin":cars[i],"facing":East,"speed":0,"engine_on":false,"lights_on":false,
            "parts":parts,"cargo":[],"battery_j":j,"folded_item":null})
        })
        .collect::<Vec<_>>();
    saved["vehicles"]["vehicles"] = json!(fleet);
    restore(&mut w, saved).unwrap();
    w
}

fn reopen(w: &World<'_>) -> World<'static> {
    let mut copy = empty();
    restore(&mut copy, state(w)).unwrap();
    assert_eq!(state(&copy), state(w));
    copy
}

fn cable(w: &mut World<'_>, from: u32, to: u32, item: u64) {
    let link = w
        .vehicle_cable_options(from)
        .into_iter()
        .find(|c| c.other == to && c.item == item)
        .unwrap();
    w.vehicle_cable_action(from, link).unwrap();
}

fn wear_pack(w: &mut World<'_>) {
    let pack = give(w, "backpack");
    assert!(matches!(
        w.apply(Action::ToggleInstance(pack)),
        Outcome::Worn(_)
    ));
}

/// If the survivor cannot carry a detached heavy spool, both battery
/// connections, the spool id and elapsed time must remain intact.
#[test]
fn vehicle_network_full_hands_leave_the_cable_connected() {
    let mut w = station(&[0, 4_000], &[]);
    let item = give(&mut w, "jumper_cable_heavy");
    cable(&mut w, 1, 2, item);
    let before = state(&w);
    let link = w
        .vehicle_cable_options(2)
        .into_iter()
        .find(|opt| opt.item == item)
        .unwrap();
    assert!(link.disconnect);
    assert!(w.vehicle_cable_action(2, link).is_err());
    assert_eq!(state(&reopen(&w)), before);
    assert_eq!(w.vehicle_network_charge_j(1), Some(4_000));
}

fn readings(w: &World<'_>) -> Vec<u64> {
    w.vehicles().map(|v| v.battery_j).collect()
}

/// Connect A-B, B-D, A-C and C-D in the order measured in BN. Drawing
/// 450 kJ from A visits C before D. No path counts the same battery twice.
#[test]
fn vehicle_network_draws_once_in_breadth_first_order_through_a_cycle() {
    let mut w = station(&[100_000, 200_000, 300_000, 400_000], &[]);
    let cell = give(&mut w, "heavy_battery_cell");
    w.set_initial_charge(cell, 0).unwrap();
    let spools = [
        "jumper_cable",
        "jumper_cable_heavy",
        "jumper_cable_debug",
        "jumper_cable",
    ]
    .map(|name| give(&mut w, name));
    wear_pack(&mut w);
    assert_eq!(w.vehicle_network_charge_j(0), None);
    assert_eq!(w.vehicle_network_charge_j(u32::MAX), None);
    assert_eq!(w.vehicle_network_charge_j(1), Some(100_000));
    for ((a, b, total), item) in [(1, 2, 300), (2, 4, 700), (1, 3, 1000), (3, 4, 1000)]
        .into_iter()
        .zip(spools)
    {
        cable(&mut w, a, b, item);
        w = reopen(&w);
        assert_eq!(w.vehicle_network_charge_j(1), Some(total * 1000));
    }
    act(
        &mut w,
        Charge {
            item: cell,
            amount: 450,
        },
    );
    assert_eq!(readings(&w), [0, 0, 150_000, 400_000]);
    assert_eq!(w.battery(cell).unwrap().charges, 450);
    let mut w = reopen(&w);
    act(
        &mut w,
        Discharge {
            item: cell,
            amount: 350,
        },
    );
    assert_eq!(readings(&w), [350_000, 0, 150_000, 400_000]);
    assert_eq!(w.vehicle_network_charge_j(4), Some(900_000));
    cable(&mut w, 1, 3, spools[2]);
    assert_eq!(w.vehicle_network_charge_j(3), Some(900_000));
    cable(&mut w, 1, 2, spools[0]);
    assert_eq!(w.vehicle_network_charge_j(1), Some(350_000));
    assert_eq!(reopen(&w).vehicle_network_charge_j(3), Some(550_000));
}

/// A cell only accepts whole charges. Combine fractions across the wire
/// in both directions, and roll back a transfer below one kJ.
#[test]
fn vehicle_network_rounds_after_summing_and_fills_the_local_battery_first() {
    let mut w = station(&[310, 720], &[]);
    let cell = give(&mut w, "light_battery_cell");
    w.set_initial_charge(cell, 0).unwrap();
    let spool = give(&mut w, "jumper_cable");
    cable(&mut w, 1, 2, spool);
    let report = w
        .vehicle_action(
            1,
            Charge {
                item: cell,
                amount: 10,
            },
        )
        .unwrap();
    assert_eq!(report.transferred, 1);
    assert_eq!(readings(&w), [0, 30]);
    let before = state(&w);
    assert!(w
        .vehicle_action(
            1,
            Charge {
                item: cell,
                amount: 1
            }
        )
        .is_err());
    assert_eq!(state(&w), before);
    let mut charged = before;
    let cap = w.vehicle_capacity(1).unwrap() * 1000;
    charged["vehicles"]["vehicles"][0]["battery_j"] = json!(cap - 499);
    let mut copy = empty();
    restore(&mut copy, charged).unwrap();
    act(
        &mut copy,
        Discharge {
            item: cell,
            amount: 1,
        },
    );
    assert_eq!(readings(&reopen(&copy)), [cap, 531]);
    assert_eq!(copy.battery(cell).unwrap().charges, 0);
}

/// A locally empty battery runs a lamp and freezer from its neighbor.
/// Compare a single wait with a save one move before the shared blackout.
#[test]
fn vehicle_network_blackout_stops_remote_cooling_and_refreshes_sight() {
    let mut w = station(&[0, 2450], &[&["minifreezer", "headlight"]]);
    let apple = give(&mut w, "apple");
    let spool = give(&mut w, "jumper_cable");
    act(&mut w, Store(apple));
    assert!(w.vehicle_action(1, ToggleCooling(Freezer)).is_err());
    cable(&mut w, 1, 2, spool);
    act(&mut w, ToggleCoolingAt(2));
    act(&mut w, ToggleLights);
    let target = p(12, 9);
    assert!(w.vehicle_illuminates(target));
    assert_eq!(readings(&w), [0, 2260]);
    let mut all = reopen(&w);
    all.advance_time(3600).unwrap();
    // 2260 J at 145 W lasts through the sixteenth completed second.
    w.advance_time(1569).unwrap();
    assert_eq!(readings(&w), [0, 85]);
    assert!(w.vehicle_illuminates(target));
    assert!(w.cargo_holds(1)[0].enabled);
    let mut split = reopen(&w);
    split.advance_time(1).unwrap();
    assert!(!split.vehicle_illuminates(target));
    assert!(split.vehicle(1).unwrap().cooling_parts.is_empty());
    assert_eq!(readings(&split), [0, 0]);
    split.advance_time(2030).unwrap();
    assert_eq!(age(&split, apple), age(&all, apple));
    assert_eq!(state(&split), state(&all));
}

/// Pulling the only supply cable immediately disables a dependent light.
/// Reconnecting gives it power without silently turning it back on.
#[test]
fn vehicle_network_detaching_a_live_supply_reconciles_its_whole_component() {
    let mut w = station(&[0, 0, 25_000], &[&["headlight"], &["minifreezer"]]);
    let ab = give(&mut w, "jumper_cable");
    let bc = give(&mut w, "jumper_cable_heavy");
    wear_pack(&mut w);
    cable(&mut w, 1, 2, ab);
    cable(&mut w, 2, 3, bc);
    act(&mut w, ToggleLights);
    w.vehicle_action(2, ToggleCooling(Freezer)).unwrap();
    assert!(w.vehicle_illuminates(p(12, 9)));
    assert!(reopen(&w).cargo_holds(2)[0].enabled);
    cable(&mut w, 3, 2, bc);
    assert!(!w.vehicle_illuminates(p(12, 9)));
    assert!(!w.cargo_holds(2)[0].enabled);
    let left = w.vehicle(3).unwrap().battery_j;
    let mut w = reopen(&w);
    cable(&mut w, 2, 3, bc);
    assert_eq!(w.vehicle_network_charge_j(1), Some(left));
    assert!(!w.vehicle(1).unwrap().lights_on);
    assert!(w.vehicle(2).unwrap().cooling_parts.is_empty());
}

/// A panel at capacity exports its surplus. When a depleted network cuts
/// power, later generation cannot automatically restart the freezer.
#[test]
fn vehicle_network_solar_surplus_and_first_second_cutoff_survive_split_waits() {
    let mut w = station(&[0, 0], &[&["solar_panel"], &["minifreezer"]]);
    let spool = give(&mut w, "jumper_cable");
    cable(&mut w, 1, 2, spool);
    let cap = w.vehicle_capacity(1).unwrap() * 1000;
    let mut charged = state(&w);
    charged["vehicles"]["vehicles"][0]["battery_j"] = json!(cap);
    let mut full = empty();
    restore(&mut full, charged).unwrap();
    full.advance_time(200).unwrap();
    assert_eq!(energy(&full), cap);
    assert!(full.vehicle(2).unwrap().battery_j > 0);
    let mut dying = state(&w);
    dying["vehicles"]["vehicles"][0]["battery_j"] = json!(1);
    let mut w = empty();
    restore(&mut w, dying).unwrap();
    w.vehicle_action(2, ToggleCoolingAt(2)).unwrap();
    assert!(!w.cargo_holds(2)[0].enabled);
    assert!(energy(&w) > 0);
    let mut second = reopen(&w);
    w.advance_time(12_037).unwrap();
    for n in [5_968, 1, 1, 6067] {
        second.advance_time(n).unwrap();
    }
    assert_eq!(readings(&w), readings(&reopen(&second)));
    assert!(!second.cargo_holds(2)[0].enabled);
}

/// Join two pairs, draw from the first cable in attachment order, then
/// remove both links to the first car. A warmed clone keeps its own graph,
/// and reloading the split network must rebuild it from physical links.
#[test]
fn vehicle_network_rebuilds_only_the_changed_connections() {
    let mut w = station(&[1000, 2000, 3000, 4000], &[]);
    let cell = give(&mut w, "light_battery_cell");
    w.set_initial_charge(cell, 0).unwrap();
    let [ac, bd, ab] = ["jumper_cable", "jumper_cable", "jumper_cable"].map(|s| give(&mut w, s));
    wear_pack(&mut w);
    let charge = |w: &World| [1, 2, 3, 4].map(|id| w.vehicle_network_charge_j(id).unwrap());
    assert_eq!(charge(&w), [1000, 2000, 3000, 4000]);
    cable(&mut w, 1, 3, ac);
    assert_eq!(charge(&w), [4000, 2000, 4000, 4000]);
    cable(&mut w, 2, 4, bd);
    assert_eq!(charge(&w), [4000, 6000, 4000, 6000]);
    let pairs = w.clone();
    cable(&mut w, 1, 2, ab);
    assert_eq!(charge(&w), [10000; 4]);
    act(
        &mut w,
        Charge {
            item: cell,
            amount: 3,
        },
    );
    assert_eq!(charge(&w), [7000; 4]);
    cable(&mut w, 1, 2, ab);
    assert_eq!(charge(&w), [1000, 6000, 1000, 6000]);
    cable(&mut w, 1, 3, ac);
    assert!(!w.vehicle_has_cables(1));
    assert_eq!(charge(&w), [0, 6000, 1000, 6000]);
    assert_eq!(charge(&pairs), [4000, 6000, 4000, 6000]);
    assert_eq!(charge(&reopen(&w)), charge(&w));
    assert!(state(&w)["vehicles"]["cables"].get("index").is_none());
}

/// A lit car with no local charge must check both cable ends before
/// looking up a remote battery. Reject invalid ids without changing the world.
#[test]
fn vehicle_network_rejects_invalid_endpoints_before_following_a_live_supply() {
    let mut w = station(&[0, 20_000], &[&["headlight"]]);
    let item = give(&mut w, "jumper_cable");
    cable(&mut w, 1, 2, item);
    act(&mut w, ToggleLights);
    let valid = state(&w);
    let mut copy = empty();
    let before = state(&copy);
    for endpoint in ["a", "b"] {
        for id in [0, 3, 4096, 4097, u32::MAX] {
            let mut changed = valid.clone();
            changed["vehicles"]["cables"]["links"][0][endpoint] = json!(id);
            assert!(restore(&mut copy, changed).is_err(), "{endpoint}={id}");
            assert_eq!(state(&copy), before);
        }
    }
    restore(&mut copy, valid).unwrap();
    assert!(copy.vehicle_illuminates(p(12, 9)));
}
