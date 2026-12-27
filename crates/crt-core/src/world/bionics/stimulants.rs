//! The adrenaline pump delivers one dose. Dopamine stimulators refresh an
//! ordinary morale entry every active turn, independently of their power bill.

use super::World;
use crate::character::{MoraleGain, MoraleSubject};
use crate::{Dose, DoseOutcome};
use anyhow::{ensure, Result};

pub(super) const PUMP: &str = "bio_adrenaline";
pub(super) const DOPAMINE: &str = "afs_bio_dopamine_stimulators";

impl World<'_> {
    pub(in crate::world) fn dopamine_active(&self) -> bool {
        self.bionic_active(DOPAMINE)
    }

    /// BN's safeguard refuses another dose without spending any power.
    pub(super) fn pump_adrenaline(&mut self) -> Result<()> {
        ensure!(
            !self.native_modifier_active("adrenaline"),
            "adrenaline is already active"
        );
        let mut next = self.clone();
        next.pay_activation(PUMP)?;
        let dose = next.take_dose(Dose {
            id: "adrenaline",
            seconds: 3 * 60,
            intensity: 1,
            part: None,
        })?;
        ensure!(dose == DoseOutcome::Started, "adrenaline dose refused");
        *self = next;
        Ok(())
    }

    /// Switching off leaves the last boost in place to fade over time.
    pub(super) fn stimulate_dopamine(&mut self) {
        let _ = self.add_morale(&MoraleGain {
            kind: "morale_feeling_good",
            subject: MoraleSubject::None,
            bonus: 20,
            max: 20,
            lasts: 30 * 60,
            fades: 20 * 60,
            capped: true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::implants as data,
        character::{CharacterOptions, CharacterProfile},
        world::MOVES_PER_TURN,
        BionicAim, MapSpec, Point, Survivor, Wave,
    };
    use serde_json::json;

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
        w.enable_training(&CharacterProfile::valley(player, 0))?;
        Ok(w)
    }

    fn start() -> Result<World<'static>> {
        let mut w = survivor()?;
        w.enable_starting_surgery(&["bio_power_storage", PUMP, DOPAMINE], 8)?;
        Ok(w)
    }

    fn resume(source: &World<'_>) -> Result<World<'static>> {
        let saved = serde_json::to_value(source.snapshot()?)?;
        let mut w = start()?;
        w.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
        assert_eq!(saved, serde_json::to_value(w.snapshot()?)?);
        Ok(w)
    }

    fn mood(w: &World<'_>) -> i32 {
        w.training()
            .unwrap()
            .morale_sources()
            .into_iter()
            .find(|m| m.kind == "morale_feeling_good")
            .map_or(0, |m| m.points)
    }

    /// Check a profession grant and a lab purchase through the character
    /// preview. Both devices must stay outside older surgical games.
    #[test]
    fn matching_starts_grant_or_offer_stimulants() -> Result<()> {
        let characters = data().character_catalog()?;
        let mut options = CharacterOptions {
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        assert!(!characters
            .available_bionics(data(), &options)
            .contains(&DOPAMINE));
        for id in [PUMP, DOPAMINE] {
            assert!(survivor()?.enable_surgery(&[id], 0, 8).is_err(), "{id}");
        }
        options.profession = "bionic_runner".into();
        let runner = characters.preview(data(), &options, 42)?;
        assert!(runner.implants.iter().any(|id| id == PUMP));

        options.scenario = "lab_chal".into();
        options.profession = "unemployed".into();
        assert!(characters
            .available_bionics(data(), &options)
            .contains(&DOPAMINE));
        options.bionics.push(DOPAMINE.into());
        let patient = characters.preview(data(), &options, 42)?;
        assert!(patient.implants.iter().any(|id| id == DOPAMINE));
        Ok(())
    }

    /// Run the untargeted pump, reload during the rush and check the last
    /// active second. A rejected repeat cannot prolong it or spend power.
    #[test]
    fn pump_costs_five_joules_and_leaves_one_comedown() -> Result<()> {
        let mut w = start()?;
        assert_eq!(w.bionic_use(PUMP), Some(BionicAim::None));
        assert!(w.set_bionic(PUMP, true).is_err());
        let full = w.bionic_power_j();
        w.use_bionic(PUMP, None)?;
        assert_eq!(w.bionic_power_j(), full - 5);
        let rush = w.native_modifiers().find(|m| m.id == "adrenaline").unwrap();
        assert_eq!(
            (rush.remaining_moves, rush.strength, rush.speed),
            (18_000, 2, 20)
        );
        w.advance_time(180 * MOVES_PER_TURN)?;
        let mut w = resume(&w)?;
        assert!(w.native_modifier_active("adrenaline"));
        assert!(w.use_bionic(PUMP, None).is_err());
        assert_eq!(w.bionic_power_j(), full - 5);
        w.advance_time(MOVES_PER_TURN)?;
        assert!(!w.native_modifier_active("adrenaline"));
        let crash = w
            .native_modifiers()
            .find(|m| m.id == "adrenaline_comedown")
            .unwrap();
        assert_eq!((crash.remaining_moves, crash.speed), (6_000, -10));
        w.drain_bionic_power_j(w.bionic_power_j() - 4);
        assert!(w.use_bionic(PUMP, None).is_err());
        assert_eq!(w.bionic_power_j(), 4);
        assert!(!w.native_modifier_active("adrenaline"));
        Ok(())
    }

    /// Reopen before the first tick and at payment time. The final unpaid
    /// second must switch off the CBM before it can grant another boost.
    #[test]
    fn dopamine_refreshes_each_second_and_bills_every_two_hundred() -> Result<()> {
        let mut w = start()?;
        assert_eq!(w.bionic_use(DOPAMINE), None);
        w.drain_bionic_power_j(w.bionic_power_j() - 10_000);
        w.set_bionic(DOPAMINE, true)?;
        assert_eq!(w.bionic_power_j(), 5_000);
        assert_eq!(w.implant_timer(DOPAMINE), Some(200));
        assert_eq!(mood(&w), 0);
        let mut w = resume(&w)?;
        w.advance_time(MOVES_PER_TURN)?;
        assert_eq!(mood(&w), 20);
        w.advance_time(199 * MOVES_PER_TURN)?;
        let mut w = resume(&w)?;
        assert_eq!(w.implant_timer(DOPAMINE), Some(0));
        assert_eq!(w.bionic_power_j(), 5_000);
        w.remove_morale("morale_feeling_good");
        w.advance_time(MOVES_PER_TURN)?;
        assert_eq!(mood(&w), 20);
        assert_eq!(w.implant_timer(DOPAMINE), Some(199));
        assert_eq!(w.bionic_power_j(), 0);
        w.advance_time(199 * MOVES_PER_TURN)?;
        assert!(w.bionic_active(DOPAMINE));
        w.remove_morale("morale_feeling_good");
        w.advance_time(MOVES_PER_TURN)?;
        assert!(!w.bionic_active(DOPAMINE));
        assert_eq!(mood(&w), 0);
        assert!(w.set_bionic(DOPAMINE, true).is_err());
        Ok(())
    }

    /// With no weather tick to split the wait, the last refresh must age
    /// just as it would in single turns. Compare the cap, fade and expiry.
    #[test]
    fn dopamine_fades_the_same_after_long_and_short_waits() -> Result<()> {
        let mut long = start()?;
        long.set_bionic(DOPAMINE, true)?;
        let mut short = long.clone();
        long.advance_time(300 * MOVES_PER_TURN)?;
        for _ in 0..300 {
            short.advance_time(MOVES_PER_TURN)?;
        }
        assert_eq!(long.bionic_power_j(), short.bionic_power_j());
        assert_eq!(long.implant_timer(DOPAMINE), short.implant_timer(DOPAMINE));
        long.set_bionic(DOPAMINE, false)?;
        short.set_bionic(DOPAMINE, false)?;
        for (minutes, points) in [(18, 20..=20), (6, 1..=19), (6, 0..=0)] {
            long.advance_time(minutes * 60 * MOVES_PER_TURN)?;
            short.advance_time(minutes * 60 * MOVES_PER_TURN)?;
            assert_eq!(mood(&long), mood(&short));
            assert!(points.contains(&mood(&long)));
        }
        Ok(())
    }
}
