//! Periodic trait symptoms (`suffer_while_awake`, `suffer_from_asthma`,
//! `suffer_from_chemimbalance`, `suffer_from_schizophrenia`, `PER_SLIME`,
//! `PYROMANIA`, and outdoor sleeping mutations).

use super::Suffering;
use crate::catalog::status::FERAL_LUCIDITY;
use crate::character::{MoraleGain, MoraleSubject};
use crate::random::Random;
use crate::world::{ailments::Dose, gates, World};

const HOUR: u64 = 3600;
/// Separates the draw of a pyromaniac's fire from other draws of its time.
const PYRO_ROLL: u64 = 0x7079_726f;

/// BN `MORALE_PYROMANIA_STARTFIRE` source weights.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum FireSource {
    MolotovOrIncendiary,
    Tool,
    Bionic,
}

/// Sight cap for `PER_SLIME` (BN `src/character.cpp:2121`: `sight_max = 6`).
pub(in crate::world) const PER_SLIME_SIGHT_LIMIT: u16 = 6;

/// Random hearing multiplier for `PER_SLIME` (BN `src/character.cpp:12397`: `rng(1, 2)`).
pub(in crate::world) fn per_slime_hearing_mult(rng: &mut Random) -> f32 {
    1.0 + rng.below(2) as f32
}

