//! BN charges a second only for an escaped capture. Successful uses can
//! share a timestamp, including release and recapture of the same animal.
use super::{CatTrip, Direction, Move, Point, World};
use crate::{random::Random, Monster};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatOutcome {
    Captured,
    Escaped,
    Released,
    Blocked,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatReport {
    pub uid: i32,
    pub cage: u64,
    pub at: Point,
    pub outcome: CatOutcome,
    /// A capture succeeds one time in N. Release needs no roll.
    pub one_in: Option<u8>,
    /// Raw BN move cost, before the survivor's speed adjustment.
    pub moves: u32,
}

// Keep the minimal evidence for each previous successful roll. Only the
// current journey needs equipment and the creature's current timers.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Passage {
    cage: u64,
    hp: u16,
    caught_at: u64,
    released_at: u64,
}

impl CatTrip {
    pub(super) fn finish(mut self) -> Vec<Passage> {
        self.past.push(Passage {
            cage: self.cage,
            hp: self.hp,
            caught_at: self.caught_at,
            released_at: self.released.expect("released cat").when,
        });
        self.past
    }

    pub(super) fn matches_initial(&self, initial: &Self) -> bool {
        if let Some(first) = self.past.first() {
            first.cage == initial.cage && first.hp == initial.hp && first.caught_at == 0
        } else {
            self.cage == initial.cage
                && self.hp == initial.hp
                && self.caught_at == 0
                && self.timers == initial.timers
        }
    }
}

fn chance(m: &Monster<'_>, hp: u16) -> u8 {
    if m.native.as_ref().is_some_and(|n| n.mood.friendly) {
        return 1;
    }
    // monster::hp_percentage uses integer division. one_in(0) and
    // one_in(1) both succeed without consulting the random stream.
    (u32::from(hp) * 10 / u32::from(m.stats.hp)).max(1) as u8
}

/// A failed attempt advances the clock. A successful recapture without
/// advancing time has a new trip number. Previews never consume a draw.
fn succeeds(seed: u64, uid: i32, slot: usize, at: u64, round: usize, denominator: u8) -> bool {
    if denominator <= 1 {
        return true;
    }
    let key = seed
        ^ 0x6361_745f_6361_6765
        ^ (uid as u64).rotate_left(32)
        ^ slot as u64
        ^ at.rotate_left(17)
        ^ (round as u64).rotate_left(47);
    Random(key).below(u64::from(denominator)) == 0
}

impl World<'_> {
    fn cat_seed(&self) -> Option<u64> {
        self.community.as_ref()?.state.events.as_ref()?.cat_seed
    }

    pub fn native_cat_capture_enabled(&self) -> bool {
        self.cat_seed().is_some()
    }

    /// Enable the directed BN action only on newly imported campaigns.
    pub fn enable_native_cat_capture(&mut self, seed: u64) -> Result<()> {
        let c = self.community.as_mut().context("community disabled")?;
        let events = c.state.events.as_mut().context("mission events disabled")?;
        ensure!(
            self.elapsed_moves == 0
                && events.contained_rules.is_some()
                && events.cat_seed.is_none()
                && events.history.is_empty(),
            "enable BN capture only at the start of a carrier campaign"
        );
        events.cat_seed = Some(seed);
        Ok(())
    }

    pub(super) fn preview_cat(&self, direction: Option<Direction>) -> Option<(i32, Point, bool)> {
        let (uid, at, action) = self.cat_move(direction)?;
        Some((uid, at, matches!(action, Move::Release { .. })))
    }

    /// Keep an occupied release square selectable. Committing to that
    /// square reports the obstruction without consuming the occupant.
    pub fn native_cat_action_in(&self, direction: Direction) -> Option<(i32, Point, bool)> {
        self.preview_cat(Some(direction))
    }

    pub fn native_cat_chance(&self, direction: Option<Direction>) -> Option<u8> {
        self.cat_seed()?;
        let (_, _, Move::Catch { index, .. }) = self.cat_move(direction)? else {
            return None;
        };
        let m = &self.zombies[index];
        Some(chance(m, m.hp))
    }

    /// Stage a use so that a failed validation cannot partially migrate
    /// a creature, spend a turn or release the wrong physical cage.
    pub fn interact_native_cat(&mut self, direction: Option<Direction>) -> Result<CatReport> {
        ensure!(
            self.hp > 0 && self.native_cat_capture_enabled(),
            "BN capture unavailable"
        );
        let mut next = self.clone();
        let report = next.handle_native_cat(direction)?;
        *self = next;
        Ok(report)
    }

    pub(super) fn cat_report(&self, uid: i32, at: Point, action: &Move) -> CatReport {
        let (cage, one_in, outcome) = match *action {
            Move::Release { cage } => (
                cage,
                None,
                if self.npc_square_free(at) {
                    CatOutcome::Released
                } else {
                    CatOutcome::Blocked
                },
            ),
            Move::Catch { index, cage, .. } => {
                let m = &self.zombies[index];
                let denominator = chance(m, m.hp);
                let success = self.cat_seed().map_or(true, |seed| {
                    let round = self
                        .community
                        .as_ref()
                        .expect("native cat")
                        .state
                        .cat_trips
                        .get(&uid)
                        .map_or(0, |trip| trip.past.len() + 1);
                    succeeds(
                        seed,
                        uid,
                        self.monster_origin(m).1,
                        self.elapsed_moves,
                        round,
                        denominator,
                    )
                });
                (
                    cage,
                    Some(denominator),
                    if success {
                        CatOutcome::Captured
                    } else {
                        CatOutcome::Escaped
                    },
                )
            }
        };
        CatReport {
            uid,
            cage,
            at,
            outcome,
            one_in,
            moves: 0,
        }
    }

    pub(super) fn check_cat_captures(
        &self,
        uid: i32,
        trip: &CatTrip,
        actor: &Monster<'_>,
        imported: bool,
        accepted: u64,
    ) -> Result<()> {
        let Some(seed) = self.cat_seed() else {
            ensure!(trip.past.is_empty(), "unexpected repeat capture");
            return Ok(());
        };
        let mut previous = accepted;
        let mut health = actor.hp;
        let latest = Passage {
            cage: trip.cage,
            hp: trip.hp,
            caught_at: trip.caught_at,
            released_at: trip.caught_at,
        };
        for (n, stage) in trip.past.iter().chain(std::iter::once(&latest)).enumerate() {
            ensure!(
                stage.cage > 0
                    && stage.cage <= self.items.last_id
                    && (1..=health).contains(&stage.hp)
                    && previous <= stage.caught_at
                    && (actor.native.is_some() || accepted < stage.caught_at)
                    && stage.caught_at <= stage.released_at
                    && ((imported && n == 0)
                        || succeeds(
                            seed,
                            uid,
                            trip.slot,
                            stage.caught_at,
                            n,
                            chance(actor, stage.hp)
                        )),
                "invalid BN capture history"
            );
            previous = stage.released_at;
            health = stage.hp;
        }
        Ok(())
    }
}

