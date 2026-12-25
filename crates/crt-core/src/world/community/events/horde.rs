//! A reserved BN job has no monsters until acceptance. Rebuild its roster
//! from the original forest and mapgen rolls before replaying migrations.
mod packs;
use super::super::{Community, NativeReport, NativeTarget, State};
use super::{EventState, Fingerprint, Goal, Phase, Quest, QuestStatus, Step, World};
use crate::{
    random::Random,
    world::{bn_save::choose_spawn, lifecycle::SlotRange},
    Catalog, Monster, Point, SpawnKind,
};
use anyhow::{ensure, Context, Result};
pub(in crate::world::community) use packs::{is_pack, CatTrip, OriginalCats, CATS};
pub use packs::{CatOutcome, CatReport};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const JOB: &str = "MISSION_KILL_HORDE_MASTER";
const STRIDE: usize = 1024;
const MAX_WAVES: usize = SlotRange::Hordes.size() / STRIDE;

#[derive(Debug, Serialize)]
pub(in crate::world::community) struct Site {
    zone: String,
    tile: [i32; 3],
    seed: u64,
    range: [u16; 2],
    roster: Vec<Birth>,
    leader: usize,
    name: Option<String>,
    proof: NativeTarget,
    // Computed from a fixed table, not from snapshot data. Preserve
    // the v173 fingerprint of a horde with a single leader.
    #[serde(skip)]
    slots: Blocks,
}

/// The spawn numbers of one job, a block of `stride` for each offer.
#[derive(Debug)]
struct Blocks {
    range: SlotRange,
    first: usize,
    stride: usize,
}

