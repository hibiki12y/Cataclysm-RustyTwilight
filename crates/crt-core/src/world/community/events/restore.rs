//! Replay the small set of transitions which can write dialogue state or
//! unlock another offer. Inventory, rewards, clocks and AI stay untouched.
use super::super::{Community, FieldProgress, QuestEvidence, State};
use super::{
    finish, CommunityCatalog, EventState, Goal, Npc, Objective, Phase, Quest, QuestStatus,
};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

fn initial(saved: &Npc, source: Option<&Npc>, catalog: &CommunityCatalog) -> Npc {
    let mut n = saved.clone();
    n.completed.clear();
    if let Some(source) = source {
        n.quest.clone_from(&source.quest);
        n.other_quests.clone_from(&source.other_quests);
    } else {
        n.quest = catalog.templates()[&n.template]
            .mission
            .clone()
            .map(Quest::offered);
        n.other_quests.clear();
    }
    n
}

impl State {
    pub(in crate::world::community) fn recruited(&self, id: u32) -> bool {
        self.events.as_ref().is_some_and(|e| e.allies.contains(&id))
    }

    pub(in crate::world::community) fn validate_events(
        &self,
        c: &Community,
        now: u64,
        starting_factions: &[&str],
        training: Option<&crate::character::Training>,
        initial_training: Option<&crate::character::Training>,
    ) -> Result<()> {
        ensure!(
            self.events.is_some() == c.state.events.is_some(),
            "mission event rule mismatch"
        );
        let Some(saved) = &self.events else {
            return Ok(());
        };
        let mut replay: EventState = c.state.events.clone().expect("checked revision");
        ensure!(
            replay.rules == saved.rules,
            "mission event definitions changed"
        );
        let mut actors: Vec<_> = self
            .npcs
            .iter()
            .enumerate()
            .map(|(i, n)| initial(n, c.state.npcs.get(i), &c.data))
            .collect();
        let mut contacts: BTreeMap<(u32, &str), BTreeSet<u32>> = BTreeMap::new();
        let mut last = None;
        // Existing exercise cannot stand in for the XP earned after import.
        // Index it by level so a promotion can still clear the old practice.
        let mut awards = BTreeMap::new();
        if replay.lessons.is_some() {
            if let Some(student) = initial_training {
                for (id, xp) in &student.practice {
                    awards.insert((id.clone(), student.level(id)), u64::from(*xp));
                }
            }
        }
        for (index, event) in saved.history.iter().enumerate() {
            ensure!(
                last.map_or(true, |v| v < event.at) && event.at < now,
                "invalid mission event time"
            );
            last = Some(event.at);
            let id = event.giver;
            if let Phase::Vault(topic) = event.phase {
                let resident = actors
                    .get(id.wrapping_sub(1) as usize)
                    .context("unknown vault contact")?;
                let mission = c
                    .data
                    .missions()
                    .get(&event.mission)
                    .context("unknown vault job")?;
                ensure!(
                    topic.available(mission, resident, actors.iter()),
                    "invalid expedition contact"
                );
            }
            let n = actors
                .get_mut(id.wrapping_sub(1) as usize)
                .context("invalid mission giver")?;
            if let Phase::Study(work) = event.phase {
                ensure!(
                    !work.after_report
                        || index.checked_sub(1).is_some_and(|i| {
                            let s = &saved.history[i];
                            s.giver == id && s.lesson.is_some() && s.mission == event.mission
                        }),
                    "lesson does not follow the report"
                );
                let end = replay.study_step(event, work, initial_training)?;
                ensure!(end <= now, "unfinished study interval");
                let lesson = &replay.lessons.as_ref().expect("validated lesson")[&id];
                work.check_student(lesson, training, &mut awards)?;
                last = Some(end - 1);
                continue;
            }
            if let Some(lesson) = &event.lesson {
                ensure!(
                    event.phase == Phase::Report
                        && lesson.matches_teacher(c, n)
                        && lesson.matches_student(training),
                    "invalid lesson teacher"
                );
            }
            if matches!(event.phase, Phase::Recruit | Phase::StopEscort) {
                ensure!(
                    event.mission.is_empty()
                        && event.uid.is_none()
                        && event.pet_zone.is_none()
                        && !event.unpaid
                        && replay.change_company(id, event.phase),
                    "invalid change of company"
                );
                continue;
            }
            let slot = n
                .quests()
                .position(|q| q.id == event.mission && q.native_uid == event.uid)
                .context("invalid mission event")?;
            n.select_quest(slot)?;
            let q = n.quest.as_mut().context("unknown job")?;
            let def = c.data.missions().get(&q.id).context("unknown job")?;
            ensure!(
                q.deadline.map_or(true, |end| end >= event.at),
                "expired mission event"
            );
            match event.phase {
                Phase::Accept => {
                    ensure!(
                        q.status == QuestStatus::Offered && def.goal != Goal::Unsupported,
                        "duplicate acceptance"
                    );
                    q.status = QuestStatus::Active;
                    q.accepted_at = Some(event.at);
                    q.deadline = def.deadline(id, event.at);
                }
                Phase::Vault(_) => {}
                Phase::Contact(target) => {
                    let contact = self
                        .npcs
                        .get(target.wrapping_sub(1) as usize)
                        .context("missing contact")?;
                    ensure!(
                        q.status == QuestStatus::Active
                            && id != target
                            && matches!(&def.goal,
                        Goal::Assignment(a) if matches!(&a.action,Objective::Dialogue{contacts,..} if contacts.contains(&contact.template)))
                            && contacts.entry((id, &def.id)).or_default().insert(target),
                        "invalid contact"
                    );
                }
                Phase::Report => {
                    ensure!(q.status == QuestStatus::Active, "duplicate mission report");
                    if let Goal::Assignment(a) = &def.goal {
                        if let Objective::Dialogue {
                            variable, required, ..
                        } = &a.action
                        {
                            ensure!(
                                replay.variables.satisfied(variable, *required)
                                    && contacts
                                        .get(&(id, &def.id))
                                        .is_some_and(|s| s.len() == usize::from(*required)),
                                "incomplete dialogue"
                            );
                        }
                    }
                    finish(
                        n,
                        def,
                        &c.data,
                        c.origin.as_deref(),
                        Some(&mut replay),
                        event.at,
                    );
                }
                Phase::Recruit | Phase::StopEscort | Phase::Study(_) => unreachable!(),
            }
            // Report to the faction in force before the end script. A
            // mission can recruit or dismiss its own giver on completion.
            let faction = replay
                .rewards
                .as_ref()
                .and_then(|r| r.residents.get(&id))
                .and_then(|r| r.faction.as_deref())
                .unwrap_or(starting_factions[id as usize - 1])
                .to_owned();
            replay.apply(event, def, &faction, &n.name)?;
            n.select_quest(slot)?;
        }
        ensure!(
            awards
                .values()
                .try_fold(0u64, |n, &xp| n.checked_add(xp))
                .is_some_and(|total| total <= training.map_or(0, |t| t.experience)),
            "missing lesson experience"
        );
        if let Some(drop) = &self.supply_drop {
            drop.write_variable(&mut replay.variables);
        }
        ensure!(
            saved.next_mission_id == replay.next_mission_id
                && saved.variables == replay.variables
                && saved.allies == replay.allies
                && saved.escorts == replay.escorts
                && saved.payments == replay.payments
                && saved.standing == replay.standing
                && saved.lessons == replay.lessons
                && saved.taught_styles == replay.taught_styles
                && saved.rewards == replay.rewards,
            "invalid mission variables"
        );
        for (n, expected) in self.npcs.iter().zip(actors) {
            ensure!(
                n.completed == expected.completed
                    && n.quests().count() == expected.quests().count(),
                "invalid mission offers"
            );
            for (q, start) in n.quests().zip(expected.quests()) {
                let def = &c.data.missions()[&q.id];
                ensure!(
                    q.id == start.id
                        && q.native_uid == start.native_uid
                        && q.followup_of == start.followup_of
                        && q.accepted_at == start.accepted_at
                        && q.deadline == start.deadline
                        && (q.status == start.status
                            || (start.status == QuestStatus::Active
                                && q.status == QuestStatus::Failed))
                        && (q.status != QuestStatus::Failed
                            || !def.events.lethal_failure
                            || !n.alive()),
                    "mission history mismatch"
                );
                if let Some(QuestEvidence::Field {
                    progress: FieldProgress::Dialogue { agreed, .. },
                    ..
                }) = &q.evidence
                {
                    ensure!(
                        contacts.remove(&(n.id, &q.id)).unwrap_or_default() == *agreed,
                        "changed mission contacts"
                    );
                }
            }
        }
        ensure!(
            contacts
                .keys()
                .all(|&(id, key)| self.npcs[id as usize - 1].completed.contains(key)),
            "missing contact evidence"
        );
        Ok(())
    }
}
