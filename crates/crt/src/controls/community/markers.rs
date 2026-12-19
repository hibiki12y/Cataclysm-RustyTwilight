//! Share mission progress and verified destinations between the BN map,
//! selected journal slot and command-line view.
use super::Session;
use crt_core::community::{NativeObjective, Quest, QuestStatus};

#[derive(Clone, Copy)]
pub(crate) enum AnimalJob {
    Wolves,
    Unknown,
    Cats,
    Dog,
}

/// Mission markers point to the assigned overmap tile. Neither a moving
/// monster nor a resident on another floor can reveal its current square.
pub(crate) enum NativeMissionHint<'a> {
    Recruited,
    Slain,
    AnimalReady(AnimalJob),
    Animal {
        job: AnimalJob,
        site: Option<[i32; 3]>,
        progress: Option<(usize, usize)>,
    },
    Horde {
        forest: Option<[i32; 3]>,
        name: &'a str,
        slain: usize,
        total: usize,
    },
    Tracker {
        cabin: Option<[i32; 3]>,
        name: Option<&'a str>,
        badge: bool,
    },
}

impl NativeMissionHint<'_> {
    pub(crate) fn destination(&self) -> Option<[i32; 3]> {
        match self {
            Self::Animal { site, .. } => *site,
            Self::Horde { forest, .. } => *forest,
            Self::Tracker { cabin, .. } => *cabin,
            Self::Recruited | Self::Slain | Self::AnimalReady(_) => None,
        }
    }

    /// The chart has one spare row. Prefer a known destination, then a
    /// pending search, and finally a job that needs only a report.
    pub(crate) fn priority(&self) -> u8 {
        match self {
            Self::Recruited | Self::Slain | Self::AnimalReady(_) => 2,
            _ if self.destination().is_some() => 0,
            _ => 1,
        }
    }
}

impl Session<'_> {
    pub(crate) fn native_animal_job(&self, q: &Quest) -> Option<AnimalJob> {
        q.native_uid?;
        if !self.mission.bn_world()?.includes_native_animals() {
            return None;
        }
        match q.id.as_str() {
            "MISSION_ISHERWOOD_JESSE_1" => Some(AnimalJob::Wolves),
            "MISSION_ISHERWOOD_JESSE_2" => Some(AnimalJob::Unknown),
            "MISSION_ISHERWOOD_CLAIRE_3" => Some(AnimalJob::Cats),
            "MISSION_RESCUE_DOG" => Some(AnimalJob::Dog),
            _ => None,
        }
    }

    pub(crate) fn native_horde_job(&self, q: &Quest) -> bool {
        q.id == "MISSION_KILL_HORDE_MASTER"
            && q.native_uid.is_some()
            && self
                .mission
                .bn_world()
                .is_some_and(|save| save.includes_native_horde())
    }

    pub(crate) fn native_tracker_job(&self, q: &Quest) -> bool {
        q.id == "MISSION_RECRUIT_TRACKER"
            && q.native_uid.is_some()
            && self
                .mission
                .bn_world()
                .is_some_and(|save| save.includes_native_tracker())
    }

    pub(crate) fn native_mission_hint(&self, q: &Quest) -> Option<NativeMissionHint<'_>> {
        if q.status != QuestStatus::Active {
            return None;
        }
        let world = &self.mission.world;
        let uid = q.native_uid?;
        if let Some(job) = self.native_animal_job(q) {
            let progress = match world.native_objective(uid)? {
                NativeObjective::Ready => return Some(NativeMissionHint::AnimalReady(job)),
                NativeObjective::Hunt { slain, total } => Some((slain, total)),
                NativeObjective::Animal => None,
                _ => return None,
            };
            return Some(NativeMissionHint::Animal {
                job,
                site: world.native_animal_target(uid),
                progress,
            });
        }
        if self.native_horde_job(q) {
            return match world.native_objective(uid)? {
                NativeObjective::Ready => Some(NativeMissionHint::Slain),
                NativeObjective::Hunt { slain, total } => Some(NativeMissionHint::Horde {
                    forest: world.native_horde_target(uid),
                    name: world.native_horde_name(uid).unwrap_or("Demonic Soul"),
                    slain,
                    total,
                }),
                _ => None,
            };
        }
        if !self.native_tracker_job(q) {
            return None;
        }
        let actor = world.native_tracker(uid)?;
        if matches!(world.native_objective(uid), Some(NativeObjective::Ready)) {
            return Some(NativeMissionHint::Recruited);
        }
        let visible =
            actor.alive() && actor.zone == world.active_zone() && world.can_see(actor.position);
        Some(NativeMissionHint::Tracker {
            cabin: world.native_tracker_target(uid),
            name: visible.then_some(actor.name.as_str()),
            badge: visible
                && !actor.hostile
                && actor.quests().any(|job| {
                    job.id == "MISSION_JOIN_TRACKER" && job.status == QuestStatus::Offered
                }),
        })
    }
}
