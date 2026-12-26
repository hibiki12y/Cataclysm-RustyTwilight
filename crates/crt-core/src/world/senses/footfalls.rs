//! BN's monster::footsteps as the survivor hears it. A step or a door draws
//! no other creature. The survivor only learns how loud it was and, when the
//! source is out of sight, a square near it (sounds.cpp,
//! process_sound_markers).

use serde::{Deserialize, Serialize};

use super::{distance, field::Signal, square, MAX_NOISES};
use crate::{
    random::Random,
    world::{gates, World, MOVES_PER_TURN},
    Map, Point,
};

/// What the survivor kept of one step.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Footfall {
    heard: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mark: Option<Point>,
    at: u64,
}

/// How much louder than silence a sound must arrive, above and below ground.
const THRESHOLD: [u8; 2] = [15, 5];
/// A heard step is forgotten after one second.
const FRESH: u64 = MOVES_PER_TURN as u64;

impl World<'_> {
    /// A sound of the monster in `index` that only the survivor hears.
    pub(in crate::world) fn monster_sound(
        &mut self,
        index: usize,
        source: Point,
        volume: u8,
        now: u64,
    ) {
        if self.senses.is_none()
            || self.asleep()
            || u32::from(volume) <= 3 * u32::from(distance(source, self.player))
            || self.cannot_hear()
        {
            return;
        }
        let volume = volume.saturating_sub(
            self.environment
                .as_ref()
                .and_then(|e| e.current.as_ref())
                .map_or(0, |w| w.sound_attenuation),
        );
        let threshold = THRESHOLD[usize::from(self.elevation() < 0)];
        let modifier = self.hearing_ability();
        // Every square on the way takes at least 3.
        let at_most =
            u32::from(volume).saturating_sub(3 * u32::from(distance(source, self.player)));
        if (at_most as f32 * modifier) as u8 <= threshold {
            return;
        }
        let field = Signal::Sound.spread(&self.map, [(source, volume)]);
        let heard = field
            .get(&self.player)
            .map_or(0, |&v| (f32::from(v) * modifier) as u8);
        if heard <= threshold {
            return;
        }
        let mark = self.footfall_mark(index, source, heard, now);
        let senses = self.senses.as_mut().expect("senses enabled");
        let steps = &mut senses.here.steps;
        steps.retain(|s| now.saturating_sub(s.at) <= FRESH);
        steps.push(Footfall {
            heard,
            mark,
            at: now,
        });
        if steps.len() > MAX_NOISES {
            if let Some(quietest) = (0..steps.len()).min_by_key(|&i| steps[i].heard) {
                steps.remove(quietest);
            }
        }
    }

    /// An unseen square near an unseen source. The fainter the sound over its
    /// way, the wider the guess.
    fn footfall_mark(&self, index: usize, source: Point, heard: u8, now: u64) -> Option<Point> {
        if source == self.player || self.can_see(source) {
            return None;
        }
        let way = u32::from(self.distance_to(self.player, source).max(1));
        let radius = match (u32::from(heard) + way) / way {
            0 | 1 => 3,
            2 => 2,
            _ => 1,
        };
        let spots: Vec<_> = square(&self.map, source, radius)
            .filter(|&p| !self.can_see(p))
            .collect();
        if spots.is_empty() {
            return None;
        }
        let actor = &self.zombies[index];
        let mut rolls = Random(self.combat.0 ^ 0x6d61_726b);
        for part in [now, actor.spawn_index as u64, actor.credit] {
            rolls = Random(rolls.next() ^ part);
        }
        Some(spots[rolls.below(spots.len() as u64) as usize])
    }

    fn fresh_footfalls(&self) -> impl Iterator<Item = &Footfall> {
        self.senses
            .iter()
            .flat_map(|s| &s.here.steps)
            .filter(|s| self.elapsed_moves.saturating_sub(s.at) <= FRESH)
    }

    pub(super) fn loudest_footfall(&self) -> u8 {
        self.fresh_footfalls().map(|s| s.heard).max().unwrap_or(0)
    }

    /// Squares where the survivor places the steps heard within the last
    /// second. They name neither the creature nor its square.
    pub fn footfalls(&self) -> impl Iterator<Item = Point> + '_ {
        self.fresh_footfalls().filter_map(|s| s.mark)
    }

    pub(super) fn valid_footfalls(&self, steps: &[Footfall], map: &Map<'_>, now: u64) -> bool {
        steps.is_empty()
            || self.in_wave(gates::COMBAT_MONSTER_GAIT)
                && steps.len() <= MAX_NOISES
                && steps.iter().all(|s| {
                    s.heard > 0 && s.at <= now && s.mark.map_or(true, |p| map.at(p).is_some())
                })
    }
}
