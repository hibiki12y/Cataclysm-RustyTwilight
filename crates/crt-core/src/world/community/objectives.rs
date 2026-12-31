//! A quest points to a particular overmap section or resident. A subject
//! that moves, follows or dies keeps its permanent NPC id across reloads.
use super::{Duty, Goal, Npc, PersonGoal, Quest, QuestStatus, State, World};
use crate::{overmap::SiteSection, world::gates, Map, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum QuestEvidence {
    Writ {
        zone: String,
        issued_at: u64,
        merchant: u32,
        instance: u64,
    },
    Delivery {
        zone: String,
        position: Point,
        instance: u64,
    },
    Field {
        zone: String,
        progress: super::FieldProgress,
    },
    Visit {
        zone: String,
        position: Point,
    },
    Person {
        zone: String,
        anchor: Point,
        npc: u32,
        spoken: bool,
    },
}

fn sections<'a>(map: &'a Map<'_>) -> impl Iterator<Item = &'a SiteSection> {
    map.section.iter().chain(map.floor_sections.iter())
}

fn contains(section: &SiteSection, p: Point) -> bool {
    p.x.checked_sub(section.origin.x).is_some_and(|d| d < 24)
        && p.y.checked_sub(section.origin.y).is_some_and(|d| d < 24)
}

pub(super) fn reached(map: &Map<'_>, at: Point, destination: &str) -> bool {
    map.at(at).is_some() && sections(map).any(|s| s.map == destination && contains(s, at))
}

fn contacted(action: PersonGoal, target: &Npc, spoken: bool) -> bool {
    match action {
        PersonGoal::Talk => spoken,
        PersonGoal::Recruit => {
            target.alive() && matches!(target.duty, Duty::Follow | Duty::Settled | Duty::Forage)
        }
        PersonGoal::Eliminate => !target.alive(),
    }
}

impl World<'_> {
    /// BN checks the same days_since_cataclysm condition in missions and dialogue.
    /// Older campaigns counted from the first spring even if play began later.
    pub(super) fn quest_days(&self) -> u64 {
        let days = if self.in_wave(gates::NPC_MISSION_DAYS) {
            self.days_since_cataclysm()
        } else {
            self.senses
                .as_ref()
                .map(|s| s.calendar.at(self.elapsed_moves).days)
        };
        days.unwrap_or(self.elapsed_moves / (86_400 * u64::from(MOVES_PER_TURN)))
    }

    /// Entering a building does not grant credit for its other sections.
    /// Run after movement and when a crossing lands directly at the goal.
    pub(super) fn record_visits(&mut self) {
        self.record_safety();
        self.check_scenario();
        self.check_refuge();
        let Some(c) = &self.community else { return };
        if !c.state.npcs.iter().any(|n| {
            n.quest.as_ref().is_some_and(|q| {
                q.status == QuestStatus::Active
                    && q.evidence.is_none()
                    && matches!(&c.data.missions()[&q.id].goal, Goal::Visit(_))
            })
        }) {
            return;
        }
        let zone = self.active_zone().to_owned();
        let c = self.community.as_mut().expect("active quest");
        for n in &mut c.state.npcs {
            let Some(q) = n
                .quest
                .as_mut()
                .filter(|q| q.status == QuestStatus::Active && q.evidence.is_none())
            else {
                continue;
            };
            if let Goal::Visit(map) = &c.data.missions()[&q.id].goal {
                if reached(&self.map, self.player, map) {
                    q.evidence = Some(QuestEvidence::Visit {
                        zone: zone.clone(),
                        position: self.player,
                    });
                }
            }
        }
    }

    /// The objective is an ordinary BN item. Only the source placement
    /// is unique. Bringing an equivalent item from elsewhere is valid.
    fn place_mission_items(&mut self) -> Result<()> {
        if self.mission_rewards().is_none() {
            return Ok(());
        }
        let jobs: Vec<_> = self
            .npcs()
            .filter_map(|n| {
                let q = n.quest.as_ref()?;
                if q.native_uid.is_some() || q.status != QuestStatus::Active || q.evidence.is_some()
                {
                    return None;
                }
                let target = self.npc_quest(n.id)?.events.rewards.delivery.as_ref()?;
                let section = sections(&self.map).find(|s| s.map == target.map)?;
                Some((n.id, section.translate(target.at)?, target.clone()))
            })
            .collect();
        for (id, position, target) in jobs {
            let instance = self.place_single_by_id(position, &target.item)?;
            for extra in target.extras {
                self.place_single_by_id(position, &extra)?;
            }
            let zone = self.active_zone().to_owned();
            self.npc_mut(id)
                .quest
                .as_mut()
                .expect("active quest")
                .evidence = Some(QuestEvidence::Delivery {
                zone,
                position,
                instance,
            });
        }
        Ok(())
    }

    /// Resolve a targeted place_npcs update once on the matching map. A
    /// naturally present resident on the same section can fill the role.
    pub(super) fn update_objectives(&mut self) -> Result<()> {
        self.setup_field()?;
        self.place_mission_items()?;
        self.record_visits();
        let pending: Vec<_> = self
            .npcs()
            .filter_map(|n| {
                let q = n.quest.as_ref()?;
                if q.status != QuestStatus::Active
                    || q.evidence.is_some()
                    || self.selected_tracker(n.id).is_some()
                {
                    return None;
                }
                let Goal::Person {
                    template, map, at, ..
                } = &self.npc_quest(n.id)?.goal
                else {
                    return None;
                };
                let section = sections(&self.map).find(|s| &s.map == map)?;
                Some((
                    n.id,
                    template.clone(),
                    section.translate(*at)?,
                    section.clone(),
                ))
            })
            .collect();
        for (giver, template, anchor, section) in pending {
            let zone = self.active_zone().to_owned();
            let existing = self
                .npcs()
                .find(|n| {
                    n.id != giver
                        && n.template == template
                        && n.alive()
                        && n.zone == zone
                        && n.position == anchor
                        && !self.npcs().any(|other| {
                            let bound = other.quest.as_ref().and_then(|q| q.evidence.as_ref());
                            matches!(bound, Some(QuestEvidence::Person { npc, .. }) if *npc == n.id)
                        })
                })
                .map(|n| n.id);
            let target = if let Some(id) = existing {
                id
            } else {
                let Some(at) = self.near_free(anchor, 2).filter(|p| contains(&section, *p)) else {
                    continue;
                };
                self.spawn_npc(&template, at)?
            };
            self.npc_mut(giver)
                .quest
                .as_mut()
                .expect("active quest")
                .evidence = Some(QuestEvidence::Person {
                zone,
                anchor,
                npc: target,
                spoken: false,
            });
        }
        Ok(())
    }

    pub fn quest_contact(&self, id: u32) -> bool {
        if self.native_talk(id).is_some()
            || self.prospectus_contact(id)
            || self.writ_contact(id)
            || self.vault_topic(id).is_some()
            || self.field_contact(id).is_some()
        {
            return true;
        }
        self.person_contact(id)
    }

    pub(super) fn person_contact(&self, id: u32) -> bool {
        self.npcs().any(|n| {
            let Some(q) = n.quest.as_ref() else {
                return false;
            };
            let Some(QuestEvidence::Person {
                npc,
                spoken: false,
                ref zone,
                ..
            }) = q.evidence
            else {
                return false;
            };
            q.status == QuestStatus::Active
                && npc == id
                && (self.mission_variables().is_none()
                    || (zone == self.active_zone()
                        && self
                            .npc(id)
                            .is_some_and(|n| n.alive() && !n.hostile && n.zone == *zone)))
                && matches!(
                    self.npc_quest(n.id).map(|d| &d.goal),
                    Some(Goal::Person {
                        action: PersonGoal::Talk,
                        ..
                    })
                )
        })
    }

    /// The active objective is ready to report to the original giver.
    pub fn quest_ready(&self, giver: u32) -> bool {
        self.npc(giver)
            .and_then(|n| n.quest.as_ref())
            .is_some_and(|q| q.status == QuestStatus::Active)
            && self
                .npc_quest(giver)
                .is_some_and(|d| self.objective_met(giver, &d.goal))
    }

    pub(super) fn confirm_contact(&mut self, id: u32) -> Result<()> {
        if let Some(uid) = self.native_talk(id) {
            self.confirm_native_talk(uid, id);
            return Ok(());
        }
        if let Some(giver) = self.field_contact(id) {
            return self.agree(giver, id);
        }
        ensure!(self.quest_contact(id), "no message to deliver");
        let here = self
            .mission_variables()
            .map(|_| self.active_zone().to_owned());
        let c = self.community.as_mut().expect("active quest");
        for q in c.state.npcs.iter_mut().filter_map(|n| n.quest.as_mut()) {
            if q.status == QuestStatus::Active
                && matches!(
                    c.data.missions()[&q.id].goal,
                    Goal::Person {
                        action: PersonGoal::Talk,
                        ..
                    }
                )
            {
                if let Some(QuestEvidence::Person {
                    npc, spoken, zone, ..
                }) = &mut q.evidence
                {
                    if *npc == id && here.as_ref().map_or(true, |h| h == zone) {
                        *spoken = true;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn objective_met(&self, giver: u32, goal: &Goal) -> bool {
        if let Some(target) = self.selected_tracker(giver) {
            return target.alive() && target.duty == Duty::Follow;
        }
        let evidence = self
            .npc(giver)
            .and_then(|n| n.quest.as_ref())
            .and_then(|q| q.evidence.as_ref());
        match (goal, evidence) {
            (Goal::Days(days), _) if self.in_wave(gates::NPC_MISSION_DAYS) => {
                self.quest_days() >= u64::from(*days)
            }
            (Goal::KillType(_), _) => self
                .npc(giver)
                .and_then(|n| n.quest.as_ref())
                .zip(self.npc_quest(giver))
                .is_some_and(|(q, def)| def.underground_issuer() && q.kills >= def.kills),
            (Goal::NativeReport, None) => self.native_report_ready(giver),
            (Goal::Item { .. }, _)
                if self.npc_quest(giver).and_then(|d| d.encounter())
                    == Some(super::Encounter::Hospital) =>
            {
                self.hospital_drive().is_some()
            }
            (Goal::Item { .. }, _)
                if self.npc_quest(giver).and_then(|d| d.encounter())
                    == Some(super::Encounter::Convoy) =>
            {
                self.convoy_status().is_some_and(|s| s.ready)
            }
            (Goal::Item { item, count: 1 }, _)
                if self
                    .npc_quest(giver)
                    .is_some_and(|def| def.encounter().is_some() || def.site.writ.is_some()) =>
            {
                self.can_hand_in_object(item)
            }
            (Goal::Assignment(task), Some(QuestEvidence::Field { zone, progress })) => {
                self.field_ready(task, zone, progress)
            }
            (Goal::Visit(_), Some(QuestEvidence::Visit { .. })) => true,
            (Goal::Person { action, .. }, Some(QuestEvidence::Person { npc, spoken, .. })) => self
                .npc(*npc)
                .is_some_and(|n| contacted(*action, n, *spoken)),
            _ => false,
        }
    }

    pub(super) fn validate_evidence(
        &self,
        giver: &Npc,
        q: &Quest,
        saved: &State,
        goal: &Goal,
    ) -> Result<()> {
        let delivery = self
            .mission_definition(&q.id)
            .and_then(|def| def.events.rewards.delivery.as_ref())
            .filter(|_| self.mission_rewards().is_some());
        let Some(evidence) = &q.evidence else {
            ensure!(
                q.status != QuestStatus::Active
                    || !delivery.is_some_and(|t| self.visited_zones().any(|zone| {
                        (zone == self.active_zone()
                            || self.civilian_arrival(zone) > q.accepted_at.unwrap_or(0))
                            && self
                                .zone_map(zone)
                                .is_some_and(|m| sections(m).any(|s| s.map == t.map))
                    })),
                "missing mission item placement"
            );
            ensure!(
                q.status != QuestStatus::Completed
                    || saved.claimed(giver.id, q, true)
                    || !matches!(
                        goal,
                        Goal::Visit(_) | Goal::Person { .. } | Goal::Assignment(_)
                    ),
                "missing objective evidence"
            );
            return Ok(());
        };
        ensure!(
            q.status != QuestStatus::Offered,
            "unearned mission evidence"
        );
        match (goal, evidence) {
            (
                Goal::Item { item, count: 1 },
                QuestEvidence::Writ {
                    zone,
                    issued_at,
                    merchant,
                    instance,
                },
            ) => {
                let target = merchant
                    .checked_sub(1)
                    .and_then(|n| saved.npcs.get(n as usize))
                    .context("missing trade merchant")?;
                let def = self
                    .mission_definition(&q.id)
                    .context("missing trade mission")?;
                ensure!(
                    def.site.writ.is_some()
                        && target.template == super::chains::MERCHANT
                        && target.id != giver.id
                        && q.accepted_at.is_some_and(|t| t <= *issued_at)
                        && *issued_at >= self.civilian_arrival(zone)
                        && *issued_at < self.elapsed_moves
                        && self
                            .zone_map(zone)
                            .is_some_and(|m| sections(m).any(|s| def.route_maps().contains(&s.map)))
                        && *instance > 0
                        && *instance <= self.items.last_id
                        && self
                            .instance(*instance)
                            .map_or(true, |it| self.item_id(it.kind) == item),
                    "invalid merchant writ"
                );
            }
            (
                Goal::Item { item, .. },
                QuestEvidence::Delivery {
                    zone,
                    position,
                    instance,
                },
            ) => {
                let t = delivery.context("unexpected mission item")?;
                let source = self.zone_map(zone).context("unknown mission item zone")?;
                ensure!(
                    item == &t.item
                        && *instance > 0
                        && *instance <= self.items.last_id
                        && sections(source)
                            .any(|s| s.map == t.map && s.translate(t.at) == Some(*position)),
                    "invalid mission item placement"
                );
            }
            (Goal::Assignment(task), QuestEvidence::Field { zone, progress }) => {
                self.validate_field(giver, saved, task, zone, progress)?
            }
            (Goal::Visit(destination), QuestEvidence::Visit { zone, position }) => {
                ensure!(
                    self.zone_map(zone)
                        .is_some_and(|m| reached(m, *position, destination)),
                    "unknown visited destination"
                );
            }
            (
                Goal::Person {
                    action,
                    template,
                    map,
                    at,
                    ..
                },
                QuestEvidence::Person {
                    zone,
                    anchor,
                    npc,
                    spoken,
                },
            ) => {
                let target = npc
                    .checked_sub(1)
                    .and_then(|i| saved.npcs.get(i as usize))
                    .context("missing quest contact")?;
                let source = self.zone_map(zone).context("unknown quest zone")?;
                ensure!(
                    target.id != giver.id
                        && target.template == *template
                        && (!*spoken || *action == PersonGoal::Talk)
                        && sections(source)
                            .any(|s| s.map == *map && s.translate(*at) == Some(*anchor))
                        && (q.status != QuestStatus::Completed
                            || saved.claimed(giver.id, q, true)
                            || match action {
                                PersonGoal::Talk => *spoken,
                                PersonGoal::Eliminate => !target.alive(),
                                // An ally may later be assigned guard duty or die.
                                PersonGoal::Recruit => true,
                            }),
                    "invalid quest contact"
                );
            }
            _ => anyhow::bail!("unexpected objective progress"),
        }
        Ok(())
    }
}
