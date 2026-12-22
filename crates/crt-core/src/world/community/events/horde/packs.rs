//! Isherwood and city offers use the same BN placement, replay and actor rules as
//! the horde. Every member is tagged, but any one can satisfy the goal.
mod carrier;
mod city;
use super::{
    Blocks, Book, Community, EventState, Fingerprint, Goal, Monster, NativeTarget, Result, Site,
    SlotRange, State, World, JOB, MAX_WAVES, STRIDE,
};
use crate::world::community::{
    native::{JESSE_ONE, JESSE_TWO},
    Assignment, Gift, Objective,
};
use anyhow::{ensure, Context};
pub use carrier::{CatOutcome, CatReport};
pub(in crate::world::community) use carrier::{CatTrip, OriginalCats};
use std::{collections::BTreeMap, sync::Arc};

pub(in crate::world::community) const CATS: &str = "MISSION_ISHERWOOD_CLAIRE_3";
pub(super) const DOG: &str = "MISSION_RESCUE_DOG";
const MOTHER: &str = "MISSION_KILL_ZOMBIE_MOM";
// Indices are persistent slot ranges. Append new jobs without renumbering.
const JOBS: [&str; 5] = [JESSE_ONE, JESSE_TWO, CATS, DOG, MOTHER];

enum Group {
    Isherwood,
    City(Option<String>),
}

pub(super) fn is_city(job: &str) -> bool {
    matches!(job, DOG | MOTHER)
}
// Every mission definition has its own part of the range.
const START: usize = SlotRange::Packs.start();
const PACK_SIZE: usize = 32;
const _: () = assert!(JOBS.len() * MAX_WAVES * PACK_SIZE <= SlotRange::Packs.size());

pub(in crate::world::community) fn is_pack(job: &str) -> bool {
    JOBS.contains(&job)
}

impl Blocks {
    pub(super) fn for_job(job: &str, task: &Assignment) -> Option<Self> {
        if job == JOB {
            return (task.map == "forest").then_some(Self {
                range: SlotRange::Hordes,
                first: SlotRange::Hordes.start(),
                stride: STRIDE,
            });
        }
        let index = JOBS.iter().position(|id| *id == job)?;
        let valid = match (&task.action, job) {
            (Objective::Hunt { all: false, .. }, JESSE_ONE | JESSE_TWO) => {
                task.map == "forest_thick"
            }
            (Objective::Rescue { .. }, CATS) => task.map == "cabin_isherwood",
            (
                Objective::Rescue {
                    monster,
                    tool,
                    pack: [1, 1],
                },
                DOG,
            ) => task.map == "house_01" && monster == "mon_dog" && tool == "dog_whistle",
            (
                Objective::Hunt {
                    monster,
                    pack: [1, 1],
                    all: false,
                    ..
                },
                MOTHER,
            ) => task.map == "house_01" && monster == "mon_zombie",
            _ => false,
        };
        valid.then_some(Self {
            range: SlotRange::Packs,
            first: START + index * MAX_WAVES * PACK_SIZE,
            stride: PACK_SIZE,
        })
    }
}

impl EventState {
    pub(super) fn spawn_book(&self, job: &str) -> Option<&Book> {
        if job == JOB {
            self.hordes.as_ref()
        } else {
            self.packs.as_ref()?.get(job)
        }
    }

    pub(in crate::world::community::events) fn pack_job(&self, uid: i32) -> Option<&str> {
        self.packs.as_ref()?.iter().find_map(|(job, book)| {
            book.waves
                .iter()
                .any(|w| w.uid == uid)
                .then_some(job.as_str())
        })
    }
}

impl Community {
    pub(super) fn spawn_site(&self, job: &str) -> Option<&Site> {
        if job == JOB {
            self.horde_site.as_deref()
        } else {
            self.pack_sites.get(job).map(AsRef::as_ref)
        }
    }

    pub(in crate::world::community) fn pack_destination(&self, uid: i32) -> Option<[i32; 3]> {
        let job = self.state.events.as_ref()?.pack_job(uid)?;
        Some(self.pack_sites.get(job)?.tile)
    }
}

