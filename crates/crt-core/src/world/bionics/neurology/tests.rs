use super::{MEMORY, SYNAPTIC};
use crate::{
    catalog::checkout::implants as data,
    character::{CharacterOptions, CharacterProfile, SkillRust},
    crafting::ItemWork,
    world::{Outlook, MOVES_PER_TURN},
    Calendar, MapSpec, Point, Survivor, Wave, World,
};
use anyhow::Result;
use serde_json::json;

const SOPORIFIC: &str = "bio_soporific";
const ABSORBER: &str = "bio_shock_absorber";
const STORAGE: &str = "bio_power_storage";

fn survivor() -> Result<World<'static>> {
    let spec: MapSpec = serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"}))?;
    let mut w = World::new(spec.build(data())?, Point { x: 1, y: 0 })?;
    w.enable_wave(Wave::CURRENT)?;
    let player = Survivor::new(data());
    w.set_survivor(player)?;
    w.seed_combat(42);
    w.enable_injuries()?;
    w.enable_needs()?;
    w.enable_disease_progression()?;
    w.enable_parasites()?;
    w.enable_environment(Calendar::new(0, 12, 14)?, 42)?;
    w.enable_training(&CharacterProfile::valley(player, 0))?;
    Ok(w)
}

fn start(ids: &[&str]) -> Result<World<'static>> {
    let mut w = survivor()?;
    w.enable_starting_surgery(ids, 8)?;
    Ok(w)
}

