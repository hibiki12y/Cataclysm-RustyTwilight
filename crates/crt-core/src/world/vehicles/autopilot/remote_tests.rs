use super::*;
use crate::{
    catalog::checkout::implants, character::CharacterOptions, vehicles::VehicleAction, Calendar,
    MapSpec, Survivor, Wave,
};
use serde_json::json;

const REMOTE: &str = "bio_remote";
const START: Point = Point { x: 9, y: 9 };
const PAD: Point = Point { x: 10, y: 10 };

fn operator() -> Result<World<'static>> {
    let data = implants();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(90); 24], "fill_ter":"t_pavement"
    }))?;
    let mut w = World::new(spec.build(data)?, START)?;
    w.enable_wave(Wave::CURRENT)?;
    w.enable_vehicles(data.vehicle_catalog()?, Calendar::default())?;
    w.set_survivor(Survivor::new(data))?;
    w.enable_injuries()?;
    w.enable_combat()?;
    w.enable_ranged()?;
    w.enable_traps(42)?;
    w.enable_vehicle_hazards(42)?;
    w.enable_settlement(Calendar::default())?;
    w.enable_vehicle_assembly()?;
    w.enable_starting_surgery(
        &["bio_batteries", "bio_power_storage", REMOTE, "bio_infolink"],
        8,
    )?;
    Ok(w)
}

fn drone(w: &mut World<'_>) -> Result<u32> {
    let item = w.place_single_by_id(Point { x: 8, y: 9 }, "delivery_drone_item")?;
    Ok(w.unfold_item(item, PAD)?.0)
}

/// Use the operator's actual unfolding drone. An empty yard refuses the
/// switch. A successful link drives the drone and never carries the operator.
#[test]
fn bionic_remote_controls_a_delivery_drone_without_a_physical_remote() -> Result<()> {
    let data = implants();
    let characters = data.character_catalog()?;
    let options = CharacterOptions {
        map_start: true,
        freeform: true,
        profession: "drone_op".into(),
        ..Default::default()
    };
    let pilot = characters.preview(data, &options, 42)?;
    assert_eq!(pilot.implants, characters.professions["drone_op"].bionics);
    let mut w = operator()?;
    assert!(w.set_bionic(REMOTE, true).is_err());
    assert!(w.remote_controller_item().is_none());
    assert_eq!(w.bionic_power_j(), 100_000);
    let id = drone(&mut w)?;
    assert_eq!(w.bionic_remote_target(), Some(id));
    w.set_bionic(REMOTE, true)?;
    assert_eq!(w.remote_vehicle(), Some(id));
    assert_eq!(w.bionic_power_j(), 99_000);
    assert_eq!(w.implant_timer(REMOTE), Some(24));
    w.vehicle_action(
        id,
        VehicleAction::Drive {
            steer: 0,
            throttle: 1,
        },
    )?;
    let first = w.vehicle(id).unwrap().origin;
    assert_ne!(first, PAD);
    let before = w.vehicle(id).unwrap().facing;
    let saved = w.snapshot()?;
    let mut w = operator()?;
    w.restore_snapshot(&saved, |_| unreachable!())?;
    w.vehicle_action(
        id,
        VehicleAction::Drive {
            steer: 1,
            throttle: 0,
        },
    )?;
    assert_ne!(w.vehicle(id).unwrap().facing, before);
    assert_ne!(w.vehicle(id).unwrap().origin, first);
    assert_eq!(w.remote_vehicle(), Some(id));
    assert_eq!(w.player(), START);
    w.set_bionic(REMOTE, false)?;
    assert!(!w.bionic_active(REMOTE));
    assert!(w.remote_vehicle().is_none());
    assert_eq!(w.vehicle(id).unwrap().speed, 0);
    Ok(())
}

/// An intact battery and remote control cannot make a grounded drone
/// take off. Reject the link without charging the controller.
#[test]
fn bionic_remote_skips_a_drone_with_broken_rotors() -> Result<()> {
    let mut w = operator()?;
    let id = drone(&mut w)?;
    w.vehicle_mut(id)
        .parts
        .iter_mut()
        .find(|part| part.part == "drone_rotors")
        .unwrap()
        .hp = 0;
    assert_eq!(w.bionic_remote_target(), None);
    assert!(w.start_bionic_remote(id).is_err());
    assert_eq!(w.bionic_power_j(), 100_000);
    Ok(())
}