impl World<'_> {
    /// Check the most recent action feedback against the currently loaded
    /// actor or item. An escaped cat can move or die during its paid turn.
    pub fn valid_cat_report(&self, report: CatReport) -> bool {
        let Some(c) = &self.community else {
            return false;
        };
        let Some(direction) = Direction::ALL
            .into_iter()
            .find(|&d| self.player.neighbor(d) == Some(report.at))
        else {
            return false;
        };
        if !self.native_cat_capture_enabled()
            || self.map.at(report.at).is_none()
            || !self
                .instance(report.cage)
                .is_some_and(|i| i.position.is_none() && self.item_id(i.kind) == super::CAGE)
            || !self
                .npcs()
                .flat_map(|n| n.quests())
                .any(|q| q.native_uid == Some(report.uid) && q.id == super::CATS)
        {
            return false;
        }
        let trip = c.state.cat_trips.get(&report.uid);
        if report.outcome == CatOutcome::Escaped {
            return report.moves == crate::MOVES_PER_TURN
                && self.elapsed_moves > 0
                && matches!(report.one_in, Some(2..=10))
                && !self.occupied_carrier(report.cage)
                && trip.map_or(true, |t| t.released.is_some());
        }
        if report.moves != 0 {
            return false;
        }
        let Some(trip) = trip.filter(|t| t.cage == report.cage) else {
            return false;
        };
        match report.outcome {
            CatOutcome::Captured => {
                if trip.released.is_some()
                    || trip.caught_at != self.elapsed_moves
                    || !self.npc_square_free(report.at)
                {
                    return false;
                }
                let Some(def) = self.map.catalog().monster_definition("mon_cat") else {
                    return false;
                };
                let expected = c
                    .original_cats
                    .as_ref()
                    .and_then(|cats| cats.get(&(report.uid, trip.origin)))
                    .and_then(|cat| cat.actor(self.map.catalog(), report.at).ok())
                    .map_or_else(
                        || (u32::from(trip.hp) * 10 / u32::from(def.hp)).max(1) as u8,
                        |m| chance(&m, trip.hp),
                    );
                report.one_in == Some(expected)
            }
            CatOutcome::Released => {
                report.one_in.is_none()
                    && trip
                        .released
                        .as_ref()
                        .is_some_and(|r| r.when == self.elapsed_moves)
                    && self.monsters().iter().any(|m| {
                        m.position == report.at
                            && m.hp == trip.hp
                            && self.animal_tag(&c.state, self.active_zone(), m)
                                == Some((report.uid, trip.origin))
                    })
            }
            CatOutcome::Blocked => {
                report.one_in.is_none()
                    && !self.npc_square_free(report.at)
                    && self.native_cat_action_in(direction) == Some((report.uid, report.at, true))
            }
            CatOutcome::Escaped => unreachable!(),
        }
    }
}