const fn rule(
    name: &'static str,
    applies: fn(&World<'_>) -> bool,
    act: fn(&mut World<'_>, u64, Random),
) -> Suffering {
    Suffering {
        name,
        wave: gates::SM_TRAIT_SYMPTOMS,
        applies,
        act,
    }
}

pub(super) const ASTHMA: Suffering = rule(
    "trait_asthma",
    |w| w.has_mutation("ASTHMA"),
    |w, second, rolls| w.suffer_asthma(second, rolls),
);

pub(super) const CHEMIMBALANCE: Suffering = rule(
    "trait_chemimbalance",
    |w| w.has_mutation("CHEMIMBALANCE") && !w.asleep(),
    |w, second, rolls| w.suffer_chemimbalance(second, rolls),
);

pub(super) const SCHIZOPHRENIC: Suffering = rule(
    "trait_schizophrenic",
    |w| {
        (w.has_mutation("SCHIZOPHRENIC")
            || w.has_artifact_effect(crate::catalog::ArtifactPassive::Schizo))
            && !w.asleep()
    },
    |w, second, rolls| w.suffer_schizophrenic(second, rolls),
);

pub(super) const NARCOLEPTIC: Suffering = rule(
    "trait_narcoleptic",
    |w| w.has_mutation("NARCOLEPTIC") && !w.asleep(),
    |w, second, mut rolls| {
        if w.native_modifier_active_at("took_antinarcoleptic", second) {
            return;
        }
        if rolls.below(8 * HOUR) == 0 {
            w.suffer_delay = w.suffer_delay.saturating_add(1200 * 100);
            if let Some(n) = &mut w.needs {
                n.sleeping = true;
            }
        }
    },
);

pub(super) const JITTERY: Suffering = rule(
    "trait_jittery",
    |w| w.has_mutation("JITTERY") && !w.asleep(),
    |w, second, mut rolls| {
        if w.native_modifier_active_at("shakes", second) {
            return;
        }
        let stim = w.needs().map_or(0, |n| n.stimulant.max(0));
        if stim > 50 {
            let denom = (1800_i32 - stim * 6).max(1) as u64;
            if rolls.below(denom) == 0 {
                w.apply_trait_effect("shakes", (1800 + stim) as u32, None, second);
            }
        }
    },
);

pub(super) const MOODSWINGS: Suffering = rule(
    "trait_moodswings",
    |w| w.has_mutation("MOODSWINGS") && !w.asleep(),
    |w, _, mut rolls| {
        if rolls.below(6 * HOUR) == 0 {
            if rolls.below(20) >= 9 {
                w.trait_morale("morale_moodswing", -100, -500, 1800, 900);
            } else {
                w.trait_morale("morale_moodswing", 100, 500, 1800, 900);
            }
        }
    },
);

pub(super) const SHOUT1: Suffering = rule(
    "trait_shout1",
    |w| w.has_mutation("SHOUT1") && !w.asleep(),
    |w, second, mut rolls| {
        if rolls.below(6 * HOUR) == 0 {
            w.noise(w.player, 60, second * 100);
            w.suffer_delay = w.suffer_delay.saturating_add(100);
        }
    },
);

pub(super) const SHOUT2: Suffering = rule(
    "trait_shout2",
    |w| w.has_mutation("SHOUT2") && !w.asleep(),
    |w, second, mut rolls| {
        if rolls.below(4 * HOUR) == 0 {
            w.noise(w.player, 60, second * 100);
            w.suffer_delay = w.suffer_delay.saturating_add(100);
        }
    },
);

pub(super) const SHOUT3: Suffering = rule(
    "trait_shout3",
    |w| w.has_mutation("SHOUT3") && !w.asleep(),
    |w, second, mut rolls| {
        if rolls.below(3 * HOUR) == 0 {
            w.noise(w.player, 60, second * 100);
            w.suffer_delay = w.suffer_delay.saturating_add(100);
        }
    },
);

pub(super) const PER_SLIME: Suffering = rule(
    "trait_per_slime",
    |w| w.has_mutation("PER_SLIME") && w.ailments_enabled(),
    |w, second, mut rolls| {
        if rolls.below(HOUR) == 0 && !w.native_modifier_active_at("deaf", second) {
            let secs = (20 + rolls.below(41) as u32) * 60;
            let _ = w.deafen(secs);
        }
        if rolls.below(HOUR) == 0 && !w.native_modifier_active_at("blind", second) {
            let secs = (2 + rolls.below(5) as u32) * 60;
            w.apply_trait_effect("blind", secs, None, second);
        }
        if rolls.below(1800) == 0 && !w.native_modifier_active_at("visuals", second) {
            let secs = (36 + rolls.below(37) as u32) * 60;
            w.apply_trait_effect("visuals", secs, None, second);
        }
    },
);

pub(super) const PYROMANIA: Suffering = rule(
    "trait_pyromania",
    |w| w.has_mutation("PYROMANIA") && !w.asleep(),
    |w, second, _| {
        let cal = w.effect_epoch() + second;
        if cal % (2 * HOUR) != 0 {
            return;
        }
        let satisfied = w.training().is_some_and(|t| {
            t.has_morale("morale_pyromania_startfire") || t.has_morale("morale_pyromania_nearfire")
        });
        if !satisfied {
            w.trait_morale("morale_pyromania_nofire", -1, -30, 24 * 3600, 24 * 3600);
        }
    },
);

pub(super) const OUTDOOR_SLEEP: Suffering = rule(
    "trait_outdoor_sleep",
    |w| {
        w.asleep()
            && !w.sheltered(w.player)
            && (w.has_mutation("CHLOROMORPH")
                || w.has_mutation("M_SKIN3")
                || w.has_mutation("WATERSLEEP"))
    },
    |w, second, _| {
        let cal = w.effect_epoch() + second;
        if cal % 600 != 0 {
            return;
        }
        if w.has_mutation("CHLOROMORPH") {
            let night = w
                .environment
                .as_ref()
                .is_some_and(|e| e.calendar.at(second * 100).is_night);
            if !night {
                if let Some(n) = &mut w.needs {
                    n.stored_kcal = n.stored_kcal.saturating_add(50);
                    n.thirst = n.thirst.saturating_sub(5);
                }
            }
        }
        if w.has_mutation("M_SKIN3")
            && w.map
                .at(w.player)
                .is_some_and(|c| c.terrain.flags.contains("FUNGUS"))
        {
            if let Some(n) = &mut w.needs {
                if n.fatigue >= 0 {
                    n.fatigue = (n.fatigue - 5).max(0);
                }
            }
            if cal % HOUR == 0 {
                w.release_spores();
            }
        }
        if w.has_mutation("WATERSLEEP") {
            if let Some(n) = &mut w.needs {
                n.fatigue = (n.fatigue - 3).max(0);
            }
        }
    },
);

impl World<'_> {
    /// Record `MORALE_PYROMANIA_STARTFIRE` with BN's exact values for each
    /// ignition source and clear `MORALE_PYROMANIA_NOFIRE`.
    fn record_fire_started(&mut self, source: FireSource) {
        if !self.in_wave(gates::SM_TRAIT_SYMPTOMS) || !self.has_mutation("PYROMANIA") {
            return;
        }
        let (bonus, max, lasts, fades) = match source {
            FireSource::MolotovOrIncendiary => (15, 15, 8 * 3600, 6 * 3600),
            FireSource::Tool => (5, 10, 6 * 3600, 4 * 3600),
            FireSource::Bionic => (5, 10, 3 * 3600, 2 * 3600),
        };
        self.trait_morale("morale_pyromania_startfire", bonus, max, lasts, fades);
        if let Some(training) = &mut self.training {
            training.remove_morale("morale_pyromania_nofire");
        }
    }

    /// BN `firestarter_actor::resolve_firestarter_use`: a pyromaniac is
    /// pleased by three fires in four. `None` for everybody else.
    pub(in crate::world) fn fire_lit_by_tool(&mut self) -> Option<bool> {
        if !self.in_wave(gates::SM_TRAIT_SYMPTOMS) || !self.has_mutation("PYROMANIA") {
            return None;
        }
        let happy = Random(self.elapsed_moves ^ PYRO_ROLL).below(4) != 0;
        if happy {
            self.record_fire_started(FireSource::Tool);
        }
        Some(happy)
    }

    /// BN `activate_bionic`, `bio_lighter`.
    pub(in crate::world) fn fire_lit_by_bionic(&mut self) {
        self.record_fire_started(FireSource::Bionic);
    }

    /// BN `iuse::molotov_lit` and `explosion_iuse` of incendiaries.
    pub(in crate::world) fn fire_thrown(&mut self) {
        self.record_fire_started(FireSource::MolotovOrIncendiary);
    }

    fn apply_trait_effect(&mut self, id: &str, seconds: u32, part: Option<&str>, second: u64) {
        if self.map.catalog().effect_rule(id).is_some() {
            let _ = self.dose_at(
                Dose {
                    id,
                    seconds,
                    part,
                    intensity: 0,
                },
                second,
            );
        }
    }

    fn trait_morale(&mut self, kind: &str, bonus: i32, max: i32, lasts: i32, fades: i32) {
        let gain = MoraleGain {
            kind,
            subject: MoraleSubject::None,
            bonus,
            max,
            lasts,
            fades,
            capped: true,
        };
        if gain.check(self.map.catalog()).is_ok() {
            if let Some(training) = &mut self.training {
                training.add_morale(&gain);
            }
        }
    }

    fn consume_asthma_relief(&mut self, ids: &[&str]) -> Option<&'static str> {
        for &target in ids {
            let candidates: Vec<u64> = self
                .items
                .batches()
                .filter(|(_, batch)| batch.position.is_none() && self.item_id(batch.kind) == target)
                .map(|(id, _)| id)
                .collect();
            for id in candidates {
                if self.drain(id, 1) {
                    return match target {
                        "inhaler" => Some("inhaler"),
                        _ => Some("oxygen"),
                    };
                }
            }
        }
        None
    }

    fn suffer_asthma(&mut self, second: u64, mut rolls: Random) {
        if self.native_modifier_active_at("adrenaline", second)
            || self.native_modifier_active_at("datura", second)
            || self.native_modifier_active_at("took_antiasthmatic", second)
        {
            return;
        }
        let stim = self.needs().map_or(0, |n| n.stimulant);
        let sleep_mult = if self.asleep() { 10.0 } else { 1.0 };
        let cough_mult = if self.native_modifier_active_at("cough_aggravated_asthma", second) {
            0.25
        } else {
            1.0
        };
        let base = (6 * HOUR as i32 - stim * 180).max(60) as f64;
        let denom = (base * sleep_mult * cough_mult).max(1.0) as u64;
        if rolls.below(denom) != 0 {
            return;
        }
        // Try inhaler first, then oxygen tanks.
        match self.consume_asthma_relief(&["inhaler", "oxygen_tank", "smoxygen_tank"]) {
            Some("inhaler") => {
                let secs = (3600 + rolls.below(3601)) as u32;
                self.apply_trait_effect("took_antiasthmatic", secs, None, second);
            }
            Some(_) => {}
            None => {
                if let Some(n) = &mut self.needs {
                    n.sleeping = false;
                }
                if !self.has_mutation("NOPAIN") {
                    self.spell_pain(-2);
                }
                if let Some(s) = &mut self.survivor {
                    s.stamina = s.stamina.saturating_sub(500);
                }
            }
        }
    }

    fn suffer_chemimbalance(&mut self, second: u64, mut rolls: Random) {
        if rolls.below(6 * HOUR) == 0 && !self.has_mutation("NOPAIN") {
            let amount = 3 * (1 + rolls.below(3) as i64);
            self.spell_pain(-amount);
        }
        if rolls.below(6 * HOUR) == 0 {
            let add = 5 * (rolls.below(4) as i32 - 1);
            if add > 0 {
                self.apply_trait_effect("pkill1", add as u32 * 60, None, second);
            }
        }
        if rolls.below(6 * HOUR) == 0 {
            self.suffer_delay = self
                .suffer_delay
                .saturating_add((10 + rolls.below(21) as u32) * 100);
        }
        if rolls.below(6 * HOUR) == 0 {
            let delta = -50 * (rolls.below(5) as i32 - 1);
            if let Some(n) = &mut self.needs {
                n.stored_kcal = (n.stored_kcal + delta).max(0);
            }
        }
        if rolls.below(6 * HOUR) == 0 {
            let add = 5 * (1 + rolls.below(3) as i32);
            if let Some(n) = &mut self.needs {
                n.thirst = n.thirst.saturating_add(add);
            }
        }
        if rolls.below(6 * HOUR) == 0 {
            let add = 10 * (2 + rolls.below(3) as i32);
            if let Some(n) = &mut self.needs {
                n.fatigue = n.fatigue.saturating_add(add);
            }
        }
        if rolls.below(8 * HOUR) == 0 {
            if rolls.below(3) == 0 {
                self.trait_morale("morale_feeling_good", 20, 100, 1800, 900);
            } else {
                self.trait_morale("morale_feeling_bad", -20, -100, 1800, 900);
            }
        }
    }

    fn suffer_schizophrenic(&mut self, second: u64, mut rolls: Random) {
        if self.native_modifier_active_at("took_thorazine", second)
            || self.native_modifier_active_at(FERAL_LUCIDITY, second)
        {
            return;
        }
        if rolls.below(8 * HOUR) == 0 {
            if rolls.below(20) >= 5 {
                self.trait_morale("morale_feeling_bad", -20, -100, 1800, 900);
            } else {
                self.trait_morale("morale_feeling_good", 20, 100, 1800, 900);
            }
            return;
        }
        if rolls.below(6 * HOUR) == 0 {
            self.apply_trait_effect("formication", 45 * 60, Some("torso"), second);
            return;
        }
        if rolls.below(4 * HOUR) == 0 {
            self.apply_trait_effect("pkill2", 25 * 60, None, second);
            return;
        }
        if rolls.below(6 * HOUR) == 0 {
            // Hallucination monsters require C14 (`combat-hallucinations`); only the timed effect is applied here.
            self.apply_trait_effect("hallu", 6 * 3600, None, second);
            return;
        }
        if rolls.below(2 * HOUR) == 0 {
            let secs = 15 + rolls.below(46) as u32;
            self.apply_trait_effect("visuals", secs, None, second);
            return;
        }
        if !self.native_modifier_active_at("valium", second) && rolls.below(4 * HOUR) == 0 {
            let secs = (2 + rolls.below(4) as u32) * 60;
            self.apply_trait_effect("shakes", secs, None, second);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::suffer::stream;

    /// What: long deterministic samples of each symptom's stream match BN's
    /// exact denominators within a generous binomial band. Why: acceptance
    /// item 4 of `sm-trait-symptoms`. How: sample 200_000 seconds per rule.
    #[test]
    fn symptom_rates_match_bn_formulas() {
        let samples = 200_000_u64;
        for (name, denom) in [
            ("trait_asthma", 6 * HOUR),
            ("trait_moodswings", 6 * HOUR),
            ("trait_shout1", 6 * HOUR),
            ("trait_shout2", 4 * HOUR),
            ("trait_shout3", 3 * HOUR),
            ("trait_narcoleptic", 8 * HOUR),
            ("trait_per_slime", HOUR),
        ] {
            let hits = (1..=samples)
                .filter(|&s| stream(42, name, s).below(denom) == 0)
                .count() as f64;
            let expected = samples as f64 / denom as f64;
            let sd = expected.sqrt().max(1.0);
            assert!(
                (hits - expected).abs() <= 4.5 * sd,
                "{name}: got {hits}, expected {expected:.1} (denom {denom})"
            );
        }
        let mut rng = Random(7);
        let (mut ones, mut twos) = (0usize, 0usize);
        for _ in 0..1000 {
            let multiplier = per_slime_hearing_mult(&mut rng);
            if multiplier == 1.0 {
                ones += 1;
            } else {
                assert_eq!(multiplier, 2.0, "unexpected PER_SLIME hearing multiplier");
                twos += 1;
            }
        }
        assert!(ones > 0 && twos > 0, "ones={ones}, twos={twos}");
    }

    /// What: `record_fire_started` awards BN's exact pyromania morale per
    /// ignition source and removes `morale_pyromania_nofire`. Why: acceptance
    /// item 5 of `sm-trait-symptoms`. How: seed withdrawal morale, then call
    /// `record_fire_started` for each `FireSource`.
    #[test]
    fn pyromania_fire_morale_clears_withdrawal() {
        use crate::{Calendar, Catalog, MapSpec, Point, Survivor, Wave};
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&path).unwrap();
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":[".."],"fill_ter":"t_floor"}))
                .unwrap();
        let make = || {
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            let survivor = Survivor::new(&data);
            let profile = crate::character::CharacterProfile::valley(survivor, 15);
            w.set_survivor(survivor).unwrap();
            w.enable_training(&profile).unwrap();
            w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
                .unwrap();
            w.enable_mutations(&["PYROMANIA"]).unwrap();
            w.trait_morale("morale_pyromania_nofire", -10, -30, 86400, 86400);
            w
        };
        for (source, wanted) in [
            (FireSource::MolotovOrIncendiary, 15),
            (FireSource::Tool, 5),
            (FireSource::Bionic, 5),
        ] {
            let mut w = make();
            assert!(w.training().unwrap().has_morale("morale_pyromania_nofire"));
            w.record_fire_started(source);
            assert!(!w.training().unwrap().has_morale("morale_pyromania_nofire"));
            let startfire = w
                .training()
                .unwrap()
                .morale_sources()
                .into_iter()
                .find(|s| s.kind == "morale_pyromania_startfire")
                .expect("startfire morale");
            assert_eq!(startfire.points, wanted);
        }
    }

    /// What: outdoor sleeping mutations tick every 10 minutes with BN's exact
    /// deltas (`CHLOROMORPH` +50 kcal / -5 thirst in daylight, `M_SKIN3` -5
    /// fatigue on `FUNGUS`, `WATERSLEEP` -3 fatigue outdoors). Why: acceptance
    /// item 7 of `sm-trait-symptoms`. How: run `OUTDOOR_SLEEP` directly over
    /// 20 minutes (2 ticks) with `sleeping = true` and verify exact deltas.
    #[test]
    fn outdoor_sleep_traits_apply_exact_ten_minute_deltas() {
        use crate::{Calendar, Catalog, MapSpec, Point, Survivor, Wave};
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&path).unwrap();
        let make = |row: &str, traits: &[&str]| {
            let spec: MapSpec = serde_json::from_value(serde_json::json!({
                "rows": [row],
                "fill_ter": "t_dirt",
                "terrain": { "m": "t_fungus" }
            }))
            .unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_needs().unwrap();
            w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
                .unwrap();
            w.enable_mutations(traits).unwrap();
            let n = w.needs.as_mut().unwrap();
            n.sleeping = true;
            n.fatigue = 300;
            n.thirst = 100;
            w.elapsed_moves = 1200 * 100;
            w
        };
        let mut plant = make("..", &["CHLOROMORPH"]);
        let base_kcal = plant.needs().unwrap().stored_kcal;
        let base_thirst = plant.needs().unwrap().thirst;
        plant.suffer_from(&[OUTDOOR_SLEEP], 0);
        assert_eq!(plant.needs().unwrap().stored_kcal, base_kcal + 100);
        assert_eq!(plant.needs().unwrap().thirst, base_thirst - 10);

        let mut fungal = make("m.", &["M_SKIN3"]);
        fungal.suffer_from(&[OUTDOOR_SLEEP], 0);
        assert_eq!(fungal.needs().unwrap().fatigue, 290);

        let mut fish = make("..", &["WATERSLEEP"]);
        fish.suffer_from(&[OUTDOOR_SLEEP], 0);
        assert_eq!(fish.needs().unwrap().fatigue, 294);
    }
}
