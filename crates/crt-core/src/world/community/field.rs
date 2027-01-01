//! A field site's identity is rebuilt from the assignment's fresh map.
//! Only the player's evidence and the ordinary actor changes are saved.
use super::World;
use crate::Point;
#[derive(Clone, Debug)]
pub(crate) struct FieldSite {
    pub id: String,
    pub at: Point,
    pub targets: Vec<usize>,
    pub names: std::collections::BTreeMap<usize, String>,
    pub scanner: Option<Point>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldSiteInfo {
    pub actionable: bool,
    pub hunt: Option<(usize, usize, bool)>,
}

impl World<'_> {
    pub(crate) fn set_field_site(&mut self, site: FieldSite) {
        self.map.assignment = Some(std::sync::Arc::new(site));
    }
    /// Actionability and hunt progress for the active field assignment (`#362`).
    pub fn field_site_info(&self) -> Option<FieldSiteInfo> {
        let site = self.map.assignment.as_ref()?;
        let (giver, task) = self.active_field()?;
        let actionable = matches!(
            task.action,
            Objective::Terminal { .. } | Objective::Rescue { .. } | Objective::Eliminate { .. }
        );
        let hunt = match &task.action {
            Objective::Hunt { all, .. } => {
                let slain = match self.field_progress(giver) {
                    Some(FieldProgress::Hunt { slain }) => slain.len(),
                    _ => 0,
                };
                let total = site.targets.len();
                let ready = slain > 0 && (!all || slain >= total);
                Some((total.saturating_sub(slain), total, ready))
            }
            _ => None,
        };
        Some(FieldSiteInfo { actionable, hunt })
    }
    pub fn field_target(&self) -> Option<(&str, Point, usize)> {
        if let Some((_, name, at)) = self.native_console() {
            return Some((name, at, 1));
        }
        if let Some((_, at, _)) = self.native_cat_action() {
            return Some((super::events::horde::CATS, at, 1));
        }
        if self.can_collect_sample() {
            return Some((super::hospital::JOB, self.player, 1));
        }
        let s = self.map.assignment.as_ref()?;
        // An opening hunt completes on the marked death. Offering a field
        // action here would replace the journal even after the kill.
        if self.scenario_mission().is_some_and(|q| q.id == s.id) {
            return None;
        }
        Some((&s.id, s.at, s.targets.len()))
    }
}

