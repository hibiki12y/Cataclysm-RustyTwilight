use super::{World, MOVES_PER_TURN, OVERRIDE};
use crate::{
    catalog::checkout::implants, character::CharacterOptions, Calendar, MapSpec, Point, SignKind,
    Survivor, Wave,
};
use anyhow::Result;
use serde_json::json;

fn start(module: &str, scenario: bool) -> Result<World<'static>> {
    let data = implants();
    let spec: MapSpec = serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"}))?;
    let mut w = World::new(spec.build(data)?, Point { x: 1, y: 0 })?;
    w.enable_wave(Wave::CURRENT)?;
    w.set_survivor(Survivor::new(data))?;
    w.enable_injuries()?;
    w.enable_needs()?;
    w.enable_environment(Calendar::new(0, 12, 14)?, 42)?;
    w.enable_radiation(0)?;
    if scenario {
        w.enable_starting_surgery(&["bio_power_storage", module, OVERRIDE], 8)?;
    } else {
        w.enable_surgery(&["bio_power_storage", module], 100_000, 8)?;
    }
    w.give_starting_item(data.item_kind("plut_cell").unwrap())?;
    Ok(w)
}

fn load_one_cell(w: &mut World<'_>) -> Result<()> {
    let id = w
        .instances()
        .find(|i| w.item_id(i.kind) == "plut_cell")
        .unwrap()
        .id;
    assert_eq!(w.fuel_bionics(id, 1)?, 1);
    w.drain_bionic_power_j(99_000);
    Ok(())
}

/// The lab's reactor includes the override at no extra cost. A full
/// plutonium charge lasts twenty seconds. Save just before the second bill.
#[test]
fn reactor_override_uses_the_tank_and_restores_its_switch() -> Result<()> {
    let data = implants();
    let choices = data.character_catalog()?;
    let mut options = CharacterOptions {
        scenario: "lab_chal".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let base = choices.preview(data, &options, 42)?;
    options.bionics.push("bio_reactor".into());
    let purchased = choices.preview(data, &options, 42)?;
    assert_eq!(purchased.advantages, base.advantages + 3);
    assert_eq!(purchased.implants, ["bio_reactor", OVERRIDE]);
    assert!(!choices
        .available_bionics(data, &options)
        .contains(&OVERRIDE));
    let make = || start("bio_reactor", true);
    let mut w = make()?;
    load_one_cell(&mut w)?;
    w.set_bionic(OVERRIDE, true)?;
    assert_eq!(w.bionic_power_j(), 990);
    w.advance_time(MOVES_PER_TURN)?;
    assert_eq!(w.bionic_power_j(), 41_040);
    assert_eq!(w.current_radiation(), 2);
    assert_eq!(w.implant_fuel().unwrap()["plut_cell"], 950);
    let saved = serde_json::to_vec(&w.snapshot()?)?;
    let mut resumed = make()?;
    resumed.restore_snapshot(&serde_json::from_slice(&saved)?, |_| unreachable!())?;
    resumed.advance_time(MOVES_PER_TURN)?;
    assert_eq!(resumed.bionic_power_j(), 81_080);
    resumed.advance_time(18 * MOVES_PER_TURN)?;
    assert_eq!(resumed.current_radiation(), 40);
    assert!(resumed.implant_fuel().unwrap().is_empty());
    assert!(resumed.bionic_active(OVERRIDE));
    resumed.advance_time(MOVES_PER_TURN)?;
    assert!(!resumed.bionic_active(OVERRIDE));
    assert_eq!(resumed.implant_sign().unwrap().kind, SignKind::PoweredDown);
    assert_eq!(resumed.current_radiation(), 40);
    for _ in 0..20 {
        w.advance_time(MOVES_PER_TURN)?;
    }
    assert_eq!(w.bionic_power_j(), resumed.bionic_power_j());
    assert_eq!(w.current_radiation(), resumed.current_radiation());
    assert_eq!(w.implant_sign(), resumed.implant_sign());
    Ok(())
}

/// Only an active basic reactor irradiates the new survivor. The advanced
/// module and the reactor in an earlier campaign retain their safe behavior.
#[test]
fn reactor_emission_depends_on_module_and_rules() -> Result<()> {
    for (module, scenario, dose) in [
        ("bio_reactor", true, 2),
        ("bio_advreactor", true, 0),
        ("bio_reactor", false, 0),
    ] {
        let mut w = start(module, scenario)?;
        load_one_cell(&mut w)?;
        w.set_bionic(module, true)?;
        w.advance_time(2 * MOVES_PER_TURN)?;
        assert_eq!(w.current_radiation(), dose);
        assert_eq!(w.bionic_power_j(), 11_000);
        w.set_bionic(module, false)?;
        w.advance_time(MOVES_PER_TURN)?;
        assert_eq!(w.current_radiation(), dose);
    }
    Ok(())
}
