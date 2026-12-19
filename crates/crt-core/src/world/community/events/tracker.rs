//! BN creates a fresh gunslinger when the recruitment offer is accepted.
//! The badge offer belongs to that new resident, with its own mission UID.
use super::super::{native, Community, NativeTarget, PersonGoal, State, MAX_NPCS};
use super::{EventState, Goal, MissionDefinition, Npc, Phase, Quest, QuestStatus, Step, World};
use crate::Point;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const RECRUIT: &str = "MISSION_RECRUIT_TRACKER";
const BADGE: &str = "MISSION_JOIN_TRACKER";
const HORDE: &str = "MISSION_KILL_HORDE_MASTER";
const GUNSLINGER: &str = "tracker_gunslinger";

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Tracker {
    cabin: Option<[i32; 3]>,
    /// Keyed by the original recruitment uid, not by the shared job type.
    recruits: BTreeMap<i32, Recruit>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Recruit {
    npc: u32,
    badge: i32,
}

pub(super) fn followup(job: &MissionDefinition, next: &MissionDefinition) -> bool {
    (job.id == RECRUIT && next.id == HORDE)
        || (job.id == "MISSION_KILL_100_Z" && next.id == RECRUIT)
}

impl EventState {
    pub(super) fn can_accept_native(&self, q: &Quest, job: &MissionDefinition) -> bool {
        if q.native_uid.is_some() {
            match q.id.as_str() {
                RECRUIT => return self.tracker.as_ref().is_some_and(|t| t.cabin.is_some()),
                HORDE => return self.hordes.is_some(),
                job if super::horde::is_pack(job) => {
                    return self
                        .packs
                        .as_ref()
                        .is_some_and(|books| books.contains_key(job))
                }
                _ => {}
            }
        }
        job.target_available(q)
    }

    fn reserve_tracker(&mut self, uid: i32, actor: &mut Npc) -> Result<()> {
        let t = self
            .tracker
            .as_mut()
            .context("native recruitment disabled")?;
        let badge = actor.quest.as_mut().context("missing badge offer")?;
        ensure!(
            t.cabin.is_some()
                && actor.template == GUNSLINGER
                && badge.id == BADGE
                && badge.native_uid.is_none()
                && badge.status == QuestStatus::Offered
                && !t.recruits.contains_key(&uid),
            "invalid tracker offer"
        );
        let next = self
            .next_mission_id
            .as_mut()
            .context("missing BN mission counter")?;
        let badge_uid = i32::try_from(*next).context("no free BN mission uid")?;
        ensure!(badge_uid > uid, "invalid badge uid");
        badge.native_uid = Some(badge_uid);
        *next += 1;
        t.recruits.insert(
            uid,
            Recruit {
                npc: actor.id,
                badge: badge_uid,
            },
        );
        Ok(())
    }

    pub(super) fn replay_tracker(
        &mut self,
        c: &Community,
        actors: &mut [Npc],
        event: &Step,
    ) -> Result<()> {
        let Some(t) = self.tracker.as_ref() else {
            return Ok(());
        };
        let extra = c.state.npcs.len();
        if actors
            .get(event.giver.wrapping_sub(1) as usize)
            .is_some_and(|n| n.id as usize > extra && n.template == GUNSLINGER)
        {
            ensure!(
                t.recruits.values().any(|r| r.npc == event.giver),
                "tracker spoke before arrival"
            );
        }
        let Some(uid) = event.uid.filter(|_| event.mission == RECRUIT) else {
            return Ok(());
        };
        match event.phase {
            Phase::Accept => {
                ensure!(
                    !c.data.0.native_reports.contains_key(&uid),
                    "tracker already assigned"
                );
                let actor = actors
                    .iter_mut()
                    .skip(extra)
                    .find(|n| {
                        n.template == GUNSLINGER && !t.recruits.values().any(|r| r.npc == n.id)
                    })
                    .context("missing newly arrived tracker")?;
                self.reserve_tracker(uid, actor)?;
            }
            Phase::Report => {
                if let Some(r) = t.recruits.get(&uid) {
                    ensure!(self.allies.contains(&r.npc), "tracker not recruited");
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn validate_tracker_actor(&self, c: &Community, n: &Npc) -> Result<()> {
        if let Some(t) = &self.tracker {
            let generated = n.id as usize > c.state.npcs.len() && n.template == GUNSLINGER;
            ensure!(
                generated == t.recruits.values().any(|r| r.npc == n.id),
                "invalid tracker resident"
            );
        }
        Ok(())
    }
}

impl State {
    pub(in crate::world::community) fn tracker_badge(&self, id: u32) -> Option<i32> {
        self.events
            .as_ref()?
            .tracker
            .as_ref()?
            .recruits
            .values()
            .find(|r| r.npc == id)
            .map(|r| r.badge)
    }
}

impl World<'_> {
    /// The importer selects a known cabin from the BN overmap. Its map
    /// square remains fixed when either the player or the tracker moves.
    pub fn enable_native_tracker(&mut self, cabin: Option<[i32; 3]>) -> Result<()> {
        if let Some([x, y, z]) = cabin {
            let rules = self.map().catalog().community_catalog()?;
            let def = rules
                .missions()
                .get(RECRUIT)
                .context("missing recruitment mission")?;
            ensure!(
                matches!(&def.goal,Goal::Person{action:PersonGoal::Recruit,template,map,at,..}
                if template==GUNSLINGER && map=="cabin" && z==0
                && x.rem_euclid(24)==i32::from(at.x) && y.rem_euclid(24)==i32::from(at.y))
                    && self.tracker_square([x, y, z]).is_some(),
                "invalid native cabin target"
            );
        }
        let events = self
            .community
            .as_mut()
            .and_then(|c| c.state.events.as_mut())
            .context("mission events disabled")?;
        ensure!(
            self.elapsed_moves == 0
                && events.history.is_empty()
                && events.claims.is_some()
                && events.tracker.is_none(),
            "native tracker requires a new campaign"
        );
        events.tracker = Some(Tracker {
            cabin,
            recruits: BTreeMap::new(),
        });
        Ok(())
    }

    fn tracker_square(&self, [x, y, z]: [i32; 3]) -> Option<(&str, Point)> {
        self.visited_zones().find_map(|zone| {
            let map = self.zone_map(zone)?;
            let [ox, oy, oz] = map.native.as_ref()?.origin;
            let at = Point {
                x: u16::try_from(x.checked_sub(ox)?).ok()?,
                y: u16::try_from(y.checked_sub(oy)?).ok()?,
            };
            (oz == z && map.at(at).is_some()).then_some((zone, at))
        })
    }

    pub(in crate::world::community) fn spawn_square_free(&self, zone: &str, at: Point) -> bool {
        if zone == self.active_zone() {
            return self.npc_square_free(at);
        }
        self.zones.parked.get(zone).is_some_and(|floor| {
            floor.player != at
                && floor.map.standing_cost(at).is_some()
                && floor
                    .map
                    .at(at)
                    .is_some_and(|c| !c.terrain.flags.contains("DEEP_WATER"))
                && self.npc_in_zone(zone, at).is_none()
                && self.vehicle_in_zone(zone, at).is_none()
                && !floor.monsters.iter().any(|m| m.position == at)
        })
    }

    fn available_cabin(&self, uid: i32) -> Option<(&str, Point)> {
        let c = self.community.as_ref()?;
        let events = c.state.events.as_ref()?;
        let t = events.tracker.as_ref()?;
        if c.state.npcs.len() >= MAX_NPCS
            || c.data.0.native_reports.contains_key(&uid)
            || t.recruits.contains_key(&uid)
            || i32::try_from(events.next_mission_id?).ok()? <= uid
        {
            return None;
        }
        let (zone, at) = self.tracker_square(t.cabin?)?;
        self.spawn_square_free(zone, at).then_some((zone, at))
    }

    pub(in crate::world::community) fn native_offer_available(
        &self,
        q: &Quest,
        def: &MissionDefinition,
    ) -> bool {
        let Some(e) = self
            .community
            .as_ref()
            .and_then(|c| c.state.events.as_ref())
        else {
            return def.target_available(q);
        };
        if let Some(uid) = q.native_uid.filter(|_| q.id == RECRUIT) {
            return self.available_cabin(uid).is_some();
        }
        if let Some(uid) = q
            .native_uid
            .filter(|_| q.id == HORDE || super::horde::is_pack(&q.id))
        {
            return self.spawn_offer_available(&q.id, uid);
        }
        e.can_accept_native(q, def)
    }

    pub(in crate::world::community) fn issue_tracker(&mut self, giver: u32) -> Result<()> {
        let Some(uid) = self
            .npc(giver)
            .and_then(|n| n.quest.as_ref())
            .filter(|q| q.id == RECRUIT)
            .and_then(|q| q.native_uid)
        else {
            return Ok(());
        };
        let (zone, at) = self
            .available_cabin(uid)
            .context("native cabin unavailable")?;
        let id = self.spawn_npc_on(GUNSLINGER, at, self.combat.0, zone.to_owned())?;
        let state = &mut self.community.as_mut().expect("community").state;
        state
            .events
            .as_mut()
            .expect("mission events")
            .reserve_tracker(uid, &mut state.npcs[id as usize - 1])
    }

    /// Resolve only this UID, including an already assigned BN resident.
    pub fn native_tracker(&self, uid: i32) -> Option<&Npc> {
        let c = self.community.as_ref()?;
        if !self.npcs().flat_map(Npc::quests).any(|q| {
            q.native_uid == Some(uid) && q.id == RECRUIT && q.status == QuestStatus::Active
        }) {
            return None;
        }
        if let Some(NativeTarget::Recruit(id)) = self.target(uid) {
            return self.npcs().find(|n| native::resident(n, *id));
        }
        self.npc(
            c.state
                .events
                .as_ref()?
                .tracker
                .as_ref()?
                .recruits
                .get(&uid)?
                .npc,
        )
    }

    /// Reveal the overmap destination, never the resident's current tile.
    pub fn native_tracker_target(&self, uid: i32) -> Option<[i32; 3]> {
        self.native_tracker(uid)?;
        let c = self.community.as_ref()?;
        let t = c.state.events.as_ref()?.tracker.as_ref()?;
        if let Some(destination) = c.data.0.native_tracker_destinations.get(&uid) {
            return Some(*destination);
        }
        t.recruits.get(&uid)?;
        let [x, y, z] = t.cabin?;
        Some([x.div_euclid(24), y.div_euclid(24), z])
    }

    pub(in crate::world::community) fn selected_tracker(&self, giver: u32) -> Option<&Npc> {
        let q = self.npc(giver)?.quest.as_ref()?;
        if q.id != RECRUIT {
            return None;
        }
        self.native_tracker(q.native_uid?)
    }
}