use super::{
    distance, native, Assignment, Duty, Goal, Npc, Objective, QuestEvidence, QuestStatus, State,
};
use crate::{MonsterAttitude, MOVES_PER_TURN};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct Download {
    pub drive: u64,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FieldProgress {
    Hunt {
        slain: BTreeSet<usize>,
    },
    Rescue {
        slot: usize,
    },
    Terminal {
        download: Option<Download>,
    },
    Dialogue {
        residents: Vec<u32>,
        agreed: BTreeSet<u32>,
    },
    Eliminate {
        npc: u32,
        challenged: bool,
    },
    Safe {
        at: Point,
    },
}

impl World<'_> {
    fn active_field(&self) -> Option<(u32, &Assignment)> {
        let s = self.map.assignment.as_ref()?;
        self.npcs().find_map(|n| {
            let q = n.quest.as_ref()?;
            if q.id != s.id || q.status != QuestStatus::Active {
                return None;
            }
            let Goal::Assignment(t) = &self.npc_quest(n.id)?.goal else {
                return None;
            };
            Some((n.id, t))
        })
    }
    fn remember(&mut self, id: u32, progress: FieldProgress) {
        let zone = self.active_zone().to_owned();
        self.npc_mut(id)
            .quest
            .as_mut()
            .expect("accepted mission")
            .evidence = Some(QuestEvidence::Field { zone, progress });
    }
    pub(super) fn field_progress(&self, giver: u32) -> Option<&FieldProgress> {
        let QuestEvidence::Field { progress, .. } =
            self.npc(giver)?.quest.as_ref()?.evidence.as_ref()?
        else {
            return None;
        };
        Some(progress)
    }
    fn actor_site(&self, at: Point) -> Result<Point> {
        let connected = self.map.connected_to(self.player);
        (0..self.map.height())
            .flat_map(|y| (0..self.map.width()).map(move |x| Point { x, y }))
            .filter(|&p| {
                connected(p)
                    && self.npc_square_free(p)
                    && p.x > 0
                    && p.y > 0
                    && p.x + 1 < self.map.width()
                    && p.y + 1 < self.map.height()
            })
            .min_by_key(|&p| (distance(p, at), p.y, p.x))
            .context("no reachable quest actor square")
    }
    pub(super) fn setup_field(&mut self) -> Result<()> {
        let Some((id, t)) = self.active_field() else {
            return Ok(());
        };
        if self.field_progress(id).is_some() {
            return Ok(());
        }
        let site = self.map.assignment.clone().expect("field");
        let at = site.at;
        match t.action.clone() {
            Objective::Dialogue { contacts, .. } => {
                let mut residents = Vec::new();
                for template in contacts {
                    let existing = {
                        let connected = self.map.connected_to(self.player);
                        self.npcs()
                            .find(|n| {
                                n.id != id
                                    && n.template == template
                                    && n.zone == self.active_zone()
                                    && n.alive()
                                    && !n.hostile
                                    && connected(n.position)
                            })
                            .map(|n| n.id)
                    };
                    let npc = match existing {
                        Some(npc) => npc,
                        None => self.spawn_npc(&template, self.actor_site(at)?)?,
                    };
                    residents.push(npc);
                }
                self.remember(
                    id,
                    FieldProgress::Dialogue {
                        residents,
                        agreed: BTreeSet::new(),
                    },
                );
            }
            Objective::Eliminate { template } => {
                let extra: Vec<_> = t
                    .updates
                    .iter()
                    .filter(|u| u.get("om_terrain").map_or(true, |m| m == &t.map))
                    .flat_map(|u| u["place_npcs"].as_array().into_iter().flatten())
                    .filter(|n| n["target"] != true)
                    .filter_map(|n| {
                        Some((
                            n["class"].as_str()?.to_owned(),
                            self.map.section.as_ref()?.translate(Point {
                                x: n["x"].as_u64()?.try_into().ok()?,
                                y: n["y"].as_u64()?.try_into().ok()?,
                            })?,
                        ))
                    })
                    .collect();
                let npc = self.spawn_npc(&template, self.actor_site(at)?)?;
                self.npc_mut(npc).field_role = Some(site.id.clone());
                self.place_start_contact(&site.id)?;
                for (other, p) in extra {
                    self.spawn_npc(&other, self.actor_site(p)?)?;
                }
                self.remember(
                    id,
                    FieldProgress::Eliminate {
                        npc,
                        challenged: false,
                    },
                );
            }
            Objective::Rescue { .. } | Objective::Hunt { .. } => {
                // An actor killed before acceptance cannot be spawned again
                // or retroactively counted for a different step of a chain.
                let alive = site
                    .targets
                    .iter()
                    .filter(|&&slot| self.zombies.iter().any(|m| m.spawn_index == slot))
                    .count();
                if alive == 0
                    || (matches!(t.action, Objective::Hunt { all: true, .. })
                        && alive < site.targets.len())
                {
                    self.npc_mut(id)
                        .quest
                        .as_mut()
                        .expect("accepted mission")
                        .status = QuestStatus::Failed;
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn record_safety(&mut self) {
        let Some((
            id,
            Assignment {
                action: Objective::Safety,
                ..
            },
        )) = self.active_field()
        else {
            return;
        };
        let site = self.map.assignment.as_ref().expect("field");
        if self.field_progress(id).is_none()
            && distance(self.player, site.at) <= 1
            && self.map.standing_cost(self.player).is_some()
            && !self.harmful_field(self.player)
            && !self.zombies.iter().any(|z| {
                distance(z.position, self.player) <= 12
                    && z.attitude(self.player) == MonsterAttitude::Attack
            })
            && !self.npcs().any(|n| {
                n.zone == self.active_zone()
                    && n.alive()
                    && n.hostile
                    && distance(n.position, self.player) <= 12
            })
        {
            self.remember(id, FieldProgress::Safe { at: self.player });
        }
    }

    pub(in crate::world) fn record_field_kill(&mut self, slot: usize) {
        let Some(site) = self.map.assignment.as_deref() else {
            return;
        };
        if !site.targets.contains(&slot) {
            return;
        }
        if self.scenario_mission().is_some_and(|q| q.id == site.id) {
            self.complete_scenario_hunt(slot);
            return;
        }
        let Some((id, t)) = self.active_field() else {
            return;
        };
        match &t.action {
            Objective::Hunt { .. } => {
                let mut slain = match self.field_progress(id) {
                    Some(FieldProgress::Hunt { slain }) => slain.clone(),
                    _ => BTreeSet::new(),
                };
                if slain.insert(slot) {
                    self.remember(id, FieldProgress::Hunt { slain });
                }
            }
            Objective::Rescue { .. }
                if self.field_progress(id).is_none()
                    && !self
                        .zombies
                        .iter()
                        .any(|m| site.targets.contains(&m.spawn_index)) =>
            {
                self.npc_mut(id)
                    .quest
                    .as_mut()
                    .expect("active rescue")
                    .status = QuestStatus::Failed;
                self.earn_trust(id, -3);
            }
            _ => {}
        }
    }

    pub(super) fn field_contact(&self, npc: u32) -> Option<u32> {
        let (id, t) = self.active_field()?;
        let Objective::Dialogue {
            required,
            ref variable,
            ..
        } = t.action
        else {
            return None;
        };
        let FieldProgress::Dialogue { residents, agreed } = self.field_progress(id)? else {
            return None;
        };
        if let Some(vars) = self.mission_variables() {
            let contact = self.npc(npc)?;
            if contact.zone != self.active_zone()
                || !contact.alive()
                || contact.hostile
                || vars.satisfied(variable, required)
            {
                return None;
            }
        }
        (agreed.len() < usize::from(required) && residents.contains(&npc) && !agreed.contains(&npc))
            .then_some(id)
    }

    pub(super) fn agree(&mut self, id: u32, npc: u32) -> Result<()> {
        let (_, task) = self.active_field().context("missing contact assignment")?;
        if let Objective::Dialogue {
            item: Some(item), ..
        } = &task.action
        {
            self.hand_in(&item.clone(), 1)?;
        }
        let q = self.npc_mut(id).quest.as_mut().expect("active contact");
        let Some(QuestEvidence::Field {
            progress: FieldProgress::Dialogue { agreed, .. },
            ..
        }) = &mut q.evidence
        else {
            bail!("unknown mission contact")
        };
        ensure!(agreed.insert(npc), "already agreed");
        self.mission_event(id, super::events::Phase::Contact(npc))
    }

    /// A terminal, a marked animal and a peaceful assassination target
    /// require a confirmed action. Rejected actions spend no time or items.
    /// `index` selects the physical storage card of a convoy scan; other
    /// field interactions have a single, implicit selection (0).
    pub fn interact_field_at(&mut self, index: usize) -> Result<()> {
        ensure!(self.hp > 0, "the survivor is dead");
        let mut next = self.clone();
        let convoy = matches!(next.field_target(), Some((super::convoy::JOB, _, _)));
        ensure!(convoy || index == 0, "invalid field selection");
        if next.native_console().is_some() {
            next.activate_native_console()?;
            next.advance_time(next.elapsed_cost(MOVES_PER_TURN))?;
        } else if next.native_cat_action().is_some() {
            next.handle_native_cat(None)?;
        } else if next.can_collect_sample() || next.hospital_console().is_some() {
            next.hospital_action()?;
            next.advance_time(next.elapsed_cost(MOVES_PER_TURN))?;
        } else if convoy {
            next.run_convoy(index)?;
        } else if next.analyzer().is_some() {
            next.run_analyzer()?;
        } else {
            next.perform_field()?;
            next.advance_time(next.elapsed_cost(MOVES_PER_TURN))?;
        }
        *self = next;
        Ok(())
    }

    /// A blast destroyed the drive that held the data of an active mission.
    /// The console accepts a new drive again, as in BN, where the download
    /// stays in the menu.
    pub(in crate::world) fn forget_destroyed_file(&mut self, drive: u64) {
        let Some(state) = self.community.as_mut().map(|c| &mut c.state) else {
            return;
        };
        for n in &mut state.npcs {
            for q in n.quests_mut().filter(|q| q.status == QuestStatus::Active) {
                if matches!(&q.evidence, Some(QuestEvidence::Field {
                    progress: FieldProgress::Terminal { download: Some(d) }, ..
                }) if d.drive == drive)
                {
                    q.evidence = None;
                }
            }
        }
        if let Some(hospital) = &mut state.hospital {
            hospital.forget_download(drive);
        }
        // A finished assignment keeps its evidence, as in BN. The hospital
        // hands its drive over, so no finished record can name a live one.
        let active: BTreeSet<i32> = state
            .npcs
            .iter()
            .flat_map(|n| n.quests())
            .filter(|q| q.status == QuestStatus::Active)
            .filter_map(|q| q.native_uid)
            .collect();
        native::forget_download(&mut state.native_actions, &active, drive);
    }

    fn perform_field(&mut self) -> Result<()> {
        let (id, task) = self.active_field().context("no active assignment here")?;
        let site = self.map.assignment.clone().expect("field");
        let progress = match task.action.clone() {
            Objective::Terminal { action, item } => {
                ensure!(
                    self.field_progress(id).is_none()
                        && distance(self.player, site.at) == 1
                        && self
                            .map
                            .at(site.at)
                            .is_some_and(|c| c.terrain.id == "t_console"),
                    "stand beside the unused mission console"
                );
                let download = if action == "download_software" {
                    let file = item.context("missing software")?;
                    ensure!(
                        self.map
                            .catalog()
                            .item_definition(&file)
                            .is_some_and(|def| def.flags.contains("DIGITAL")),
                        "missing digital file"
                    );
                    let drive = self
                        .instances()
                        .find(|i| self.trader_item(i.id) == Some("usb_drive"))
                        .context("carry an empty USB drive")?
                        .id;
                    Some(Download { drive, file })
                } else {
                    if let Some(part) = item {
                        self.hand_in(&part, 1)?;
                    }
                    None
                };
                FieldProgress::Terminal { download }
            }
            Objective::Rescue { tool, .. } => {
                ensure!(self.field_progress(id).is_none(), "already rescued");
                let index = self
                    .zombies
                    .iter()
                    .position(|m| {
                        site.targets.contains(&m.spawn_index)
                            && distance(m.position, self.player) == 1
                    })
                    .context("stand beside the assigned animal")?;
                let carrier = if self.uses_rescue_carrier(&tool) {
                    let extra = self.creature_weight(&self.zombies[index]);
                    Some(
                        self.instances()
                            .find(|i| {
                                i.position.is_none()
                                    && self.item_id(i.kind) == tool
                                    && self.conjured_seconds(i.id).is_none()
                                    && !self.holds_animal(i.id)
                                    && !self.occupied_carrier(i.id)
                                    && (self.weapon_instance() != Some(i.id)
                                        || !self.hands_restricted()
                                        || !self.needs_two_hands(
                                            *i,
                                            self.dimensions(*i).0.saturating_add(extra),
                                        ))
                            })
                            .context("carry an empty rescue carrier")?
                            .id,
                    )
                } else {
                    ensure!(
                        self.instances()
                            .any(|i| self.item_id(i.kind) == tool && i.position.is_none()),
                        "carry the rescue equipment"
                    );
                    None
                };
                let zone = self.active_zone().to_owned();
                let (slot, at, gear) = {
                    let animal = &self.zombies[index];
                    (
                        animal.spawn_index,
                        animal.position,
                        animal.stored_pet_items().collect::<Vec<_>>(),
                    )
                };
                // The rescue records only the animal. Leave any fitted
                // player-owned equipment at the point of capture.
                if let Some(carrier) = carrier {
                    self.contain(index, carrier)?;
                    if let Some(occ) =
                        std::sync::Arc::make_mut(&mut self.carriers).get_mut(&carrier)
                    {
                        occ.actor.timers.care = None;
                        occ.actor.timers.leash = None;
                        occ.actor.timers.bag = None;
                        occ.actor.timers.pet_armor = None;
                    }
                    self.drop_stored_items(&zone, at, gear.into_iter());
                } else {
                    let _ = self.zombies.remove(index);
                    self.drop_stored_items(&zone, at, gear.into_iter());
                }
                self.community
                    .as_mut()
                    .expect("community")
                    .state
                    .rescued
                    .insert(zone, slot);
                FieldProgress::Rescue { slot }
            }
            Objective::Eliminate { .. } => {
                let Some(&FieldProgress::Eliminate {
                    npc,
                    challenged: false,
                }) = self.field_progress(id)
                else {
                    bail!("no unchallenged target")
                };
                self.can_talk(npc)?;
                let n = self.npc_mut(npc);
                n.duty = Duty::Guard;
                n.hostile = true;
                FieldProgress::Eliminate {
                    npc,
                    challenged: true,
                }
            }
            _ => bail!("use the mission's combat, contact or travel objective"),
        };
        self.remember(id, progress);
        Ok(())
    }

    fn uses_rescue_carrier(&self, tool: &str) -> bool {
        self.in_wave(crate::world::gates::W_RESCUE_CARRIER)
            && self.carriers_possible()
            && self
                .map
                .catalog()
                .item_definition(tool)
                .is_some_and(|def| def.creature_capacity.is_some())
    }

    fn carrying_rescued_animal(&self, zone: &str, slot: usize) -> Option<u64> {
        self.carriers.iter().find_map(|(&item, occ)| {
            (occ.zone == zone
                && occ.actor.spawn_index == slot
                && self.instance(item).is_some_and(|i| i.position.is_none()))
            .then_some(item)
        })
    }

    pub(in crate::world) fn is_rescued_carrier(&self, item: u64) -> bool {
        let Some(occ) = self.carriers.get(&item) else {
            return false;
        };
        let Some(c) = &self.community else {
            return false;
        };
        c.state.rescued.get(&occ.zone) == Some(&occ.actor.spawn_index)
    }

    fn achieved(
        &self,
        task: &Assignment,
        zone: &str,
        site: &FieldSite,
        progress: &FieldProgress,
        saved: &State,
    ) -> bool {
        match (&task.action, progress) {
            (Objective::Hunt { all, .. }, FieldProgress::Hunt { slain }) => {
                !slain.is_empty() && (!all || slain.len() == site.targets.len())
            }
            (Objective::Eliminate { .. }, FieldProgress::Eliminate { npc, .. }) => {
                resident(saved, *npc).is_some_and(|n| !n.alive())
            }
            (
                Objective::Dialogue {
                    variable, required, ..
                },
                FieldProgress::Dialogue { agreed, .. },
            ) => {
                agreed.len() >= usize::from(*required)
                    && saved
                        .events
                        .as_ref()
                        .map_or(true, |s| s.variables.satisfied(variable, *required))
            }
            (Objective::Terminal { item, .. }, FieldProgress::Terminal { download: Some(id) }) => {
                Some(id.file.as_str()) == item.as_deref()
                    && self.trader_item(id.drive) == Some("usb_drive")
            }
            (Objective::Rescue { tool, .. }, FieldProgress::Rescue { slot }) => {
                !self.uses_rescue_carrier(tool)
                    || self.carrying_rescued_animal(zone, *slot).is_some()
            }
            (Objective::Terminal { .. }, FieldProgress::Terminal { download: None })
            | (Objective::Safety, FieldProgress::Safe { .. }) => true,
            _ => false,
        }
    }

    pub(super) fn field_ready(&self, task: &Assignment, zone: &str, p: &FieldProgress) -> bool {
        let Some(site) = self.zone_map(zone).and_then(|m| m.assignment.as_deref()) else {
            return false;
        };
        self.achieved(
            task,
            zone,
            site,
            p,
            &self.community.as_ref().expect("enabled").state,
        )
    }

    pub(super) fn finish_field(&mut self, giver: u32) -> Result<()> {
        match self.field_progress(giver) {
            Some(FieldProgress::Terminal { download: Some(id) }) => self.remove_sale(id.drive)?,
            Some(&FieldProgress::Rescue { slot }) => {
                let info = self.npc(giver).and_then(|n| {
                    let q = n.quest.as_ref()?;
                    let QuestEvidence::Field { zone, .. } = q.evidence.as_ref()? else {
                        return None;
                    };
                    Some((q.id.clone(), zone.clone()))
                });
                if let Some((qid, zone)) = info {
                    let tool = self.community.as_ref().and_then(|c| {
                        match &c.data.missions().get(&qid)?.goal {
                            Goal::Assignment(task) => match &task.action {
                                Objective::Rescue { tool, .. } => Some(tool.clone()),
                                _ => None,
                            },
                            _ => None,
                        }
                    });
                    if tool.is_some_and(|t| self.uses_rescue_carrier(&t)) {
                        let carrier = self
                            .carrying_rescued_animal(&zone, slot)
                            .context("carry the rescued animal")?;
                        std::sync::Arc::make_mut(&mut self.carriers).remove(&carrier);
                    }
                }
            }
            Some(&FieldProgress::Eliminate {
                npc,
                challenged: true,
            }) => {
                self.npc_mut(npc).hostile = false;
                self.npc_mut(npc).field_role = None;
            }
            Some(&FieldProgress::Eliminate { npc, .. }) => self.npc_mut(npc).field_role = None,
            _ => {}
        }
        Ok(())
    }

    pub(in crate::world) fn rescued_slot(&self, zone: &str) -> Option<usize> {
        self.community.as_ref()?.state.rescued.get(zone).copied()
    }

    pub(in crate::world) fn restore_rescues(&mut self, saved: Option<&State>) -> Result<()> {
        if let Some(state) = saved {
            ensure!(
                state.rescued.len() <= state.npcs.len(),
                "too many captured animals"
            );
            self.community
                .as_mut()
                .context("community disabled")?
                .state
                .rescued = state.rescued.clone();
        }
        Ok(())
    }

    /// Marked actors stay on their own map. Check its regenerated slot even
    /// after the player has left or the target has risen from its corpse.
    pub(super) fn hunt_target_slain(&self, zone: &str, slot: usize) -> bool {
        let actors = if zone == self.active_zone() {
            self.monsters()
        } else {
            &self.zones.parked[zone].monsters
        };
        !actors.iter().any(|m| m.spawn_index == slot) || self.quest_revival(zone, slot)
    }

    pub(super) fn validate_field(
        &self,
        giver: &Npc,
        saved: &State,
        task: &Assignment,
        zone: &str,
        p: &FieldProgress,
    ) -> Result<()> {
        let quest = giver.quest.as_ref().expect("quest");
        let map = self.zone_map(zone).context("invalid objective zone")?;
        let site = map.assignment.as_deref().context("missing mission map")?;
        ensure!(
            site.id == quest.id && saved.populated.contains(zone),
            "wrong mission location"
        );
        let done = quest.status == QuestStatus::Completed && !saved.claimed(giver.id, quest, true);
        let valid = match (&task.action, p) {
            (Objective::Hunt { .. }, FieldProgress::Hunt { slain }) => {
                !slain.is_empty()
                    && slain.len() as u64 <= self.creature_deaths()
                    && slain
                        .iter()
                        .all(|s| site.targets.contains(s) && self.hunt_target_slain(zone, *s))
            }
            (Objective::Rescue { .. }, FieldProgress::Rescue { slot }) => {
                site.targets.contains(slot) && saved.rescued.get(zone) == Some(slot)
            }
            (Objective::Eliminate { template }, FieldProgress::Eliminate { npc, challenged }) => {
                resident(saved, *npc).is_some_and(|n| {
                    n.id != giver.id
                        && &n.template == template
                        && (if done {
                            n.field_role.is_none()
                        } else {
                            n.field_role.as_ref() == Some(&quest.id)
                        })
                        && (!*challenged || n.hostile != done)
                })
            }
            (
                Objective::Dialogue {
                    contacts, required, ..
                },
                FieldProgress::Dialogue { residents, agreed },
            ) => {
                residents.len() == contacts.len()
                    && residents.iter().zip(contacts).all(|(id, t)| {
                        resident(saved, *id).is_some_and(|n| n.id != giver.id && &n.template == t)
                    })
                    && agreed.len() <= usize::from(*required)
                    && agreed.iter().all(|id| residents.contains(id))
            }
            (Objective::Terminal { action, item }, FieldProgress::Terminal { download }) => {
                if action == "download_software" {
                    download.as_ref().is_some_and(|d| {
                        d.drive > 0
                            && d.drive <= self.items.last_id
                            && Some(d.file.as_str()) == item.as_deref()
                            && self
                                .instance(d.drive)
                                .map_or(true, |it| !done && self.item_id(it.kind) == "usb_drive")
                    })
                } else {
                    download.is_none()
                }
            }
            (Objective::Safety, FieldProgress::Safe { at }) => {
                distance(*at, site.at) <= 1 && map.standing_cost(*at).is_some()
            }
            _ => false,
        };
        let handed_in_carrier = matches!(p, FieldProgress::Rescue { .. })
            && matches!(&task.action, Objective::Rescue { tool, .. } if self.uses_rescue_carrier(tool));
        ensure!(
            valid
                && (!done
                    || matches!(p, FieldProgress::Terminal { .. })
                    || handed_in_carrier
                    || self.achieved(task, zone, site, p, saved)),
            "invalid field mission evidence"
        );
        Ok(())
    }
}

fn resident(saved: &State, id: u32) -> Option<&Npc> {
    saved.npcs.get(id.checked_sub(1)? as usize)
}
impl State {
    fn field_evidence(&self) -> impl Iterator<Item = (&str, &FieldProgress, QuestStatus)> {
        self.npcs.iter().filter_map(|n| {
            let q = n.quest.as_ref()?;
            let QuestEvidence::Field { zone, progress } = q.evidence.as_ref()? else {
                return None;
            };
            Some((zone.as_str(), progress, q.status))
        })
    }
    pub(super) fn challenged(&self, id: u32) -> bool {
        self.field_evidence().any(|(_, p, status)| {
            status != QuestStatus::Completed
                && matches!(p,FieldProgress::Eliminate{npc,challenged:true} if *npc==id)
        })
    }
    pub(super) fn validate_rescues(&self) -> Result<()> {
        for (zone, slot) in &self.rescued {
            ensure!(
                self.field_evidence().any(|(z, p, _)| {
                    z == zone && matches!(p,FieldProgress::Rescue{slot:s} if s==slot)
                }),
                "unbound captured animal"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
