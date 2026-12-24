//! BN identifies a mission animal by its original tag and position.
//! Neither a nearby lookalike nor just reaching the overmap tile counts.
use super::{Abs, Action, Event, NativeTarget, Npc, Quest, QuestStatus, State, World};
use crate::Monster;
use std::collections::BTreeSet;

pub(in crate::world::community) const JESSE_ONE: &str = "MISSION_ISHERWOOD_JESSE_1";
pub(in crate::world::community) const JESSE_TWO: &str = "MISSION_ISHERWOOD_JESSE_2";

pub(in crate::world::community) fn jesse_followup(parent: &str, next: &str) -> bool {
    parent == JESSE_ONE && next == JESSE_TWO
}

impl World<'_> {
    pub(super) fn animal_records(&self) -> bool {
        self.community
            .as_ref()
            .is_some_and(|c| c.data.0.native_animals)
    }

    /// Whether this monster belongs to an active `NativeTarget::Animal` mission.
    /// Both wild and tame mission animals stay protected until the job ends.
    pub(in crate::world) fn mission_animal(&self, m: &Monster<'_>) -> bool {
        let Some(c) = self.community.as_ref() else {
            return false;
        };
        let Some((owner, _)) = self.animal_tag(&c.state, self.active_zone(), m) else {
            return false;
        };
        self.jobs()
            .any(|(uid, _, target)| uid == owner && matches!(target, NativeTarget::Animal(_)))
    }

    /// Keep the original overmap marker independent of roaming actors.
    pub fn native_animal_target(&self, uid: i32) -> Option<Abs> {
        let c = self.community.as_ref()?;
        if c.state.cat_trips.contains_key(&uid) {
            return None;
        }
        let tile = c
            .data
            .0
            .native_animal_destinations
            .get(&uid)
            .copied()
            .or_else(|| c.pack_destination(uid))?;
        self.npcs()
            .flat_map(Npc::quests)
            .any(|q| q.native_uid == Some(uid) && q.status == QuestStatus::Active)
            .then_some(tile)
    }

    pub(super) fn present_animal(&self, uid: i32, origins: &[Abs]) -> Option<Abs> {
        self.monsters().iter().find_map(|m| {
            let (owner, at) =
                self.animal_tag(&self.community.as_ref()?.state, self.active_zone(), m)?;
            (owner == uid && origins.contains(&at)).then_some(at)
        })
    }

    fn survivors(&self, saved: &State, uid: i32) -> BTreeSet<Abs> {
        self.visited_zones()
            .flat_map(|zone| {
                let actors = if zone == self.active_zone() {
                    self.monsters()
                } else {
                    &self.zones.parked[zone].monsters
                };
                actors.iter().filter_map(move |m| {
                    let (owner, at) = self.animal_tag(saved, zone, m)?;
                    (owner == uid).then_some(at)
                })
            })
            .collect()
    }

    pub(super) fn valid_pack_progress(
        &self,
        saved: &State,
        q: &Quest,
        uid: i32,
        origins: &[Abs],
        log: &[Action],
        claimed: bool,
    ) -> bool {
        let live = self.survivors(saved, uid);
        match log {
            [] => {
                (q.status != QuestStatus::Completed || claimed)
                    && (q.status != QuestStatus::Active || origins.iter().all(|p| live.contains(p)))
            }
            [Action {
                when,
                event: Event::Killed(at),
            }] => {
                !claimed
                    && origins.contains(at)
                    && !live.contains(at)
                    && saved
                        .events
                        .as_ref()
                        .map_or(true, |e| e.no_earlier_report(uid, *when))
            }
            _ => false,
        }
    }

    pub(super) fn valid_animal_progress(
        &self,
        saved: &State,
        q: &Quest,
        uid: i32,
        origins: &[Abs],
        log: &[Action],
    ) -> bool {
        let held = |p, when| saved.cat_trips.get(&uid).is_some_and(|t| t.held(p, when));
        match log {
            [] if q.status == QuestStatus::Active => {
                let live = self.survivors(saved, uid);
                origins
                    .iter()
                    .all(|p| live.contains(p) || held(*p, self.elapsed_moves))
            }
            [] => q.status == QuestStatus::Failed,
            [Action {
                when,
                event: Event::Found(at),
            }] => {
                q.status == QuestStatus::Completed
                    && *when < self.elapsed_moves
                    && !held(*at, *when)
                    && origins.contains(at)
                    && saved
                        .events
                        .as_ref()
                        .map_or(true, |e| e.reported_at(uid, *when))
            }
            [Action {
                event: Event::Killed(at),
                when,
            }] => {
                q.status == QuestStatus::Failed
                    && saved
                        .cat_trips
                        .get(&uid)
                        .map_or(true, |t| t.allows_death(*at, *when))
                    && origins.contains(at)
                    && !self.survivors(saved, uid).contains(at)
            }
            _ => false,
        }
    }
}