impl World<'_> {
    pub(in crate::world::community) fn native_packs_enabled(&self) -> bool {
        self.community
            .as_ref()
            .and_then(|c| c.state.events.as_ref())
            .is_some_and(|e| e.packs.is_some())
    }

    /// Use only complete areas selected by the original BN import. A
    /// missing site leaves its offer visible without fabricating terrain.
    pub fn enable_native_packs(
        &mut self,
        sites: BTreeMap<String, [i32; 3]>,
        seed: u64,
    ) -> Result<()> {
        self.prepare_packs(sites, seed, Group::Isherwood)
    }

    fn prepare_packs(
        &mut self,
        sites: BTreeMap<String, [i32; 3]>,
        seed: u64,
        group: Group,
    ) -> Result<()> {
        let city = matches!(group, Group::City(_));
        let city_rules = if let Group::City(name) = &group {
            ensure!(
                name.as_ref().map_or(true, |n| !n.trim().is_empty()
                    && n != "NONE"
                    && n.len() <= 256
                    && !n.chars().any(char::is_control)),
                "invalid mission name"
            );
            let mut hash = Fingerprint::new();
            hash.record(&(seed, &sites, name))?;
            Some(hash.finish())
        } else {
            None
        };
        let mut resolved = BTreeMap::new();
        let mut books = BTreeMap::new();
        for (job, tile) in sites {
            ensure!(is_city(&job) == city, "wrong assignment group");
            let index = JOBS
                .iter()
                .position(|id| *id == job)
                .context("unknown native pack")?;
            let stream = seed ^ 0x7061_636b_5f62_6e00 ^ index as u64;
            let Some(mut site) = Site::read(self, &job, tile, stream)? else {
                continue;
            };
            if job == MOTHER {
                let Group::City(Some(name)) = &group else {
                    continue;
                };
                site.name = Some(name.clone());
            }
            let mut hash = Fingerprint::new();
            hash.record(&(&job, &site))?;
            books.insert(
                job.clone(),
                Book {
                    rules: hash.finish(),
                    waves: vec![],
                },
            );
            resolved.insert(job, Arc::new(site));
        }
        let c = self.community.as_mut().context("community disabled")?;
        let e = c.state.events.as_mut().context("mission events disabled")?;
        ensure!(
            self.elapsed_moves == 0
                && e.history.is_empty()
                && e.hordes.is_some()
                && e.packs.is_some() == city
                && e.city_rules.is_none()
                && c.data.0.native_animals,
            "native packs require a new campaign"
        );
        for job in resolved.keys() {
            let def = Arc::make_mut(&mut c.data.0)
                .missions
                .get_mut(job)
                .expect("validated pack");
            if def.goal == Goal::Unsupported {
                def.goal = Goal::NativeReport;
            }
            // place_dog is a C++ start function and has no JSON item effect.
            if job == DOG && !def.supplies.iter().any(|g| g.item == "dog_whistle") {
                def.supplies.push(Gift {
                    item: "dog_whistle".into(),
                    count: 1,
                    container: None,
                });
            }
        }
        c.pack_sites.extend(resolved);
        e.packs.get_or_insert_with(BTreeMap::new).extend(books);
        e.city_rules = city_rules;
        Ok(())
    }

    /// A visitor carries the source slot even after crossing an area
    /// boundary. Never identify targets from their current position or kind.
    pub(super) fn pack_tag(
        &self,
        saved: &State,
        zone: &str,
        m: &Monster<'_>,
    ) -> Option<(i32, [i32; 3])> {
        let (home, slot) = self.monster_origin_in(zone, m);
        let offset = slot.checked_sub(START)?;
        let job = JOBS.get(offset / (MAX_WAVES * PACK_SIZE))?;
        let site = self.community.as_ref()?.pack_sites.get(*job)?;
        if self.quest_revival(zone, m.spawn_index) {
            return None;
        }
        let i = slot.checked_sub(site.slots.first)?;
        let wave = saved
            .events
            .as_ref()?
            .spawn_book(job)?
            .waves
            .get(i / PACK_SIZE)?;
        let source = saved
            .cat_trips
            .get(&wave.uid)
            .and_then(|t| t.destination(slot))
            .unwrap_or(&site.zone);
        if home != source {
            return None;
        }
        let (NativeTarget::HuntAny(origins) | NativeTarget::Animal(origins)) = &site.proof else {
            return None;
        };
        Some((wave.uid, *origins.get(i % PACK_SIZE)?))
    }

    pub(in crate::world::community) fn animal_tag(
        &self,
        saved: &State,
        zone: &str,
        m: &Monster<'_>,
    ) -> Option<(i32, [i32; 3])> {
        m.native
            .as_ref()
            .and_then(|n| n.mission)
            .or_else(|| self.pack_tag(saved, zone, m))
    }
}