#[derive(Debug, Serialize)]
struct Birth {
    kind: String,
    at: Point,
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Book {
    rules: u64,
    waves: Vec<Wave>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Wave {
    uid: i32,
    at: u64,
}

impl EventState {
    fn horde_index(&self, uid: i32) -> Option<usize> {
        self.hordes
            .as_ref()?
            .waves
            .iter()
            .position(|w| w.uid == uid)
    }

    pub(super) fn has_horde(&self, uid: i32) -> bool {
        self.horde_index(uid).is_some()
    }

    pub(super) fn log_horde(&mut self, step: &Step) -> Result<()> {
        let Some(uid) = step.uid.filter(|_| {
            step.phase == Phase::Accept && (step.mission == JOB || is_pack(&step.mission))
        }) else {
            return Ok(());
        };
        ensure!(
            !self.has_horde(uid) && self.pack_job(uid).is_none(),
            "duplicate native horde"
        );
        let book = if step.mission == JOB {
            self.hordes.as_mut()
        } else {
            self.packs
                .as_mut()
                .and_then(|all| all.get_mut(&step.mission))
        }
        .context("native monster placements disabled")?;
        ensure!(book.waves.len() < MAX_WAVES, "too many native hordes");
        book.waves.push(Wave { uid, at: step.at });
        Ok(())
    }
}

impl Community {
    pub(in crate::world::community) fn target_in(
        &self,
        state: &State,
        uid: i32,
    ) -> Option<&NativeTarget> {
        match self.data.0.native_reports.get(&uid) {
            Some(NativeReport::Target(target)) => Some(target),
            Some(_) => None,
            None if state.events.as_ref()?.has_horde(uid) => Some(&self.horde_site.as_ref()?.proof),
            None => Some(
                &self
                    .pack_sites
                    .get(state.events.as_ref()?.pack_job(uid)?)?
                    .proof,
            ),
        }
    }
}

impl Site {
    fn read(world: &World<'_>, job: &str, tile: [i32; 3], seed: u64) -> Result<Option<Self>> {
        let [x, y, z] = tile;
        let Some((zone, map, base)) = world.visited_zones().find_map(|zone| {
            let map = world.zone_map(zone)?;
            let [ox, oy, oz] = map.native.as_ref()?.origin;
            let base = Point {
                x: u16::try_from(x.checked_mul(24)?.checked_sub(ox)?).ok()?,
                y: u16::try_from(y.checked_mul(24)?.checked_sub(oy)?).ok()?,
            };
            (z == 0 && z == oz && map.at(base).is_some()).then_some((zone, map, base))
        }) else {
            return Ok(None);
        };
        let data = map.catalog();
        let catalog = data.community_catalog()?;
        let Some(Goal::Assignment(task)) = catalog.missions().get(job).map(|d| &d.goal) else {
            return Ok(None);
        };
        let range = if packs::is_city(job) {
            // The imported city already selected a complete house.
            [0, u16::MAX]
        } else if let Some(range) = task.native_range {
            range
        } else {
            return Ok(None);
        };
        let [lo, hi] = range;
        let Some([px, py, _]) = world.map().absolute_position(world.player()) else {
            return Ok(None);
        };
        let distance = x
            .abs_diff(px.div_euclid(24))
            .max(y.abs_diff(py.div_euclid(24)));
        let Some(slots) = Blocks::for_job(job, task) else {
            return Ok(None);
        };
        if !(u32::from(lo)..=u32::from(hi)).contains(&distance) {
            return Ok(None);
        }
        let mut roster = Vec::new();
        let mut taken = BTreeSet::new();
        let mut leader = None;
        let mut name = None;
        let rolls = map.mission_spawns(task, seed)?;
        let mut placement = Random(seed ^ 0x686f_7264_655f_7879);
        // The horde marks one leader among escorts. Pack missions mark
        // every member of a single placement, including displaced actors.
        for roll in rolls {
            let group = roll.spawn;
            if group.kind != SpawnKind::Monster || !data.spawn_enabled(group.kind, &group.id) {
                continue;
            }
            let def = data
                .monster_definition(&group.id)
                .context("unknown horde monster")?;
            ensure!(
                def.hp > 0 && def.attack_cost > 0 && group.position.x < 24 && group.position.y < 24,
                "bad horde placement"
            );
            let anchor = Point {
                x: base.x + group.position.x,
                y: base.y + group.position.y,
            };
            for _ in 0..group.count {
                let open = |p: Point| {
                    !taken.contains(&p)
                        && (base.x..base.x + 24).contains(&p.x)
                        && (base.y..base.y + 24).contains(&p.y)
                        && world.spawn_square_free(zone, p)
                        && map.at(p).is_some_and(|cell| def.allows_water_depth(cell))
                };
                let position = choose_spawn(anchor, open, &mut placement);
                let Some(at) = position else { break };
                taken.insert(at);
                if job != JOB {
                    ensure!(roll.target, "unmarked mission pack");
                    leader = Some(0);
                } else if roll.target {
                    ensure!(
                        leader.replace(roster.len()).is_none(),
                        "multiple horde targets"
                    );
                    name = roll.name.map(str::to_owned);
                }
                roster.push(Birth {
                    kind: group.id.clone(),
                    at,
                });
            }
        }
        let Some(leader) = leader else {
            return Ok(None);
        };
        ensure!(roster.len() <= slots.stride, "oversized mission placement");
        let proof = if job == JOB {
            let origin = map
                .absolute_position(roster[leader].at)
                .context("horde target outside forest")?;
            NativeTarget::Hunt(vec![origin])
        } else {
            let origins = roster
                .iter()
                .map(|m| map.absolute_position(m.at).context("missing pack origin"))
                .collect::<Result<Vec<_>>>()?;
            if matches!(job, packs::CATS | packs::DOG) {
                NativeTarget::Animal(origins)
            } else {
                NativeTarget::HuntAny(origins)
            }
        };
        Ok(Some(Self {
            zone: zone.to_owned(),
            tile,
            seed,
            range,
            roster,
            leader,
            name,
            proof,
            slots,
        }))
    }

    fn wave_for_slot(&self, zone: &str, slot: usize) -> Option<usize> {
        let offset = slot.checked_sub(self.slots.first)?;
        (zone == self.zone && offset % self.slots.stride == self.leader)
            .then_some(offset / self.slots.stride)
    }

    fn actors<'a>(&self, data: &'a Catalog, index: usize) -> Result<Vec<Monster<'a>>> {
        ensure!(index < MAX_WAVES, "invalid horde index");
        self.roster
            .iter()
            .enumerate()
            .map(|(i, birth)| {
                let def = data
                    .monster_definition(&birth.kind)
                    .context("missing horde monster")?;
                let slot = self.slots.first + index * self.slots.stride + i;
                ensure!(
                    SlotRange::of(slot) == self.slots.range,
                    "mission monster {slot} has the number of another origin"
                );
                let seed = self.seed ^ 0x686f_7264_655f_6c74 ^ slot as u64;
                let mut actor = Monster::spawned(slot, birth.at, def, data, seed)?;
                actor.rescue_dog =
                    matches!(self.proof, NativeTarget::Animal(_)) && birth.kind == "mon_dog";
                Ok(actor)
            })
            .collect()
    }
}

fn place<'a>(actors: &mut Vec<Monster<'a>>, incoming: Vec<Monster<'a>>) -> Result<()> {
    let first = incoming.first().context("empty horde")?.spawn_index;
    let last = incoming.last().expect("nonempty").spawn_index;
    let index = actors.partition_point(|m| m.spawn_index < first);
    ensure!(
        actors.get(index).map_or(true, |m| m.spawn_index > last),
        "duplicate horde slot"
    );
    actors.splice(index..index, incoming);
    Ok(())
}

