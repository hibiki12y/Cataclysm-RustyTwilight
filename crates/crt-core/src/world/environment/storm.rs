//! Snow that soaks, thunder and the flash of lightning.
//!
//! Every roll comes from the seed and the second it belongs to, like the
//! forecast itself. One long wait and many short ones therefore meet the same
//! storm, and a save needs neither a random stream nor the state of the sky.

use super::{ensure, Environment, Result, World, SECOND};
use crate::{random::Random, ThermalPart};
use serde::{Deserialize, Serialize};

/// The rule wave that brought storms.
const WAVE: u16 = 1;

/// The sky in a flash, before clouds: BN's default daylight.
const GLOW: f32 = 100.;

// One stream for each effect, so that a deaf or sheltered survivor does not
// move the next flash.
const SNOW: u64 = 0x7374_6f72_6d5f_736e;
const THUNDER: u64 = 0x7374_6f72_6d5f_7468;
const LIGHTNING: u64 = 0x7374_6f72_6d5f_6c69;

/// The last thunder and the last lightning that the survivor noticed, each
/// as its second of play. A front end tells which belong to the last action.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StormReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thunder: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightning: Option<u64>,
}

fn stream(seed: u64, effect: u64, second: u64) -> Random {
    Random(seed ^ effect ^ second)
}

fn one_in(rng: &mut Random, n: i32) -> bool {
    n <= 1 || rng.below(n as u64) == 0
}

fn strikes(seed: u64, second: u64, chance: Option<i32>) -> bool {
    chance.is_some_and(|n| one_in(&mut stream(seed, LIGHTNING, second), n))
}

