use super::*;
use crate::{
    catalog::checkout::implants as data, BodyPart, Calendar, Dose, MapSpec, Point, Survivor, Wave,
};
use serde_json::json;

fn survivor() -> Result<World<'static>> {
    let data = data();
    let map: MapSpec = serde_json::from_value(json!({
        "rows":[".#......"], "fill_ter":"t_floor", "terrain":{"#":"t_wall"}
    }))?;
    let mut w = World::new(map.build(data)?, Point { x: 0, y: 0 })?;
    w.enable_wave(Wave::CURRENT)?;
    w.set_survivor(Survivor::new(data))?;
    w.seed_combat(42);
    w.enable_injuries()?;
    w.enable_needs()?;
    w.enable_disease_progression()?;
    w.enable_parasites()?;
    w.enable_environment(Calendar::new(0, 0, 14)?, 42)?;
    Ok(w)
}

fn watching() -> Result<World<'static>> {
    let mut w = survivor()?;
    w.enable_starting_surgery(&["bio_power_storage", "bio_alarm"], 8)?;
    w.set_bionic("bio_alarm", true)?;
    Ok(w)
}

/// An unseen actor exactly five tiles away can wake the survivor and
/// interrupt a wait or task. A restored alert cannot interrupt another task.
#[test]
fn an_unseen_actor_interrupts_sleep_and_long_activities() -> Result<()> {
    let mut w = watching()?;
    let at = Point { x: 5, y: 0 };
    w.spawn_monster(at, "mon_generator")?;
    assert!(!w.can_see(at));
    w.needs.as_mut().unwrap().fatigue = 500;
    w.sleep_for(30)?;
    let turn = u64::from(MOVES_PER_TURN);
    assert_eq!(w.elapsed_moves(), turn);
    assert_eq!(w.sleep_report().unwrap().ended, Some(Wake::Danger));
    assert_eq!(w.bionic_power_j(), 74_999);
    w.advance_wait(30 * MOVES_PER_TURN)?;
    assert_eq!(w.elapsed_moves(), 2 * turn);
    assert_eq!(w.bionic_power_j(), 49_998);
    assert!(!w.advance_guided_activity(30 * MOVES_PER_TURN, |_| true)?);
    assert_eq!(w.elapsed_moves(), 3 * turn);
    assert_eq!(w.bionic_power_j(), 24_997);
    // A low reserve does not shut the switch off if it can still pay upkeep.
    assert!(w.advance_guided_activity(2 * MOVES_PER_TURN, |_| true)?);
    assert_eq!(w.elapsed_moves(), 5 * turn);
    assert_eq!(w.bionic_power_j(), 24_995);
    assert!(w.bionic_active("bio_alarm"));
    Ok(())
}

/// A phantom nearby and a real creature six tiles away are both ignored.
/// Splitting the next turn into short actions must still pay only once.
#[test]
fn the_sensor_ignores_hallucinations_and_only_triggers_on_whole_turns() -> Result<()> {
    let mut w = watching()?;
    w.spawn_monster(Point { x: 6, y: 0 }, "mon_generator")?;
    w.spawn_hallucination("mon_zombie", Point { x: 2, y: 0 })?;
    w.advance_time(MOVES_PER_TURN)?;
    assert_eq!(w.bionic_power_j(), 99_999);
    assert!(w.implant_sign().is_none());
    w.spawn_monster(Point { x: 5, y: 0 }, "mon_generator")?;
    w.advance_time(MOVES_PER_TURN - 1)?;
    assert_eq!(w.bionic_power_j(), 99_999);
    w.advance_time(1)?;
    assert_eq!(w.bionic_power_j(), 74_998);
    let sign = w.implant_sign().unwrap();
    assert_eq!(sign.kind, SignKind::MotionAlarm);
    assert_eq!(sign.second, 2);
    Ok(())
}

/// Alcohol also raises the painkiller level. The analyzer reports both
/// effects, but only one infection for two limbs with infected wounds.
#[test]
fn the_analyzer_groups_effects_by_id_and_preserves_their_rating() -> Result<()> {
    for id in ["bio_blood_anal", "bio_alarm"] {
        assert!(survivor()?.enable_surgery(&[id], 0, 8).is_err());
    }
    let mut w = survivor()?;
    w.enable_starting_surgery(&["bio_power_storage", "bio_blood_anal"], 8)?;
    for arm in [BodyPart::ArmL, BodyPart::ArmR] {
        w.infect_wound(arm);
    }
    for id in ["drunk", "adrenaline"] {
        w.take_dose(Dose {
            id,
            seconds: 180,
            ..Default::default()
        })?;
    }
    assert!(w.needs().unwrap().effect_symptoms.unwrap().painkiller > 0);
    w.analyze_blood_implant()?;
    assert_eq!(
        w.blood_analysis_results(),
        [
            ("Adrenaline Spike", true),
            ("Alcohol", false),
            ("Bacterial Infection", false),
            ("Painkiller", false),
        ]
    );
    assert_eq!(w.bionic_power_j(), 99_900);
    assert_eq!(w.elapsed_moves(), 0);
    Ok(())
}
