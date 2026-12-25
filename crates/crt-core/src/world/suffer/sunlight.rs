//! Sunlight irritation and burns for `ALBINO` and `SUNBURN`.
//! BN: `Character::suffer_in_sunlight` and `Character::suffer_from_sunburn`.

use super::Suffering;
use crate::world::{gates, EnvironmentalHarm, World};
use crate::{random::Random, BodyPart};

pub(super) const SUNLIGHT: Suffering = Suffering {
    name: "sunlight_traits",
    wave: gates::SM_TRAIT_SYMPTOMS,
    applies: |w| (w.has_mutation("ALBINO") || w.has_mutation("SUNBURN")) && !w.sheltered(w.player),
    act: |w, second, rolls| {
        if w.in_daylight_sun(second) {
            w.suffer_sunlight(rolls);
        }
    },
};

impl World<'_> {
    fn in_daylight_sun(&self, second: u64) -> bool {
        let Some(weather) = self.weather() else {
            return false;
        };
        let night = self
            .environment
            .as_ref()
            .is_some_and(|e| e.calendar.at(second * 100).is_night);
        !night
            && !matches!(
                weather.id.as_str(),
                "cloudy" | "rain_storm" | "thunder" | "lightning"
            )
    }

    fn wears_eye_sun_shield(&self) -> bool {
        self.wears("SUN_GLASSES") || self.wears("BLIND")
    }

    fn part_sun_exposure(&self, part: BodyPart) -> f32 {
        let mut exposure = 1.0_f32;
        for id in self.worn_armor_ids() {
            let Some(item) = self.instance(id) else {
                continue;
            };
            let Some(stats) = self.armor_stats(item.kind) else {
                continue;
            };
            if stats.covers_on(part, self.shield_side()) {
                exposure *= 1.0 - f32::from(stats.coverage_on(part)) / 100.0;
            }
        }
        exposure
    }

    fn suffer_sunlight(&mut self, mut rolls: Random) {
        let sunburn = self.has_mutation("SUNBURN");
        let denom = if sunburn { 20 } else { 60 };
        if rolls.below(denom) != 0 {
            return;
        }
        // Sunglasses keep the sun off the eyes.
        if !self.wears_eye_sun_shield() && rolls.below(60) == 0 && !self.has_mutation("NOPAIN") {
            self.spell_pain(-1);
        }
        // Umbrellas (`RAIN_PROTECT`) keep the sun off the skin.
        if self.weapon().is_some_and(|item| {
            self.item_definition(item)
                .is_some_and(|d| d.flags.contains("RAIN_PROTECT"))
        }) {
            return;
        }
        let exposed: Vec<BodyPart> = BodyPart::ALL
            .into_iter()
            .filter(|&part| self.part_sun_exposure(part) > 0.01)
            .collect();
        if exposed.is_empty() {
            return;
        }
        if let Some(n) = &mut self.needs {
            n.sleeping = false;
        }
        if sunburn {
            if !self.has_mutation("NOPAIN") {
                self.spell_pain(-1);
            }
            for part in exposed {
                if self.hp > 0 && rolls.below(10) == 0 {
                    self.take_harm(part, EnvironmentalHarm::Heat, 1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Survivor};
    use serde_json::json;

    /// What: `spell_pain` is a no-op when injuries are disabled and `NOPAIN`
    /// prevents sunlight `spell_pain` ticks. Why: `SUNLIGHT`, `ASTHMA`, and
    /// `SYMPTOMS` panicked via `self.injuries.as_mut().expect(...)` without
    /// injuries, and BN suppresses trait pain under `NOPAIN`. How: invoke
    /// `spell_pain` without injuries, then run `suffer_sunlight` over the same
    /// seeds with `SUNBURN` alone versus `SUNBURN` + `NOPAIN`.
    #[test]
    fn spell_pain_without_injuries_does_not_panic_and_nopain_blocks_sunlight() {
        let data = Catalog::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...","...","..."],"fill_ter":"t_dirt"}))
                .unwrap();
        let run = |traits: &[&str]| {
            let mut w =
                World::new(spec.build(&data).unwrap(), crate::Point { x: 1, y: 1 }).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_mutations(traits).unwrap();
            w.spell_pain(-2);
            w.enable_injuries().unwrap();
            w.enable_environment(crate::Calendar::new(0, 12, 14).unwrap(), 42)
                .unwrap();
            for seed in 0..400u64 {
                w.suffer_sunlight(Random(seed));
            }
            assert_eq!(w.environmental_harm(), Some(EnvironmentalHarm::Heat));
            w.injuries.as_ref().unwrap().pain()
        };
        let without_nopain = run(&["SUNBURN"]);
        let with_nopain = run(&["SUNBURN", "NOPAIN"]);
        assert!(without_nopain > with_nopain);
    }
}