impl World<'_> {
    pub(super) fn storms_enabled(&self) -> bool {
        self.in_wave(WAVE)
    }

    /// The latest thunder and lightning, if there were any.
    pub fn storm_report(&self) -> Option<StormReport> {
        self.environment.as_ref()?.storm
    }

    /// No weather reaches a survivor below ground or under water.
    fn under_sky(&self) -> bool {
        self.elevation() >= 0 && self.oxygen().is_none()
    }

    /// The light of a flash over the whole sky, for one turn.
    pub(in crate::world) fn lightning_glow(&self) -> Option<f32> {
        let e = self.environment.as_ref()?;
        (e.flash && self.under_sky()).then_some(GLOW)
    }

    fn lightning_at(&self, e: &Environment, second: u64) -> bool {
        let mut sky = self.map.catalog().storm_sky(e.calendar, e.seed);
        second > 0 && strikes(e.seed, second, sky.at(second * SECOND).lightning)
    }

    pub(super) fn update_lightning(&mut self) {
        let Some(e) = self.environment.as_ref().filter(|_| self.storms_enabled()) else {
            return;
        };
        let flash = self.lightning_at(e, self.elapsed_moves / SECOND);
        self.environment.as_mut().expect("enabled").flash = flash;
    }

    /// Stop a wait where a flash begins or ends, so that it shows the
    /// survivor and the monsters what a turn-by-turn wait would.
    pub(super) fn until_lightning(&self, moves: u32) -> u32 {
        let Some(e) = &self.environment else {
            return moves;
        };
        if !self.storms_enabled() || !self.under_sky() {
            return moves;
        }
        let now = self.elapsed_moves;
        let end = now + u64::from(moves);
        let mut sky = self.map.catalog().storm_sky(e.calendar, e.seed);
        (now / SECOND + 1..end.div_ceil(SECOND))
            .find(|&s| strikes(e.seed, s, sky.at(s * SECOND).lightning) != e.flash)
            .map_or(moves, |s| (s * SECOND - now) as u32)
    }

    /// Apply the storm to every second after `from`, up to and including `to`.
    pub(super) fn storm_turns(&mut self, from: u64, to: u64) {
        if !self.storms_enabled() || !self.under_sky() {
            return;
        }
        let e = self.environment.as_ref().expect("enabled");
        let seed = e.seed;
        let mut sky = self.map.catalog().storm_sky(e.calendar, seed);
        let mut news = e.storm.unwrap_or_default();
        let awake = !self.needs.as_ref().is_some_and(|n| n.sleeping);
        let hears = awake && !self.is_deaf();
        for second in from + 1..=to {
            let effects = sky.at(second * SECOND);
            if let Some(n) = effects.thunder.filter(|_| hears) {
                if one_in(&mut stream(seed, THUNDER, second), n) {
                    news.thunder = Some(second);
                }
            }
            if awake && strikes(seed, second, effects.lightning) {
                news.lightning = Some(second);
            }
            // BN corrects its soaking rate to one roll in six turns.
            if let Some(amount) = effects.wet.filter(|_| second % 6 == 0) {
                self.snow_on(amount, &mut stream(seed, SNOW, second));
            }
        }
        if news != StormReport::default() {
            self.environment.as_mut().expect("enabled").storm = Some(news);
        }
    }

    pub(in crate::world) fn wears(&self, flag: &str) -> bool {
        self.worn_armor_ids()
            .filter_map(|id| self.instance(id))
            .any(|it| self.item_has_flag(it.kind, flag))
    }

    fn item_has_flag(&self, item: crate::Item, flag: &str) -> bool {
        self.item_definition(item)
            .is_some_and(|def| def.flags.contains(flag))
    }

    /// BN `is_deaf` without the deaf effect and the skin of a fungal sleeper.
    pub(in crate::world) fn deafened_by_gear(&self) -> bool {
        self.has_mutation("DEAF")
            || self.wears("DEAF")
            || self.bionic_active("bio_earplugs") && !self.bionic_active("bio_ears")
    }

    /// BN `is_deaf`. Before the sleep and senses rules only gear counted here.
    pub(in crate::world) fn deafened(&self) -> bool {
        self.deafened_by_gear()
            || (self.sleep_rules() || self.keen_senses())
                && self.deafness().is_some_and(|d| d.total())
            || self.sleep_rules()
                && self.has_mutation("M_SKIN3")
                && self.in_sleep_state()
                && self.on_fungus()
    }
    /// One chance to get wet in falling snow. Warm clothes slow it down.
    fn snow_on(&mut self, amount: i32, rng: &mut Random) {
        let umbrella = self
            .weapon()
            .is_some_and(|item| self.item_has_flag(item, "RAIN_PROTECT"));
        if amount < 1
            || self.sheltered(self.player)
            || self.under_vehicle_cover()
            || umbrella
            || self.has_mutation("FEATHERS")
            || self.mutation_powered("SHELL2")
            // Rain gear leaks now and then, before its seams are even tested.
            || self.wears("RAINPROOF") && !one_in(rng, 50)
        {
            return;
        }
        let layers = self.thermal_clothing();
        let whole = self.whole_body_clothing();
        let warmth = layers.as_ref().map_or(whole.warmth, |l| {
            (l[ThermalPart::Torso as usize].warmth * 4 + l[ThermalPart::Head as usize].warmth) / 5
        });
        // Clothes that cool can push the bound below zero. Then snow always wets.
        let bound = (100 - amount.min(100) + warmth).max(0) as u64;
        if rng.below(bound + 1) > 10 {
            return;
        }
        let level = (amount.min(50) * 2) as u8;
        let exposure = &mut self.environment.as_mut().expect("enabled").exposure;
        let Some((parts, layers)) = exposure.parts.as_mut().zip(layers) else {
            if !whole.waterproof {
                exposure.wetness = exposure.wetness.max(level);
            }
            return;
        };
        // Snow reaches the legs only below a coat that is already soaked.
        let legs = parts[ThermalPart::Torso as usize].wetness >= 50;
        for (part, clothes) in parts.iter_mut().zip(layers) {
            use ThermalPart::{ArmL, ArmR, Head, LegL, LegR, Torso};
            let reached = match part.part {
                Torso | Head | ArmL | ArmR => true,
                LegL | LegR => legs,
                _ => false,
            };
            if reached && !clothes.waterproof {
                part.wetness = part.wetness.max(level);
            }
        }
        exposure.summarize_temperature();
    }

    /// A saved report must name seconds that really had thunder or lightning.
    pub(super) fn check_storm(&self, saved: &Environment) -> Result<()> {
        let Some(report) = saved.storm else {
            return Ok(());
        };
        let e = self.environment.as_ref().expect("enabled");
        let played = |second: u64| (1..=self.elapsed_moves / SECOND).contains(&second);
        let thunder = report.thunder.map_or(true, |s| {
            let mut sky = self.map.catalog().storm_sky(e.calendar, e.seed);
            played(s)
                && sky
                    .at(s * SECOND)
                    .thunder
                    .is_some_and(|n| one_in(&mut stream(e.seed, THUNDER, s), n))
        });
        let lightning = report
            .lightning
            .map_or(true, |s| played(s) && self.lightning_at(e, s));
        ensure!(
            self.storms_enabled() && report != StormReport::default() && thunder && lightning,
            "invalid storm report"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Point, Survivor};
    use serde_json::json;

    fn storm() -> Catalog {
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"base_weather","id":"default","weather_types":["storm"]},
                {"type":"weather_type","id":"storm","precip":"none","effects":[
                    {"name":"wet","intensity":40},{"name":"thunder","intensity":2},{"name":"lightning","intensity":2}]}
            ])
            .to_string(),
        )
        .unwrap()
    }

    fn field(data: &Catalog) -> World<'_> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_dirt"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_needs().unwrap();
        let midnight = Calendar::new(0, 0, 14).unwrap();
        w.enable_environment(midnight, 7).unwrap();
        w.enable_senses(midnight).unwrap();
        w
    }

    /// A sleeper gets wet but notices neither thunder nor flash. The flash
    /// itself still lights the night for the monsters around the bed.
    #[test]
    fn a_sleeper_does_not_notice_the_storm() {
        let data = storm();
        let mut w = field(&data);
        w.needs.as_mut().unwrap().sleeping = true;
        let mut bright = 0;
        for _ in 0..60 {
            w.advance_time(100).unwrap();
            w.needs.as_mut().unwrap().sleeping = true;
            assert_eq!(w.storm_report(), None);
            bright += u32::from(w.ambient_light() == 100);
        }
        assert!((15..45).contains(&bright), "{bright}");
        assert!(w.exposure().unwrap().wetness > 0);
    }

    /// BN runs no weather for a survivor below ground. The same minute that
    /// thunders over a field stays silent, dry and dark there.
    #[test]
    fn no_storm_reaches_below_ground() {
        let data = storm();
        let mut above = field(&data);
        let mut below = field(&data);
        below.map.set_elevation(-1);
        for w in [&mut above, &mut below] {
            w.advance_time(6000).unwrap();
        }
        assert!(above.storm_report().is_some());
        assert!(above.exposure().unwrap().wetness > 0);
        assert_eq!(below.storm_report(), None);
        assert_eq!(below.exposure().unwrap().wetness, 0);
        for _ in 0..30 {
            below.advance_time(100).unwrap();
            assert_eq!(below.lightning_glow(), None);
        }
    }

    /// Checks: `weakness_to_water` damages soaked body parts once per minute
    /// on the current wave, leaves dry parts untouched, and does nothing on a
    /// pre-gate release (`0.234.0`). Why: `#275` (`My_Sweet_Cataclysm` `SUGAR`).
    /// How: soak a `SUGAR`-like survivor under a `wet: 50` storm for 1 minute.
    #[test]
    fn weakness_to_water_damages_wet_parts_each_minute() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"base_weather","id":"default","weather_types":["storm"]},
                {"type":"weather_type","id":"storm","precip":"none","effects":[{"name":"wet","intensity":50}]},
                {"type":"mutation","id":"SUGAR_TEST","name":"Sugar","points":1,"description":"x","weakness_to_water":5}
            ])
            .to_string(),
        )
        .unwrap();
        let run = |wave| {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_dirt"})).unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_needs().unwrap();
            w.enable_injuries().unwrap();
            w.enable_mutations(&["SUGAR_TEST"]).unwrap();
            let midnight = Calendar::new(0, 0, 14).unwrap();
            w.enable_environment(midnight, 7).unwrap();
            w.enable_senses(midnight).unwrap();
            let before = w.hp;
            w.advance_time(6000).unwrap();
            (before, w.hp, w.damage_taken, w.exposure().unwrap().wetness)
        };
        let (before, after, dmg, wet) = run(crate::Wave::CURRENT);
        assert!(wet > 0, "expected rain/storm wetness, got {wet}");
        assert!(
            dmg > 0 && after < before,
            "before={before} after={after} dmg={dmg}"
        );
        let (p_before, p_after, p_dmg, _) = run(crate::Wave::of_release("0.234.0").unwrap());
        assert_eq!((p_after, p_dmg), (p_before, 0));
    }
}