fn resume(ids: &[&str], source: &World<'_>) -> Result<World<'static>> {
    let save = serde_json::to_value(source.snapshot()?)?;
    let mut fresh = start(ids)?;
    fresh.restore_snapshot(&serde_json::from_value(save.clone())?, |_| unreachable!())?;
    assert_eq!(serde_json::to_value(fresh.snapshot()?)?, save);
    Ok(fresh)
}

/// A profession can grant the coprocessor, while a different job can buy
/// it only in a matching scenario. Older surgical games retain their rules.
#[test]
fn only_matching_starts_offer_the_switches() -> Result<()> {
    let c = data().character_catalog()?;
    let mut options = CharacterOptions {
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let ordinary = c.available_bionics(data(), &options);
    for id in [MEMORY, SYNAPTIC, ABSORBER, SOPORIFIC] {
        assert!(!ordinary.contains(&id), "{id}");
        assert!(survivor()?.enable_surgery(&[id], 0, 8).is_err(), "{id}");
    }
    options.profession = "bionic_student".into();
    assert!(c
        .preview(data(), &options, 42)?
        .implants
        .iter()
        .any(|s| s == MEMORY));
    for (scenario, profession, switches, price) in [
        ("lab_staff", "labtech", [MEMORY, SYNAPTIC], 2),
        ("cyberpunk", "bionic_labtech", [SOPORIFIC, ABSORBER], 3),
    ] {
        options.scenario = scenario.into();
        options.profession = profession.into();
        options.bionics.clear();
        let offers = c.available_bionics(data(), &options);
        assert!(switches.iter().all(|id| offers.contains(id)), "{scenario}");
        let before = c.preview(data(), &options, 42)?.advantages;
        options.bionics = switches.map(str::to_owned).to_vec();
        let profile = c.preview(data(), &options, 42)?;
        assert_eq!(profile.advantages - before, price);
        let ids: Vec<_> = profile.implants.iter().map(String::as_str).collect();
        let w = start(&ids)?;
        for id in switches {
            assert!(w.has_bionic(id) && !w.bionic_active(id), "{id}");
        }
    }
    Ok(())
}

/// Read an actual cookbook and martial manual. The saved martial study
/// time remains valid after switching the coprocessor off.
#[test]
fn the_reader_keeps_the_time_paid_for_a_shorter_chapter() -> Result<()> {
    let library = || -> Result<_> {
        let mut w = start(&[STORAGE, MEMORY])?;
        w.enable_combat()?;
        w.enable_martial_arts(0, &[])?;
        let cookbook = w.give_starting_item(data().item_kind("cookbook").unwrap())?;
        let manual = w.give_starting_item(data().item_kind("manual_karate").unwrap())?;
        Ok((w, cookbook, manual))
    };
    let (mut reader, cookbook, manual) = library()?;
    reader.set_bionic(MEMORY, true)?;
    let lesson = reader.item_work(data().recipe_catalog()?, cookbook, ItemWork::Study)?;
    assert_eq!(lesson.moves, 45_000);
    assert!(lesson.practice >= 46);
    let before = reader.elapsed_moves();
    assert!(reader.study_martial_manual(manual)?);
    let minutes = data()
        .item_definition("manual_karate")
        .unwrap()
        .study_minutes
        .unwrap_or(10);
    assert_eq!(reader.elapsed_moves() - before, 4500 * u64::from(minutes));
    reader.set_bionic(MEMORY, false)?;
    let mut save = serde_json::to_value(reader.snapshot()?)?;
    let (mut fresh, ..) = library()?;
    fresh.restore_snapshot(&serde_json::from_value(save.clone())?, |_| unreachable!())?;
    save["arts"]["study_moves"]["manual_karate"] = json!(100 * u64::from(minutes));
    let (mut fresh, ..) = library()?;
    assert!(fresh
        .restore_snapshot(&serde_json::from_value(save)?, |_| unreachable!())
        .is_err());
    Ok(())
}

/// Pay the activation price with less than the rust trigger in storage.
/// Reopen during the free first second and check the last paid second.
#[test]
fn memory_focus_reading_and_upkeep_follow_the_switch() -> Result<()> {
    let ids = &[STORAGE, MEMORY];
    let mut w = start(ids)?;
    let full = w.bionic_capacity_j();
    assert_eq!(w.bionic_power_j(), full);
    w.drain_bionic_power_j(full - 4);
    assert_eq!(w.effective_focus(), 100);
    assert_eq!(w.reading_minute(8), 6000);
    w.set_bionic(MEMORY, true)?;
    assert_eq!(w.bionic_power_j(), 2);
    assert_eq!(w.reading_minute(8), 4500);
    assert_eq!(w.effective_focus(), 110);
    let mut w = resume(ids, &w)?;
    w.advance_time(MOVES_PER_TURN)?;
    assert_eq!(w.bionic_power_j(), 2);
    assert_eq!(w.practice("cooking", 100, 10), 110);
    assert_eq!(w.training().unwrap().focus, 99);
    w.advance_time(MOVES_PER_TURN)?;
    assert_eq!(w.bionic_power_j(), 0);
    assert!(w.bionic_active(MEMORY));
    w.advance_time(MOVES_PER_TURN)?;
    assert!(!w.bionic_active(MEMORY));
    assert_eq!(w.effective_focus(), 99);
    assert_eq!(w.reading_minute(8), 6000);
    assert!(w.set_bionic(MEMORY, true).is_err());
    Ok(())
}

/// Several skills come due together. The first paid save spends 25 J and
/// the next skill cannot use the last joule to avoid its loss.
#[test]
fn skill_rust_rechecks_power_between_skills() -> Result<()> {
    let mut w = start(&[STORAGE, MEMORY])?;
    w.set_skill_rust(SkillRust::Vanilla)?;
    for i in 0..64 {
        w.training
            .as_mut()
            .unwrap()
            .skills
            .insert(format!("skill{i:02}"), 7);
    }
    w.set_bionic(MEMORY, true)?;
    let upkeep = 2 * 2047;
    w.drain_bionic_power_j(w.bionic_power_j() - upkeep - 26);
    let mut long_wait = w.clone();
    w.advance_time(2048 * MOVES_PER_TURN)?;
    assert_eq!(w.bionic_power_j(), 1);
    assert_eq!(w.skill("skill00"), 7);
    assert_eq!(w.skill("skill63"), 6);
    w.advance_time(MOVES_PER_TURN)?;
    long_wait.advance_time(2049 * MOVES_PER_TURN)?;
    assert!(!long_wait.bionic_active(MEMORY));
    assert_eq!(long_wait.bionic_power_j(), 1);
    assert_eq!(long_wait.training(), w.training());
    Ok(())
}

/// Synaptic regeneration charges after the first 100 seconds, even when
/// saved at turn zero. It prevents sleep debt without removing fatigue.
#[test]
fn regeneration_keeps_its_timer_and_protects_only_while_powered() -> Result<()> {
    let ids = &[STORAGE, SYNAPTIC];
    let mut w = start(ids)?;
    w.drain_bionic_power_j(w.bionic_power_j() - 2000);
    w.set_bionic(SYNAPTIC, true)?;
    let mut w = resume(ids, &w)?;
    w.advance_time(100 * MOVES_PER_TURN)?;
    assert_eq!(w.bionic_power_j(), 2000);
    assert_eq!(w.implant_timer(SYNAPTIC), Some(0));
    let mut w = resume(ids, &w)?;
    w.advance_time(MOVES_PER_TURN)?;
    assert_eq!(w.bionic_power_j(), 1000);
    assert_eq!(w.implant_timer(SYNAPTIC), Some(99));
    w.advance_time(199 * MOVES_PER_TURN)?;
    assert_eq!(w.bionic_power_j(), 0);
    assert!(w.bionic_active(SYNAPTIC));
    assert!(w.needs().unwrap().fatigue > 0);
    assert_eq!(w.needs().unwrap().sleep_deprivation, 0);
    w.advance_time(300 * MOVES_PER_TURN)?;
    assert!(!w.bionic_active(SYNAPTIC));
    assert!(w.needs().unwrap().sleep_deprivation > 0);
    Ok(())
}

/// These two switches need no battery. Check the sleep outlook and the
/// padding's eye exemption both with the devices on and after disabling.
#[test]
fn the_unpowered_switches_work_without_storage() -> Result<()> {
    let mut w = start(&[SOPORIFIC, ABSORBER])?;
    w.needs.as_mut().unwrap().fatigue = 144;
    assert_eq!(w.bionic_capacity_j(), 0);
    assert_eq!(w.sleep_outlook(), Outlook::Never);
    w.set_bionic(SOPORIFIC, true)?;
    w.set_bionic(ABSORBER, true)?;
    assert_eq!(w.sleep_outlook(), Outlook::Certain);
    for part in ["torso", "leg_l", "arm_r", "foot_l", "mouth"] {
        assert_eq!(w.implant_encumbrance(part), 3, "{part}");
    }
    assert_eq!(w.implant_encumbrance("eyes"), 0);
    w.set_bionic(ABSORBER, false)?;
    w.set_bionic(SOPORIFIC, false)?;
    assert_eq!(w.implant_encumbrance("torso"), 0);
    assert_eq!(w.sleep_outlook(), Outlook::Never);
    Ok(())
}
