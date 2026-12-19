//! Share mission progress and verified destinations between the BN map,
//! selected journal slot and command-line view.
use super::Session;
use crt_core::community::{NativeObjective, Npc, Quest, QuestStatus};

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
    MotherSlain,
    Mother {
        site: Option<[i32; 3]>,
        city_center: bool,
        name: Option<&'a str>,
        slain: usize,
        total: usize,
    },
    AnimalReady(AnimalJob),
    DogEscort,
    CatApproach,
    CatCarrier {
        cage: u64,
        carried: bool,
    },
    CatAction {
        release: bool,
    },
    Animal {
        job: AnimalJob,
        site: Option<[i32; 3]>,
        progress: Option<(usize, usize)>,
        city_center: bool,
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
            Self::Animal { site, .. } | Self::Mother { site, .. } => *site,
            Self::Horde { forest, .. } => *forest,
            Self::Tracker { cabin, .. } => *cabin,
            Self::Recruited
            | Self::Slain
            | Self::MotherSlain
            | Self::AnimalReady(_)
            | Self::DogEscort
            | Self::CatApproach
            | Self::CatAction { .. }
            | Self::CatCarrier { .. } => None,
        }
    }

    /// Use the chart's single spare row for a nearby rescue action or
    /// a known destination before showing a search or a pending report.
    pub(crate) fn priority(&self) -> u8 {
        match self {
            Self::CatAction { .. }
            | Self::CatCarrier { .. }
            | Self::DogEscort
            | Self::CatApproach => 0,
            Self::Recruited | Self::Slain | Self::MotherSlain | Self::AnimalReady(_) => 2,
            _ if self.destination().is_some() => 0,
            _ => 1,
        }
    }
}

impl crate::mission::Mission<'_> {
    /// A pending console has first use of the field key, even if the
    /// survivor is also carrying a cat beside the quest giver.
    pub(crate) fn cat_action(&self) -> Option<(i32, crt_core::Point, bool)> {
        self.cat_action_in(None)
    }

    pub(crate) fn choosing_cat_direction(&self) -> bool {
        self.world.native_cat_capture_enabled() && self.cat_action().is_some()
    }

    pub(crate) fn cat_action_in(
        &self,
        direction: Option<crt_core::Direction>,
    ) -> Option<(i32, crt_core::Point, bool)> {
        let action = match direction {
            Some(dir) => self.world.native_cat_action_in(dir)?,
            None => self.world.native_cat_action()?,
        };
        self.world.native_console().is_none().then_some(action)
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

    pub(crate) fn native_city_job(&self, q: &Quest) -> bool {
        matches!(
            q.id.as_str(),
            "MISSION_RESCUE_DOG" | "MISSION_KILL_ZOMBIE_MOM"
        ) && q.native_uid.is_some()
            && self
                .mission
                .bn_world()
                .is_some_and(|save| save.includes_native_city())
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

    pub(crate) fn native_mission_hint(
        &self,
        giver: &Npc,
        q: &Quest,
    ) -> Option<NativeMissionHint<'_>> {
        if q.status != QuestStatus::Active {
            return None;
        }
        let world = &self.mission.world;
        let uid = q.native_uid?;
        let city_site = || {
            let site = world.native_city_target(uid);
            let center = site.is_some_and(|tile| {
                self.mission
                    .bn_world()
                    .is_some_and(|save| !save.native_city_house(tile))
            });
            (site, center)
        };
        if let Some(job) = self.native_animal_job(q) {
            if matches!(job, AnimalJob::Cats) {
                if let Some((_, _, release)) = self.mission.cat_action().filter(|t| t.0 == uid) {
                    // Taking the cat out is now possible on the road, and
                    // recapture is possible at home. Keep the map focused
                    // on the next step that advances the rescue.
                    if !world.native_cat_capture_enabled()
                        || release == (giver.zone == world.active_zone())
                    {
                        return Some(NativeMissionHint::CatAction { release });
                    }
                }
                if let Some(cage) = world.native_cat_cage(uid) {
                    return Some(NativeMissionHint::CatCarrier {
                        cage,
                        carried: world
                            .instance(cage)
                            .is_some_and(|item| item.position.is_none()),
                    });
                }
            }
            let progress = match world.native_objective(uid)? {
                NativeObjective::Ready
                    if matches!(job, AnimalJob::Cats)
                        && giver.zone != world.active_zone()
                        && self.mission.bn_world()?.includes_native_carriers() =>
                {
                    return Some(NativeMissionHint::CatApproach);
                }
                NativeObjective::Ready
                    if matches!(job, AnimalJob::Dog)
                        && giver.zone != world.active_zone()
                        && self.mission.bn_world()?.includes_native_dogs() =>
                {
                    return Some(NativeMissionHint::DogEscort);
                }
                NativeObjective::Ready => return Some(NativeMissionHint::AnimalReady(job)),
                NativeObjective::Hunt { slain, total } => Some((slain, total)),
                NativeObjective::Animal => None,
                _ => return None,
            };
            let (site, city_center) = if self.native_city_job(q) {
                city_site()
            } else {
                (world.native_animal_target(uid), false)
            };
            return Some(NativeMissionHint::Animal {
                job,
                site,
                city_center,
                progress,
            });
        }
        if self.native_city_job(q) {
            // The rescue dog was handled above. An imported mother may
            // already have evolved, so use the mission UID for her name.
            return match world.native_objective(uid)? {
                NativeObjective::Ready => Some(NativeMissionHint::MotherSlain),
                NativeObjective::Hunt { slain, total } => {
                    let (site, city_center) = city_site();
                    Some(NativeMissionHint::Mother {
                        site,
                        city_center,
                        name: world.native_mother_name(uid),
                        slain,
                        total,
                    })
                }
                _ => None,
            };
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