impl<'a> World<'a> {
    /// Only the original imported forest supplies the terrain and target.
    /// Menu inspection and combat never advance the placement stream.
    pub fn enable_native_horde(&mut self, forest: Option<[i32; 3]>, seed: u64) -> Result<()> {
        let site = forest
            .map(|tile| Site::read(self, JOB, tile, seed))
            .transpose()?
            .flatten();
        let mut hash = Fingerprint::new();
        hash.record(&(forest, seed, &site))?;
        let c = self.community.as_mut().context("community disabled")?;
        let events = c.state.events.as_mut().context("mission events disabled")?;
        ensure!(
            self.elapsed_moves == 0
                && events.history.is_empty()
                && events.tracker.is_some()
                && events.hordes.is_none(),
            "native hordes require a new campaign"
        );
        if site.is_some()
            && c.data
                .missions()
                .get(JOB)
                .is_some_and(|def| def.goal == Goal::Unsupported)
        {
            Arc::make_mut(&mut c.data.0)
                .missions
                .get_mut(JOB)
                .expect("validated horde")
                .goal = Goal::NativeReport;
        }
        c.horde_site = site.map(Arc::new);
        events.hordes = Some(Book {
            rules: hash.finish(),
            waves: vec![],
        });
        Ok(())
    }

    pub(in crate::world::community) fn spawn_offer_available(&self, job: &str, uid: i32) -> bool {
        let Some(c) = &self.community else {
            return false;
        };
        let Some(site) = c.spawn_site(job) else {
            return false;
        };
        !c.data.0.native_reports.contains_key(&uid)
            && c.state
                .events
                .as_ref()
                .and_then(|e| e.spawn_book(job))
                .is_some_and(|book| {
                    book.waves.len() < MAX_WAVES && !book.waves.iter().any(|w| w.uid == uid)
                })
            && site
                .roster
                .iter()
                .all(|m| self.spawn_square_free(&site.zone, m.at))
    }

    pub(in crate::world::community) fn issue_native_horde(&mut self, giver: u32) -> Result<()> {
        let Some((job, uid)) = self
            .npc(giver)
            .and_then(|n| n.quest.as_ref())
            .filter(|q| q.id == JOB || is_pack(&q.id))
            .and_then(|q| Some((q.id.as_str(), q.native_uid?)))
        else {
            return Ok(());
        };
        ensure!(
            self.spawn_offer_available(job, uid),
            "forest occupied or unavailable"
        );
        let c = self.community.as_ref().expect("native world");
        let site = c.spawn_site(job).expect("validated mission site");
        let index = c
            .state
            .events
            .as_ref()
            .and_then(|e| e.spawn_book(job))
            .expect("hordes enabled")
            .waves
            .len();
        let actors = site.actors(self.map.catalog(), index)?;
        let zone = site.zone.clone();
        #[cfg(feature = "lua")]
        for m in &actors {
            self.lua_actor_event(crate::mods::Event::Monster(m.kind.id(), false))?;
        }
        if zone == self.active_zone() {
            place(&mut self.zombies, actors)
        } else {
            let floor = self.zones.parked.get_mut(&zone).context("missing forest")?;
            place(&mut Arc::make_mut(floor).monsters, actors)
        }
    }

    pub(in crate::world) fn restore_native_hordes(
        &self,
        saved: Option<&State>,
        zones: &mut BTreeMap<&str, Self>,
        mut generated: usize,
    ) -> Result<usize> {
        let Some(saved) = saved else {
            return Ok(generated);
        };
        let Some(events) = saved.events.as_ref() else {
            ensure!(saved.cat_trips.is_empty(), "unexpected carrier");
            return Ok(generated);
        };
        for (job, book) in events.hordes.iter().map(|b| (JOB, b)).chain(
            events
                .packs
                .iter()
                .flatten()
                .map(|(job, b)| (job.as_str(), b)),
        ) {
            generated += self.restore_spawn_book(job, book, events, zones)?;
        }
        generated += self.restore_initial_cats(saved, zones)?;
        generated
            .checked_sub(self.restore_cat_trips(saved, zones)?)
            .context("incorrect carrier count")
    }

    fn restore_spawn_book(
        &self,
        job: &str,
        book: &Book,
        events: &EventState,
        zones: &mut BTreeMap<&str, Self>,
    ) -> Result<usize> {
        let c = self.community.as_ref().context("community disabled")?;
        ensure!(
            c.state
                .events
                .as_ref()
                .and_then(|e| e.spawn_book(job))
                .is_some_and(|initial| book.rules == initial.rules)
                && book.waves.len() <= MAX_WAVES
                && book
                    .waves
                    .iter()
                    .copied()
                    .eq(events.history.iter().filter_map(|event| {
                        (event.phase == Phase::Accept && event.mission == job).then_some(Wave {
                            uid: event.uid?,
                            at: event.at,
                        })
                    })),
            "changed horde rules"
        );
        if book.waves.is_empty() {
            return Ok(0);
        }
        let site = c.spawn_site(job).context("missing mission site")?;
        let floor = zones
            .get_mut(site.zone.as_str())
            .context("missing horde map")?;
        for (index, wave) in book.waves.iter().enumerate() {
            ensure!(
                wave.uid > 0
                    && wave.at < self.elapsed_moves
                    && !c.data.0.native_reports.contains_key(&wave.uid),
                "invalid horde receipt"
            );
            place(&mut floor.zombies, site.actors(self.map.catalog(), index)?)?;
        }
        Ok(book.waves.len() * site.roster.len())
    }