/// Saving a live link preserves its separate 24-second timer. Loss of power
/// turns off both ends. Editing out either endpoint must prevent a reload.
#[test]
fn bionic_remote_pays_for_the_link_and_reloads_both_ends() -> Result<()> {
    let mut w = operator()?;
    let id = drone(&mut w)?;
    w.start_bionic_remote(id)?;
    w.advance_time(24 * MOVES_PER_TURN)?;
    assert_eq!(w.bionic_power_j(), 99_000);
    let saved = serde_json::to_value(w.snapshot()?)?;
    let mut copy = operator()?;
    copy.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
    assert_eq!(copy.implant_remote_vehicle(), Some(id));
    copy.advance_time(MOVES_PER_TURN)?;
    assert_eq!(copy.bionic_power_j(), 98_000);
    copy.drain_bionic_power_j(97_001);
    copy.advance_time(24 * MOVES_PER_TURN)?;
    assert_eq!(copy.bionic_power_j(), 999);
    assert!(copy.remote_vehicle().is_none());
    assert!(!copy.bionic_active(REMOTE));
    assert!(!copy.vehicle(id).unwrap().engine_on);
    assert!(copy.start_bionic_remote(id).is_err());
    let mut changed = saved.clone();
    changed["bionics"]["active"] = json!([]);
    assert!(operator()?
        .restore_snapshot(&serde_json::from_value(changed)?, |_| unreachable!())
        .is_err());
    let mut changed = saved;
    changed["vehicles"]["vehicles"][0]["systems"] = json!({});
    changed["vehicles"]["vehicles"][0]["engine_on"] = json!(false);
    assert!(operator()?
        .restore_snapshot(&serde_json::from_value(changed)?, |_| unreachable!())
        .is_err());
    Ok(())
}

/// Breaking contact must neither continue to spend power nor leave an
/// orphaned vehicle running when the player walks back into range.
#[test]
fn bionic_remote_loses_contact_out_of_range() -> Result<()> {
    let mut w = operator()?;
    let id = drone(&mut w)?;
    w.start_bionic_remote(id)?;
    w.player = Point { x: 71, y: 9 };
    w.advance_time(MOVES_PER_TURN)?;
    assert_eq!(w.remote_vehicle(), None);
    assert!(!w.bionic_active(REMOTE));
    assert!(w.start_bionic_remote(id).is_err());
    w.player = START;
    w.advance_time(60 * MOVES_PER_TURN)?;
    assert_eq!(w.bionic_power_j(), 99_000);
    assert!(!w.vehicle(id).unwrap().engine_on);
    Ok(())
}

/// What: dropping an active `remotevehcontrol` terminates the remote link,
/// stops the idle vehicle's engine, avoids draining the ground controller,
/// and leaves a snapshot that restores cleanly; `tick_vehicle` also cuts the
/// link if the controller leaves inventory through another path.
/// Why: issue #615 showed dropping an active `remotevehcontrol` left
/// `remote: true`, kept draining the ground controller, and produced a save
/// that failed `--load` with `"missing remote controller item"`.
/// How: start remote control on `delivery_drone` using a carried
/// `remotevehcontrol` loaded with a 100-charge `light_battery_cell`, drop it
/// via `Action::Drop`, verify immediate disconnect + 5-minute wait + snapshot
/// round-trip, then bypass `place_carried` with `put_unit` and verify
/// `advance_time` disconnects before draining or saving.
#[test]
fn dropping_remote_controller_disconnects_and_keeps_snapshot_loadable() -> Result<()> {
    let mut w = operator()?;
    let id = drone(&mut w)?;
    let remote = w.give_starting_item(w.map.catalog().item_kind("remotevehcontrol").unwrap())?;
    let cell = w.give_starting_item(w.map.catalog().item_kind("light_battery_cell").unwrap())?;
    w.set_initial_charge(cell, 100)?;
    w.load_tool_cell(remote, cell)?;
    w.start_remote_control(id, remote)?;
    assert_eq!(w.remote_vehicle(), Some(id));
    assert!(w.vehicle(id).unwrap().engine_on);

    // Dropping the controller must cut the link at once and keep snapshots valid.
    assert!(matches!(
        w.apply(crate::Action::Drop {
            id: remote,
            count: 1,
            position: START,
        }),
        crate::Outcome::Dropped(_)
    ));
    assert_eq!(w.remote_vehicle(), None);
    assert!(!w.vehicle(id).unwrap().engine_on);
    assert_eq!(w.vehicle(id).unwrap().speed, 0);
    let snap = w.snapshot()?;
    operator()?.restore_snapshot(&snap, |_| unreachable!())?;

    // Waiting 5 minutes must not drain the dropped controller.
    w.advance_time(300 * MOVES_PER_TURN)?;
    assert_eq!(w.power(remote).map(|(_, level)| level), Some(100));
    let snap = w.snapshot()?;
    operator()?.restore_snapshot(&snap, |_| unreachable!())?;

    // Defense in depth: if the controller leaves inventory via `put_unit`,
    // `tick_vehicle` must disconnect it without draining or leaving an unloadable save.
    assert!(matches!(
        w.apply(crate::Action::Pickup(remote)),
        crate::Outcome::PickedUp(_)
    ));
    w.start_remote_control(id, remote)?;
    assert_eq!(w.remote_vehicle(), Some(id));
    w.put_unit(remote, Some(START));
    w.advance_time(10 * MOVES_PER_TURN)?;
    assert_eq!(w.remote_vehicle(), None);
    assert!(!w.vehicle(id).unwrap().engine_on);
    assert_eq!(w.power(remote).map(|(_, level)| level), Some(100));
    let snap = w.snapshot()?;
    operator()?.restore_snapshot(&snap, |_| unreachable!())?;
    Ok(())
}
