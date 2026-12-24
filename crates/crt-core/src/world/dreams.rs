//! Mutation dreams triggered when waking naturally from sleep.
//!
//! Matches BN `Character::hardcoded_effects` (`effect_sleep`): the survivor's
//! highest mutation category determines a strength band (1 for 20..35, 2 for
//! 35..50, 3 for 50+, and 4 after crossing a threshold), then a dream for that
//! category and strength is chosen with chance `(strength + 5) / 10`.
//!
//! Rolls use a dedicated stream (`"dreams"`), separate from combat and sleep.
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{features::subsystem::Subsystem, gates, suffer::stream, World};

/// Saved state of the most recent mutation dream.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LastDream {
    /// Elapsed moves when the dream occurred.
    pub(super) at: u64,
    /// Index into `Catalog::dreams()`.
    pub(super) dream: u16,
    /// Index into that dream's `messages`.
    pub(super) message: u16,
}

impl Subsystem for LastDream {
    fn wave() -> u16 {
        gates::SM_DREAMS
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(
            self.at <= world.elapsed_moves,
            "dream timestamp is in the future"
        );
        ensure!(
            world
                .map
                .catalog()
                .dream(self.dream, self.message)
                .is_some(),
            "dream index out of range"
        );
        Ok(())
    }
}

/// Resolved view of the survivor's most recent mutation dream.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DreamText<'a> {
    pub at: u64,
    pub category: &'a str,
    pub strength: u8,
    pub dream: u16,
    pub message: u16,
    pub text: &'a str,
}

impl World<'_> {
    /// The most recent mutation dream the survivor had, if any.
    pub fn last_dream(&self) -> Option<DreamText<'_>> {
        let last = self.features.last_dream.as_ref()?;
        let (dream, text) = self.map.catalog().dream(last.dream, last.message)?;
        Some(DreamText {
            at: last.at,
            category: &dream.category,
            strength: dream.strength,
            dream: last.dream,
            message: last.message,
            text,
        })
    }

    /// Roll for a mutation dream when waking naturally from sleep.
    pub(super) fn maybe_dream(&mut self) {
        if !self.in_wave(gates::SM_DREAMS) {
            return;
        }
        let data = self.map.catalog();
        let Some((category, strength)) =
            self.mutations.as_ref().and_then(|m| m.dream_category(data))
        else {
            return;
        };
        let matching = data.dreams_for(category, strength);
        if matching.is_empty() {
            return;
        }
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let mut rng = stream(seed, "dreams", self.elapsed_moves);
        let (dream_idx, dream) = matching[rng.below(matching.len() as u64) as usize];
        let message_idx = rng.below(dream.messages.len() as u64) as u16;
        if rng.below(10) < u64::from(strength) + 5 {
            self.features.last_dream = Some(Box::new(LastDream {
                at: self.elapsed_moves,
                dream: dream_idx,
                message: message_idx,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Calendar, Cell, Map, Point, Survivor, Wave};

    fn world(seed: u64, wave: Wave, acquired: &[&str]) -> World<'static> {
        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 5, 5, vec![floor; 25]);
        let mut w = World::new(map, Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), seed)
            .unwrap();
        w.enable_mutations(&[]).unwrap();
        let m = w.mutations.as_mut().unwrap();
        for id in acquired {
            m.acquire_for_test(id);
        }
        w
    }

    /// Strength bands match BN: <20 none, 20..35 -> 1, 35..50 -> 2, 50+ -> 3,
    /// threshold crossed -> 4.
    #[test]
    fn strength_bands_and_threshold_match_bn() {
        let data = data();
        // No mutations -> None.
        let w = world(1, Wave::CURRENT, &[]);
        assert_eq!(w.mutations.as_ref().unwrap().dream_category(data), None);

        // Two LIZARD mutations (score < 20) -> None.
        let w = world(1, Wave::CURRENT, &["THICKSKIN", "BADTEMPER"]);
        let score = w.mutations.as_ref().unwrap().scores_for_test(data);
        assert!(score.get("LIZARD").copied().unwrap_or(0) < 20);
        assert_eq!(w.mutations.as_ref().unwrap().dream_category(data), None);

        // Three LIZARD mutations (20..35) -> strength 1, LIZARD strictly highest.
        let mut acquired = vec!["SKIN_ROUGH", "LIZ_EYE", "WEBBED"];
        let w = world(1, Wave::CURRENT, &acquired);
        let lizard_score = w.mutations.as_ref().unwrap().scores_for_test(data)["LIZARD"];
        assert!((20..35).contains(&lizard_score), "score={lizard_score}");
        assert_eq!(
            w.mutations.as_ref().unwrap().dream_category(data),
            Some(("LIZARD", 1))
        );

        // Add more to reach 35..50 -> strength 2.
        acquired.extend(["THICKSKIN", "BADTEMPER"]);
        let w = world(1, Wave::CURRENT, &acquired);
        let lizard_score = w.mutations.as_ref().unwrap().scores_for_test(data)["LIZARD"];
        assert!((35..50).contains(&lizard_score), "score={lizard_score}");
        assert_eq!(
            w.mutations.as_ref().unwrap().dream_category(data),
            Some(("LIZARD", 2))
        );

        // Reach 50+ -> strength 3.
        acquired.extend(["SLIT_NOSTRILS", "FORKED_TONGUE", "FANGS"]);
        let w = world(1, Wave::CURRENT, &acquired);
        let lizard_score = w.mutations.as_ref().unwrap().scores_for_test(data)["LIZARD"];
        assert!(lizard_score >= 50, "score={lizard_score}");
        assert_eq!(
            w.mutations.as_ref().unwrap().dream_category(data),
            Some(("LIZARD", 3))
        );

        // Cross threshold -> strength 4.
        acquired.push("THRESH_LIZARD");
        let w = world(1, Wave::CURRENT, &acquired);
        assert_eq!(
            w.mutations.as_ref().unwrap().dream_category(data),
            Some(("LIZARD", 4))
        );
    }

    /// Dream chance follows BN's `(strength + 5) / 10` (60% for strength 1)
    /// using its own `"dreams"` stream without disturbing combat RNG.
    #[test]
    fn dream_probability_and_stream_isolation() {
        let acquired = ["SKIN_ROUGH", "LIZ_EYE", "WEBBED"];
        let mut hits = 0_u32;
        for seed in 0..400_u64 {
            let mut w = world(seed, Wave::CURRENT, &acquired);
            let before_combat = w.combat.0;
            w.maybe_dream();
            assert_eq!(w.combat.0, before_combat);
            if let Some(d) = w.last_dream() {
                assert_eq!(d.category, "LIZARD");
                assert_eq!(d.strength, 1);
                hits += 1;
            }
        }
        // Expected: 400 * 0.6 = 240. Check a generous deterministic window.
        assert!((200..=280).contains(&hits), "hits={hits}");

        // Older wave never records a dream.
        let mut old = world(0, Wave::of_release("0.209.0").unwrap(), &acquired);
        for seed in 0..20 {
            old.environment.as_mut().unwrap().seed = seed;
            old.maybe_dream();
            assert!(old.last_dream().is_none());
        }
    }
}
