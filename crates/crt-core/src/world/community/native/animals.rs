//! BN identifies a mission animal by its original tag and position.
//! Neither a nearby lookalike nor just reaching the overmap tile counts.
use super::{Abs, Action, Event, Npc, Quest, QuestStatus, State, World};
use std::collections::BTreeSet;

const JESSE_ONE: &str = "MISSION_ISHERWOOD_JESSE_1";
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

    /// Keep the original overmap marker independent of roaming actors.
    pub fn native_animal_target(&self, uid: i32) -> Option<Abs> {
        let c = self.community.as_ref()?;
        let tile = c.data.0.native_animal_destinations.get(&uid)?;
        self.npcs()
            .flat_map(Npc::quests)
            .any(|q| q.native_uid == Some(uid) && q.status == QuestStatus::Active)
            .then_some(*tile)
    }

    pub(super) fn present_animal(&self, uid: i32, origins: &[Abs]) -> Option<Abs> {
        self.monsters().iter().find_map(|m| {
            let (owner, at) = m.native.as_ref()?.mission?;
            (owner == uid && origins.contains(&at)).then_some(at)
        })
    }

    fn survivors(&self, uid: i32) -> BTreeSet<Abs> {
        self.monsters()
            .iter()
            .chain(self.zones.parked.values().flat_map(|z| &z.monsters))
            .filter_map(|m| {
                let (owner, at) = m.native.as_ref()?.mission?;
                (owner == uid).then_some(at)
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
        let live = self.survivors(uid);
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
        match log {
            [] if q.status == QuestStatus::Active => {
                let live = self.survivors(uid);
                origins.iter().all(|p| live.contains(p))
            }
            [] => q.status == QuestStatus::Failed,
            [Action {
                when,
                event: Event::Found(at),
            }] => {
                q.status == QuestStatus::Completed
                    && *when < self.elapsed_moves
                    && origins.contains(at)
                    && saved
                        .events
                        .as_ref()
                        .map_or(true, |e| e.reported_at(uid, *when))
            }
            [Action {
                event: Event::Killed(at),
                ..
            }] => {
                q.status == QuestStatus::Failed
                    && origins.contains(at)
                    && !self.survivors(uid).contains(at)
            }
            _ => false,
        }
    }
}
