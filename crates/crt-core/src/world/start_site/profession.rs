//! Apply the profession's permanent perks and initial addiction timers.

use super::World;
use crate::{
    character::Profession,
    world::addiction::{AddictionEntry, Addictions},
};
use anyhow::{ensure, Result};

impl World<'_> {
    /// BN creates profession addictions with one hour of relief. A dose
    /// during play instead uses the drug's timer and a chance of addiction.
    pub fn apply_profession_start(&mut self, job: &Profession) -> Result<()> {
        ensure!(self.elapsed_moves == 0, "profession already in progress");
        let mut state = Addictions::default();
        if !job.addictions.is_empty() {
            ensure!(
                self.addictions_enabled() && self.addictions().is_none(),
                "expected a new survivor with addiction rules"
            );
            for entry in &job.addictions {
                ensure!(
                    entry.intensity > 0 && self.map.catalog().addiction_type(&entry.kind).is_some(),
                    "invalid starting addiction {}",
                    entry.kind
                );
                let addiction = AddictionEntry {
                    kind: entry.kind.clone(),
                    intensity: entry.intensity,
                    sated_secs: 3600,
                    withdrawal_timer_secs: 0,
                };
                ensure!(
                    state
                        .entries
                        .insert(entry.kind.clone(), addiction)
                        .is_none(),
                    "duplicate starting addiction {}",
                    entry.kind
                );
            }
        }
        for perk in &job.perks {
            self.grant_perk(perk)?;
        }
        if !state.entries.is_empty() {
            self.features.addictions = Some(Box::new(state));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::data, character::CharacterCatalog, MapSpec, Point, Survivor, Wave,
    };

    fn survivor() -> World<'static> {
        let spec: MapSpec =
            serde_json::from_str(r#"{"rows":["..."],"fill_ter":"t_floor"}"#).unwrap();
        let mut world = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data())).unwrap();
        world
    }

    /// Load every affected BN profession and wait a second to check that
    /// even the tweaker's intensity above the normal cap survives a reload.
    #[test]
    fn starting_addictions_keep_their_intensity_and_one_hour_clock() {
        let jobs = data().character_catalog().unwrap().professions;
        for (id, kind, intensity) in [
            ("smoker", "nicotine", 10),
            ("detective", "nicotine", 10),
            ("detective_scen", "nicotine", 10),
            ("crackhead", "crack", 20),
            ("homeless", "alcohol", 20),
            ("tweaker", "amphetamine", 30),
            ("pillhead", "opiate", 20),
        ] {
            let mut world = survivor();
            world.apply_profession_start(&jobs[id]).unwrap();
            let mut fresh = world.clone();
            let entry = &world.addictions().unwrap()[kind];
            assert_eq!(entry.intensity, intensity, "{id}");
            assert_eq!(entry.sated_secs, 3600, "{id}");
            assert_eq!(entry.withdrawal_timer_secs, 0);
            assert_eq!(world.addiction_stat_penalties(), [0; 4]);
            world.advance_time(100).unwrap();
            assert_eq!(world.addictions().unwrap()[kind].sated_secs, 3599);
            let saved = world.snapshot().unwrap();
            fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
            assert_eq!(fresh.addictions(), world.addictions());
            if id == "tweaker" {
                let error = survivor()
                    .restore_snapshot(&saved, |_| unreachable!())
                    .unwrap_err();
                assert!(format!("{error:#}").contains("invalid addiction intensity 30"));
                fresh.advance_time(3599 * 100).unwrap();
                assert_eq!(fresh.addiction_stat_penalties(), [-1, 0, 0, -1]);
            }
        }
    }

    /// The reading benefit must come from both game master professions.
    /// Compare a hard book with the same book read by an ordinary survivor.
    #[test]
    fn starting_perks_remove_the_game_masters_reading_penalty() {
        let jobs = data().character_catalog().unwrap().professions;
        let mut ordinary = survivor();
        ordinary
            .apply_profession_start(&jobs["unemployed"])
            .unwrap();
        assert!(ordinary.perks().next().is_none());
        assert!(ordinary.addictions().is_none());
        assert!(ordinary.reading_minute(14) > ordinary.reading_minute(8));
        for id in ["game_master", "bionic_game_master"] {
            let mut world = survivor();
            world.apply_profession_start(&jobs[id]).unwrap();
            assert!(world.has_perk("PROF_DICEMASTER"));
            assert_eq!(world.reading_minute(14), ordinary.reading_minute(8));
            let mut fresh = world.clone();
            world.advance_time(100).unwrap();
            fresh
                .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
            assert!(fresh.has_perk("PROF_DICEMASTER"));
        }
    }

    /// A child profession can add and remove entries by id. Verify the
    /// resulting lists on a grandchild so inherited edits happen only once.
    #[test]
    fn profession_inherits_perks_and_addictions_by_id() {
        let catalog = CharacterCatalog::from_json(
            r#"[
            {"type":"profession","id":"parent","name":"Parent","points":0,
             "perks":"old","addictions":{"type":"opiate","intensity":10}},
            {"type":"profession","id":"child","copy-from":"parent",
             "extend":{"perks":["new"],"addictions":{"type":"crack","intensity":20}},
             "delete":{"perks":"old","addictions":["opiate"]}},
            {"type":"profession","id":"grandchild","copy-from":"child"}
        ]"#,
        )
        .unwrap();
        let job = &catalog.professions["grandchild"];
        assert_eq!(job.perks.len(), 1);
        assert!(job.perks.contains("new"));
        assert_eq!(job.addictions.len(), 1);
        assert_eq!(job.addictions[0].kind, "crack");
        assert_eq!(job.addictions[0].intensity, 20);
    }
}