    fn assigned_leader(&self, job: &str, zone: &str, slot: usize) -> Option<(&Site, Wave)> {
        let c = self.community.as_ref()?;
        let site = c.spawn_site(job)?;
        let index = site.wave_for_slot(zone, slot)?;
        Some((
            site,
            *c.state.events.as_ref()?.spawn_book(job)?.waves.get(index)?,
        ))
    }

    pub(in crate::world::community) fn horde_leader_name(
        &self,
        zone: &str,
        slot: usize,
    ) -> Option<&str> {
        self.assigned_leader(JOB, zone, slot)?.0.name.as_deref()
    }

    pub(in crate::world) fn record_horde_kill(&mut self, actor: &Monster<'_>) {
        if let Some((uid, origin)) = self
            .community
            .as_ref()
            .and_then(|c| self.pack_tag(&c.state, self.active_zone(), actor))
        {
            self.record_native_kill(uid, origin);
            return;
        }
        let (zone, slot) = self.monster_origin(actor);
        let Some((site, wave)) = self.assigned_leader(JOB, zone, slot) else {
            return;
        };
        if let NativeTarget::Hunt(origins) = &site.proof {
            self.record_native_kill(wave.uid, origins[0]);
        }
    }

    fn active_horde(&self, uid: i32) -> Option<&Community> {
        self.npcs()
            .flat_map(|n| n.quests())
            .any(|q| q.native_uid == Some(uid) && q.id == JOB && q.status == QuestStatus::Active)
            .then_some(self.community.as_ref()?)
    }

    /// Use the actor's own BN name for imported targets, even if the
    /// current catalog has changed its original placement label.
    pub fn native_horde_name(&self, uid: i32) -> Option<&str> {
        let c = self.active_horde(uid)?;
        if c.state.events.as_ref()?.has_horde(uid) {
            return c.horde_site.as_ref()?.name.as_deref();
        }
        let NativeTarget::Hunt(origins) = self.target(uid)? else {
            return None;
        };
        self.monsters()
            .iter()
            .chain(self.zones.parked.values().flat_map(|z| &z.monsters))
            .find_map(|m| {
                let row = m.native.as_ref()?;
                let (owner, at) = row.mission?;
                (owner == uid && origins.contains(&at)).then_some(row.name.as_deref()?)
            })
    }

    /// A destination is exposed only after assignment, never on preview.
    pub fn native_horde_target(&self, uid: i32) -> Option<[i32; 3]> {
        let c = self.active_horde(uid)?;
        if let Some(at) = c.data.0.native_horde_destinations.get(&uid) {
            return Some(*at);
        }
        c.state.events.as_ref()?.horde_index(uid)?;
        Some(c.horde_site.as_ref()?.tile)
    }

    pub(in crate::world::community) fn validate_horde_kill(
        &self,
        saved: &State,
        q: &Quest,
        killed: Option<u64>,
    ) -> Result<()> {
        let Some(index) = q
            .native_uid
            .and_then(|uid| saved.events.as_ref()?.horde_index(uid))
        else {
            return Ok(());
        };
        let site = self
            .community
            .as_ref()
            .and_then(|c| c.horde_site.as_ref())
            .context("missing horde site")?;
        let slot = site.slots.first + index * site.slots.stride + site.leader;
        let mut living = false;
        let mut revived = false;
        for zone in self.visited_zones() {
            let actors = if zone == self.active_zone() {
                self.monsters()
            } else {
                &self.zones.parked[zone].monsters
            };
            for actor in actors {
                let (home, original) = self.monster_origin_in(zone, actor);
                if home == site.zone && original == slot {
                    ensure!(!living, "duplicate horde leader");
                    living = true;
                    revived = self.quest_revival(zone, actor.spawn_index);
                }
            }
        }
        ensure!(
            q.id == JOB
                && q.accepted_at.is_some()
                && killed.map_or(true, |when| q.accepted_at.is_some_and(|at| at <= when)
                    && saved.events.as_ref().is_some_and(|e| q
                        .native_uid
                        .is_some_and(|uid| e.no_earlier_report(uid, when))))
                && if killed.is_some() {
                    !living || revived
                } else {
                    q.status != QuestStatus::Active || living && !revived
                },
            "changed horde target death"
        );
        Ok(())
    }
}
