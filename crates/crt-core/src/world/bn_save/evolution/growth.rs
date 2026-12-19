//! BN gives age-based growth and half-life evolution separate clocks.
//! The first half-life starts at the cataclysm. Later rolls extend the
//! previous deadline, even if several forms are already overdue.
use super::{super::monsters::MonsterEvolution, NativeEvolution};
use crate::{
    fingerprint::Fingerprint, random::Random, Catalog, MonsterDefinition, SpawnKind, MOVES_PER_TURN,
};

const SECONDS: i64 = 86_400;
const LIMIT: usize = 32;

fn uses_calendar(def: &MonsterDefinition) -> bool {
    def.life.upgrade.as_ref().is_some_and(|u| !u.half_life)
}

impl NativeEvolution {
    fn seconds(self, at: u64) -> i64 {
        i64::from(self.turn).saturating_add((at / u64::from(MOVES_PER_TURN)) as i64)
    }

    fn day(self, def: &MonsterDefinition, at: u64) -> i64 {
        let now = self.seconds(at);
        let earliest = now.min(self.calendar_start + 1);
        let shifted = now.saturating_add(i64::from(self.day_offset) * SECONDS);
        if uses_calendar(def) {
            now / SECONDS
        } else {
            shifted.max(earliest) / SECONDS
        }
    }

    pub(in crate::world) fn midnight(self, at: u64) -> u64 {
        let day = SECONDS as u64 * u64::from(MOVES_PER_TURN);
        day - (u64::from(self.turn) * u64::from(MOVES_PER_TURN) + at % day) % day
    }

    fn delay(self, def: &MonsterDefinition, rng: &mut Random) -> Option<i64> {
        let rule = def.life.upgrade.as_ref()?;
        if !rule.half_life {
            let days = if !def.flags.contains("ANIMAL") {
                rule.days
            } else if self.animal_scaling == 0 {
                // calendar::season_ratio uses the original fourteen-day season.
                (rule.days as f32 * (f32::from(self.season_days) / 14.)).ceil() as u32
            } else {
                (u64::from(rule.days) * u64::from(self.animal_scaling))
                    .div_ceil(100)
                    .min(u64::from(u32::MAX)) as u32
            };
            return Some(i64::from(days.max(1)));
        }
        // BN converts to int after multiplying by the float option.
        let half = (rule.days as f32 * (f32::from(self.factor) / 100.)) as u32;
        let mut days = 1;
        for _ in 0..self.max_iters {
            if rng.below(2) == 0 {
                return Some(days + rng.below(u64::from(half) + 1) as i64);
            }
            days += i64::from(half);
        }
        self.always_evolve.then_some(days)
    }

    /// A private stream tied to the saved square keeps other actors and
    /// all combat rolls unchanged when a dormant population is imported.
    pub(in crate::world) fn grow<'a>(
        self,
        data: &'a Catalog,
        mut def: &'a MonsterDefinition,
        state: &mut MonsterEvolution,
        at: u64,
        origin: [i32; 3],
        fed: bool,
    ) -> Vec<&'a MonsterDefinition> {
        let mut forms = Vec::new();
        if self.factor == 0 || !state.upgrades || def.life.upgrade.is_none() {
            return forms;
        }
        let mut hash = Fingerprint::new();
        hash.record(&(origin, &def.id, self.turn, state.upgrade_time))
            .expect("native evolution identity");
        let mut rng = Random(hash.finish());
        let mut due = i64::from(state.upgrade_time);
        if due < 0 {
            let Some(delay) = self.delay(def, &mut rng) else {
                state.upgrades = false;
                return forms;
            };
            let first = if uses_calendar(def) {
                self.day(def, at)
            } else {
                self.calendar_start / SECONDS
            };
            due = first.saturating_add(delay);
        }
        while forms.len() < LIMIT {
            let Some(rule) = def.life.upgrade.as_ref() else {
                state.upgrades = false;
                break;
            };
            let reduction = if fed {
                self.delay(def, &mut rng)
                    .map_or(0, |d| d - (d as f64 * 0.7) as i64)
            } else {
                0
            };
            let today = self.day(def, at);
            if due - reduction > today {
                break;
            }
            let target = if rule.group {
                data.groups
                    .pick(&rule.target, &mut rng, &mut 4096)
                    .ok()
                    .flatten()
            } else {
                Some(rule.target.as_str())
            };
            // A group may select its own default species again. BN still
            // spends this deadline and schedules the next opportunity.
            let Some(next) = target
                .filter(|&id| data.spawn_enabled(SpawnKind::Monster, id))
                .and_then(|id| data.monster_definition(id))
                .filter(|d| d.hp > 0 && d.attack_cost > 0)
            else {
                break;
            };
            forms.push(next);
            def = next;
            due += self.day(def, at) - today;
            let Some(delay) = self.delay(def, &mut rng) else {
                state.upgrades = false;
                break;
            };
            due += delay;
        }
        // Keep malformed mod cycles bounded across future reactivations too.
        if forms.len() == LIMIT {
            state.upgrades = false;
        }
        state.upgrade_time = due.clamp(-1, i64::from(i32::MAX)) as i32;
        forms
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// GROUP_ZOMBIE_UPGRADE defaults to its own member mon_zombie_tough.
    /// Whenever that member is selected, a day-zero roll must still move
    /// the deadline forward and never repeat when checked the same day.
    #[test]
    fn native_evolution_same_species_advances_the_original_deadline() {
        let data =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        let clock = NativeEvolution::read(0, 0, None).unwrap();
        let def = data.monster_definition("mon_zombie_tough").unwrap();
        let mut seen = false;
        for index in 0..64 {
            let origin = [index, 0, 0];
            let mut state = MonsterEvolution {
                upgrades: true,
                upgrade_time: 0,
                last_updated: 0,
                effect_pet: false,
            };
            let forms = clock.grow(&data, def, &mut state, 0, origin, false);
            if forms.first().is_some_and(|m| m.id == def.id) {
                assert_eq!(forms.len(), 1);
                assert!(!state.upgrades || state.upgrade_time > 0);
                let first = state;
                assert!(clock
                    .grow(&data, def, &mut state, 0, origin, false)
                    .is_empty());
                assert_eq!(state, first);
                seen = true;
                break;
            }
        }
        assert!(seen, "no same-species roll for the known BN upgrade group");
    }
}
