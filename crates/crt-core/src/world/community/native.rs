//! Live targets from a BN import. A marker is never an interaction. The
//! original object or actor must participate in the normal gameplay action.
use super::{
    distance, Duty, FieldProgress, NativeReport, Npc, PersonGoal, Quest, QuestEvidence,
    QuestStatus, State, World,
};
use crate::{world::gates, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod animals;
pub(super) use animals::{jesse_followup, JESSE_ONE, JESSE_TWO};

type Abs = [i32; 3];

/// A pending native objective for the selected journal slot. Omit absolute
/// coordinates here because the survivor may not have seen the target yet.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeObjective<'a> {
    Ready,
    File(&'a str),
    Travel { terrain: Option<&'a str> },
    Hunt { slain: usize, total: usize },
    Animal,
    Person { action: PersonGoal, name: &'a str },
    Power,
    Repeater,
}

#[derive(Clone, Debug, Serialize)]
pub(in crate::world) enum NativeTarget {
    Parcel {
        file: String,
        consoles: Vec<Abs>,
    },
    Hunt(Vec<Abs>),
    /// BN's singular kill goal may tag an entire pack. Its first death
    /// finishes the objective without awarding extra quest progress.
    HuntAny(Vec<Abs>),
    Animal(Vec<Abs>),
    Talk(i32),
    Eliminate(i32),
    Recruit(i32),
    Console {
        install: bool,
        consoles: Vec<Abs>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Action {
    when: u64,
    event: Event,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Event {
    Killed(Abs),
    Found(Abs),
    Spoke(u32),
    Activated { at: Abs, part: Option<u64> },
    Downloaded { at: Abs, drive: u64 },
    Delivered(Vec<u64>),
    Analysis(u64),
}

pub(super) fn resident(n: &Npc, id: i32) -> bool {
    n.native_contact.is_some()
        && n.template
            .strip_prefix("bn_resident_")
            .and_then(|s| s.parse::<i32>().ok())
            == Some(id)
}

/// Drop the record of data that went with a destroyed drive, for the
/// assignments in `active` only.
pub(super) fn forget_download(
    logs: &mut BTreeMap<i32, Vec<Action>>,
    active: &BTreeSet<i32>,
    drive: u64,
) {
    logs.retain(|uid, log| {
        log.retain(|a| {
            !active.contains(uid)
                || !matches!(a.event, Event::Downloaded { drive: d, .. } if d == drive)
        });
        !log.is_empty()
    });
}

fn actions(s: &State, uid: i32) -> &[Action] {
    s.native_actions.get(&uid).map_or(&[], Vec::as_slice)
}

fn download(log: &[Action]) -> Option<u64> {
    log.iter().find_map(|a| match a.event {
        Event::Downloaded { drive, .. } => Some(drive),
        _ => None,
    })
}

impl World<'_> {
    pub(super) fn target(&self, uid: i32) -> Option<&NativeTarget> {
        let c = self.community.as_ref()?;
        c.target_in(&c.state, uid)
    }

    fn jobs(&self) -> impl Iterator<Item = (i32, &Quest, &NativeTarget)> {
        self.npcs().flat_map(|n| n.quests()).filter_map(|q| {
            let uid = q.native_uid?;
            (q.status == QuestStatus::Active).then_some((uid, q, self.target(uid)?))
        })
    }

    pub fn native_objective(&self, uid: i32) -> Option<NativeObjective<'_>> {
        use NativeObjective as O;
        use NativeTarget::*;
        if let Some(n) = self.native_tracker(uid) {
            return Some(if n.alive() && n.duty == Duty::Follow {
                O::Ready
            } else {
                O::Person {
                    action: PersonGoal::Recruit,
                    name: &n.name,
                }
            });
        }
        let Some((_, _, target)) = self.jobs().find(|(id, _, _)| *id == uid) else {
            // An additional offer is never the primary quest slot. Check
            // its own item or counter instead of the completed parent's.
            let q = self
                .npcs()
                .flat_map(Npc::quests)
                .find(|q| q.native_uid == Some(uid) && q.status == QuestStatus::Active)?;
            if matches!(
                self.community.as_ref()?.data.0.native_reports.get(&uid),
                Some(NativeReport::Step)
            ) {
                return Some(O::Ready);
            }
            if let Some(proof @ NativeReport::Visit { terrain, .. }) =
                self.community.as_ref()?.data.0.native_reports.get(&uid)
            {
                return Some(if proof.at(self.map().absolute_position(self.player())?) {
                    O::Ready
                } else {
                    O::Travel {
                        terrain: terrain.as_deref(),
                    }
                });
            }
            let def = self.mission_definition(&q.id)?;
            let day_goal =
                matches!(def.goal, super::Goal::Days(_)) && self.in_wave(gates::NPC_MISSION_DAYS);
            if q.followup_of.is_none() && !self.native_analysis(q) && !day_goal {
                return None;
            }
            let ready = match &def.goal {
                _ if self.native_analysis(q) => self.analysis_drive().is_some(),
                super::Goal::Item { item, count: 1 } => self.can_hand_in_object(item),
                super::Goal::KillSpecies(_) | super::Goal::KillType(_) => q.kills >= def.kills,
                super::Goal::Days(days) => self.quest_days() >= u64::from(*days),
                _ => false,
            };
            return ready.then_some(O::Ready);
        };
        if self.native_ready(uid, target) {
            return Some(O::Ready);
        }
        let person = |id, action| {
            let name = &self.npcs().find(|n| resident(n, id))?.name;
            Some(O::Person { action, name })
        };
        match target {
            Parcel { file, .. } => Some(O::File(file)),
            Hunt(origins) => Some(O::Hunt {
                slain: self.recorded(uid).len(),
                total: origins.len(),
            }),
            HuntAny(_) => Some(O::Hunt { slain: 0, total: 1 }),
            Animal(_) => Some(O::Animal),
            Talk(id) => person(*id, PersonGoal::Talk),
            Recruit(id) => person(*id, PersonGoal::Recruit),
            Eliminate(id) => person(*id, PersonGoal::Eliminate),
            Console { install: true, .. } => Some(O::Repeater),
            Console { install: false, .. } => Some(O::Power),
        }
    }

    fn recorded(&self, uid: i32) -> &[Action] {
        self.community
            .as_ref()
            .map_or(&[], |c| actions(&c.state, uid))
    }

    fn record(&mut self, uid: i32, event: Event) {
        self.community
            .as_mut()
            .expect("native job")
            .state
            .native_actions
            .entry(uid)
            .or_default()
            .push(Action {
                when: self.elapsed_moves,
                event,
            });
    }

    fn original_file(&self, uid: i32, file: &str, id: u64) -> Option<crate::Item> {
        self.items
            .native_tags
            .get(&id)?
            .iter()
            .find_map(|&(owner, kind, host)| {
                (owner == uid && self.item_id(kind) == file).then_some(host)
            })
    }

    fn files(&self, uid: i32, file: &str) -> Vec<u64> {
        let downloaded = download(self.recorded(uid));
        self.instances()
            .filter(|it| {
                it.position.is_none()
                    && (self
                        .original_file(uid, file, it.id)
                        .is_some_and(|host| self.can_become(host, it.kind))
                        || (downloaded == Some(it.id) && self.item_id(it.kind) == "usb_drive"))
            })
            .map(|it| it.id)
            .collect()
    }

    pub(super) fn native_analysis(&self, q: &Quest) -> bool {
        self.items.analysis_files.is_some()
            && q.native_uid.is_some()
            && q.id == super::hospital::JOB
    }

    fn remaining_files(&self, id: u64) -> bool {
        let Some(&(_, count)) = self.items.analysis_files.as_ref().and_then(|f| f.get(&id)) else {
            return false;
        };
        let used = self
            .community
            .iter()
            .flat_map(|c| c.state.native_actions.values().flatten())
            .filter(|a| {
                matches!(a.event, Event::Analysis(drive) if self.medium(drive) == self.medium(id))
            })
            .count();
        used < usize::from(count)
    }

    fn analysis_drive(&self) -> Option<u64> {
        self.items
            .analysis_files
            .as_ref()?
            .iter()
            .find_map(|(&id, &(host, _))| {
                let item = self.instance(id)?;
                (item.position.is_none()
                    && self.can_become(host, item.kind)
                    && self.remaining_files(id))
                .then_some(id)
            })
    }

    pub(super) fn report_analysis(&mut self, uid: i32) -> Result<()> {
        let drive = self
            .analysis_drive()
            .context("carry the original blood analysis file")?;
        self.record(uid, Event::Analysis(drive));
        Ok(())
    }

    /// Whether a drive holds a file that somebody still waits for. CRT keeps
    /// no file inside the item, only these records of who wrote where.
    pub(in crate::world) fn has_recording(&self, drive: u64) -> bool {
        if self.remaining_files(drive) {
            return true;
        }
        let Some(c) = &self.community else {
            return false;
        };
        // A report empties the drives that were handed in, and no others.
        let delivered = |log: &[Action]| {
            log.iter()
                .any(|a| matches!(&a.event, Event::Delivered(ids) if ids.contains(&drive)))
        };
        let tagged = self.items.native_tags.get(&drive);
        tagged.is_some_and(|tags| {
            tags.iter()
                .any(|&(uid, ..)| !delivered(actions(&c.state, uid)))
        }) || c
            .state
            .native_actions
            .values()
            .any(|log| download(log) == Some(drive) && !delivered(log))
            || c.state
                .hospital
                .as_ref()
                .is_some_and(|p| p.download.as_ref().is_some_and(|d| d.drive == drive))
            || c.state.npcs.iter().flat_map(Npc::quests).any(|q| {
                matches!(&q.evidence, Some(QuestEvidence::Field {
                    progress: FieldProgress::Terminal { download: Some(d) }, ..
                }) if d.drive == drive)
            })
    }

    /// A drive is gone before its file was handed in. Take back the record of
    /// the download, so that the console offers the file again. An imported
    /// analysis file cannot come back: CRT has no blood analysis yet.
    pub(in crate::world) fn forget_recording(&mut self, drive: u64) {
        let Some(c) = &mut self.community else {
            return;
        };
        c.state.native_actions.retain(|_, log| {
            if !log.iter().any(|a| matches!(a.event, Event::Delivered(_))) {
                log.retain(
                    |a| !matches!(a.event, Event::Downloaded { drive: d, .. } if d == drive),
                );
            }
            !log.is_empty()
        });
        if let Some(p) = &mut c.state.hospital {
            p.forget_download(drive);
        }
        for q in c.state.npcs.iter_mut().flat_map(Npc::quests_mut) {
            if matches!(&q.evidence, Some(QuestEvidence::Field {
                progress: FieldProgress::Terminal { download: Some(d) }, ..
            }) if d.drive == drive)
            {
                q.evidence = None;
            }
        }
    }

    /// The records of a BN parcel job, for tests of what is on a drive.
    #[cfg(test)]
    pub(super) fn record_parcel(&mut self, uid: i32, downloaded: Option<u64>, handed_in: &[u64]) {
        if let Some(drive) = downloaded {
            let at = [0; 3];
            self.record(uid, Event::Downloaded { at, drive });
        }
        if !handed_in.is_empty() {
            self.record(uid, Event::Delivered(handed_in.to_vec()));
        }
    }

    /// Physical storage devices containing this survivor's outstanding files.
    pub fn native_mission_files(&self) -> Vec<(i32, u64, &str)> {
        self.jobs()
            .flat_map(|(uid, _, t)| {
                let NativeTarget::Parcel { file, .. } = t else {
                    return Vec::new();
                };
                self.files(uid, file)
                    .into_iter()
                    .map(|id| (uid, id, file.as_str()))
                    .collect()
            })
            .chain(self.npcs().flat_map(Npc::quests).filter_map(|q| {
                if q.status != QuestStatus::Active || !self.native_analysis(q) {
                    return None;
                }
                Some((q.native_uid?, self.analysis_drive()?, super::ANALYSIS_FILE))
            }))
            .collect()
    }

    pub(super) fn native_ready(&self, uid: i32, t: &NativeTarget) -> bool {
        use NativeTarget::*;
        let log = self.recorded(uid);
        match t {
            Parcel { file, .. } => !self.files(uid, file).is_empty(),
            Hunt(origins) => log.len() == origins.len(),
            HuntAny(_) => !log.is_empty(),
            Animal(origins) => self.present_animal(uid, origins).is_some(),
            Talk(_) | Console { .. } => !log.is_empty(),
            Eliminate(id) => self.npcs().any(|n| resident(n, *id) && !n.alive()),
            Recruit(id) => self
                .npcs()
                .any(|n| resident(n, *id) && n.alive() && n.duty == Duty::Follow),
        }
    }

    pub(super) fn report_native(&mut self, giver: u32) -> Result<()> {
        ensure!(
            self.native_report_ready(giver),
            "BN mission objective not reached"
        );
        let uid = self
            .npc(giver)
            .and_then(|n| n.quest.as_ref())
            .and_then(|q| q.native_uid)
            .context("unknown BN mission")?;
        if let Some(NativeTarget::Animal(origins)) = self.target(uid) {
            if self.animal_records() {
                let at = self
                    .present_animal(uid, origins)
                    .context("missing BN mission animal")?;
                self.record(uid, Event::Found(at));
            }
        }
        if let Some(NativeTarget::Parcel { file, .. }) = self.target(uid) {
            let ids = self.files(uid, file);
            let loose: Vec<_> = ids
                .iter()
                .copied()
                .filter(|&id| {
                    self.instance(id)
                        .is_some_and(|it| self.item_id(it.kind) == file)
                })
                .collect();
            for id in loose {
                self.dismiss_item(id);
            }
            self.record(uid, Event::Delivered(ids));
        }
        Ok(())
    }

    pub(super) fn native_talk(&self, id: u32) -> Option<i32> {
        let n = self.npc(id)?;
        self.jobs().find_map(|(uid,_,t)|matches!(t,NativeTarget::Talk(who) if resident(n,*who) && self.recorded(uid).is_empty()).then_some(uid))
    }

    pub(super) fn confirm_native_talk(&mut self, uid: i32, id: u32) {
        self.record(uid, Event::Spoke(id));
    }

    pub(in crate::world) fn record_native_kill(&mut self, uid: i32, origin: Abs) {
        let Some((_, _, t)) = self.jobs().find(|(id, _, _)| *id == uid) else {
            return;
        };
        match t {
            NativeTarget::Hunt(origins)
                if origins.contains(&origin)
                    && !self
                        .recorded(uid)
                        .iter()
                        .any(|a| matches!(a.event,Event::Killed(p) if p==origin)) =>
            {
                self.record(uid, Event::Killed(origin));
            }
            NativeTarget::HuntAny(origins)
                if origins.contains(&origin) && self.recorded(uid).is_empty() =>
            {
                self.record(uid, Event::Killed(origin));
            }
            NativeTarget::Animal(origins) if origins.contains(&origin) => {
                if self.animal_records() {
                    self.record(uid, Event::Killed(origin));
                }
                for n in &mut self.community.as_mut().expect("native job").state.npcs {
                    if let Some(q) = n.quests_mut().find(|q| q.native_uid == Some(uid)) {
                        q.status = QuestStatus::Failed;
                    }
                }
            }
            _ => {}
        }
    }

    fn console_point(&self, p: Abs) -> Option<Point> {
        let [x, y, z] = self.map.native.as_ref()?.origin;
        if p[2] != z {
            return None;
        }
        let at = Point {
            x: p[0].checked_sub(x)?.try_into().ok()?,
            y: p[1].checked_sub(y)?.try_into().ok()?,
        };
        (self.map.at(at)?.terrain.id == "t_console").then_some(at)
    }

    /// Closest imported console on this floor that still has an available step.
    pub fn native_console(&self) -> Option<(i32, &str, Point)> {
        self.jobs()
            .flat_map(|(uid, q, t)| {
                let sites: &[Abs] = match t {
                    NativeTarget::Parcel { file, consoles }
                        if self.recorded(uid).is_empty() && self.files(uid, file).is_empty() =>
                    {
                        consoles
                    }
                    NativeTarget::Console { consoles, .. } if self.recorded(uid).is_empty() => {
                        consoles
                    }
                    _ => &[],
                };
                sites
                    .iter()
                    .filter_map(move |&p| Some((uid, q.id.as_str(), self.console_point(p)?)))
            })
            .min_by_key(|(_, _, p)| distance(self.player, *p))
    }

    pub(super) fn activate_native_console(&mut self) -> Result<()> {
        let (uid, _, p) = self.native_console().context("no BN mission console")?;
        self.ensure_focus()?;
        ensure!(
            distance(self.player, p) == 1,
            "stand beside the mission console"
        );
        let at = self
            .map
            .absolute_position(p)
            .context("missing BN console position")?;
        let event = match self.target(uid).context("missing BN task")? {
            NativeTarget::Parcel { .. } => {
                let occupied = self.native_mission_files();
                let drive = self
                    .instances()
                    .find(|it| {
                        self.trader_item(it.id) == Some("usb_drive")
                            && !self.remaining_files(it.id)
                            && !occupied.iter().any(|&(_, id, _)| id == it.id)
                    })
                    .context("carry an empty USB drive")?
                    .id;
                Event::Downloaded { at, drive }
            }
            NativeTarget::Console { install, .. } => {
                let part = if *install {
                    let id = self
                        .instances()
                        .find(|it| self.trader_item(it.id) == Some("radio_repeater_mod"))
                        .context("carry a repeater mod")?
                        .id;
                    self.remove_sale(id)?;
                    Some(id)
                } else {
                    None
                };
                Event::Activated { at, part }
            }
            _ => anyhow::bail!("not a BN console task"),
        };
        self.record(uid, event);
        Ok(())
    }
}

impl World<'_> {
    /// Replay only the bounded native steps. Original actor tags, exact
    /// submap console positions and physical IDs come from the fresh import.
    pub(super) fn validate_native_actions(&self, saved: &State) -> Result<()> {
        use NativeTarget::*;
        let c = self.community.as_ref().context("community disabled")?;
        let unique = saved
            .npcs
            .iter()
            .flat_map(Npc::quests)
            .filter(|q| {
                self.native_analysis(q)
                    || q.native_uid
                        .is_some_and(|uid| c.target_in(saved, uid).is_some())
            })
            .filter_map(|q| q.native_uid)
            .collect::<BTreeSet<_>>();
        ensure!(
            saved
                .native_actions
                .iter()
                .all(|(uid, events)| !events.is_empty() && unique.contains(uid)),
            "orphan BN mission events"
        );
        let mut analyses = std::collections::BTreeMap::new();
        let mut consumed = BTreeSet::new();
        let mut occupied = BTreeSet::new();
        let mut kills = 0usize;
        for (giver, q) in saved
            .npcs
            .iter()
            .flat_map(|n| n.quests().map(move |q| (n.id, q)))
        {
            let Some(uid) = q.native_uid else { continue };
            let log = actions(saved, uid);
            if self.native_analysis(q) {
                let valid = match log {
                    [] => q.status != QuestStatus::Completed,
                    [Action {
                        event: Event::Analysis(id),
                        when,
                    }] => {
                        let &(host, count) = self
                            .items
                            .analysis_files
                            .as_ref()
                            .and_then(|f| f.get(id))
                            .context("unknown BN analysis medium")?;
                        let used = analyses.entry(self.medium(*id)).or_insert(0usize);
                        *used += 1;
                        q.status == QuestStatus::Completed
                            && *used <= usize::from(count)
                            && self
                                .instance(*id)
                                .map_or(true, |it| self.can_become(host, it.kind))
                            && saved
                                .events
                                .as_ref()
                                .is_some_and(|e| e.reported_at(uid, *when))
                    }
                    _ => false,
                };
                ensure!(valid, "invalid BN analysis delivery");
                continue;
            }
            let Some(t) = c.target_in(saved, uid) else {
                continue;
            };
            ensure!(
                log.iter().all(|a| a.when <= self.elapsed_moves
                    && q.deadline.map_or(true, |end| a.when <= end))
                    && log.windows(2).all(|a| a[0].when <= a[1].when),
                "invalid BN action clock"
            );
            let claimed = saved.claimed(giver, q, true);
            let done = q.status == QuestStatus::Completed && !claimed;
            let valid = match t {
                Hunt(origins) => {
                    self.validate_horde_kill(saved, q, log.first().map(|a| a.when))?;
                    let mut seen = BTreeSet::new();
                    kills += log.len();
                    (!done || log.len() == origins.len())
                        && (!claimed || log.len() < origins.len())
                        && log.iter().all(|a| {
                            let Event::Killed(at) = a.event else {
                                return false;
                            };
                            origins.contains(&at)
                                && seen.insert(at)
                                && !self
                                    .zombies
                                    .iter()
                                    .chain(self.zones.parked.values().flat_map(|z| &z.monsters))
                                    .any(|m| {
                                        m.native.as_ref().and_then(|s| s.mission) == Some((uid, at))
                                    })
                        })
                }
                Talk(id) => match log {
                    [] => !done,
                    [Action {
                        event: Event::Spoke(n),
                        when,
                    }] => {
                        *when < self.elapsed_moves
                            && saved.npcs.iter().any(|p| p.id == *n && resident(p, *id))
                    }
                    _ => false,
                },
                Console { install, consoles } => match log {
                    [] => !done,
                    [Action {
                        event: Event::Activated { at, part },
                        when,
                    }] => {
                        *when < self.elapsed_moves
                            && consoles.contains(at)
                            && *install == part.is_some()
                            && part.map_or(true, |id| self.consumed_native(id, &mut consumed))
                    }
                    _ => false,
                },
                Parcel { file, consoles } => {
                    let mut rest = log;
                    if let [Action {
                        event: Event::Downloaded { at, drive },
                        when,
                    }, events @ ..] = rest
                    {
                        ensure!(
                            *when < self.elapsed_moves
                                && consoles.contains(at)
                                && *drive > 0
                                && *drive <= self.items.last_id
                                && (q.status != QuestStatus::Active || occupied.insert(*drive))
                                && self
                                    .instance(*drive)
                                    .map_or(true, |it| self.item_id(it.kind) == "usb_drive"),
                            "invalid BN software download"
                        );
                        rest = events;
                    }
                    match rest {
                        [] => !done,
                        [Action {
                            event: Event::Delivered(ids),
                            when,
                        }] => {
                            let mut seen = BTreeSet::new();
                            done && *when < self.elapsed_moves
                                && !ids.is_empty()
                                && ids.iter().all(|&id| {
                                    if !seen.insert(id) {
                                        return false;
                                    }
                                    if download(log) == Some(id) {
                                        return true;
                                    }
                                    self.original_file(uid, file, id).is_some_and(|host| {
                                        if self.item_id(host) == file {
                                            self.consumed_native(id, &mut consumed)
                                        } else {
                                            self.instance(id)
                                                .map_or(true, |it| self.can_become(host, it.kind))
                                        }
                                    })
                                })
                        }
                        _ => false,
                    }
                }
                Eliminate(id) => {
                    log.is_empty()
                        && (!done || saved.npcs.iter().any(|n| resident(n, *id) && !n.alive()))
                }
                HuntAny(origins) => {
                    kills += log.len();
                    self.valid_pack_progress(saved, q, uid, origins, log, claimed)
                }
                Animal(origins) if self.animal_records() => {
                    kills += log
                        .iter()
                        .filter(|a| matches!(a.event, Event::Killed(_)))
                        .count();
                    self.valid_animal_progress(saved, q, uid, origins, log)
                }
                Animal(_) | Recruit(_) => log.is_empty(),
            };
            ensure!(valid, "invalid BN mission evidence");
        }
        ensure!(
            kills as u64 <= self.creature_deaths(),
            "more BN targets than kills"
        );
        Ok(())
    }

    fn consumed_native(&self, id: u64, seen: &mut BTreeSet<u64>) -> bool {
        id > 0
            && id <= self.items.last_id
            && seen.insert(id)
            && self.instance(id).is_none()
            && !self.is_nested(id)
            && !self.items.cargo.contains_key(&id)
            && !self.zones.parked.values().any(|z| z.ground.has_object(id))
    }
}
