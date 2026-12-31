//! Replay the small set of transitions which can write dialogue state or
//! unlock another offer. Inventory, rewards, clocks and AI stay untouched.
use super::super::{Community, FieldProgress, QuestEvidence, State};
use super::{
    finish, CommunityCatalog, EventState, Goal, Npc, Objective, Phase, Quest, QuestStatus,
};
use anyhow::{ensure, Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::RangeInclusive,
};

pub(in crate::world::community) struct RestoreFlags {
    pub class_lessons: bool,
    pub standard_clearance: bool,
}

fn initial(saved: &Npc, source: Option<&Npc>, catalog: &CommunityCatalog) -> Npc {
    let mut n = saved.clone();
    n.completed.clear();
    if let Some(source) = source {
        n.quest.clone_from(&source.quest);
        n.other_quests.clone_from(&source.other_quests);
    } else {
        // Somebody whom the survivor only imagined has no template.
        let template = catalog.templates().get(&n.template);
        n.quest = template.and_then(|t| Some(Quest::offered(t.mission.clone()?)));
        n.other_quests.clear();
    }
    n
}

impl EventState {
    /// Every ability of the survivor that this journal keeps. The replay
    /// has no world, so it only refuses what no campaign can contain.
    fn abilities(&self) -> impl Iterator<Item = u8> + '_ {
        let steps = self.history.iter().flat_map(|step| {
            let claim = step.claim.iter().flat_map(|c| c.abilities());
            let study = match step.phase {
                Phase::Study(work) => Some(work),
                _ => None,
            };
            let course = step.lesson.iter().filter_map(|l| l.intelligence());
            claim
                .chain(study.into_iter().flat_map(|w| w.abilities()))
                .chain(course)
        });
        steps.chain(self.spell_training.iter().flat_map(|t| t.abilities()))
    }
}

impl State {
    /// Games before a wider range of abilities never recorded one beyond theirs.
    pub(in crate::world::community) fn check_abilities(
        &self,
        range: &RangeInclusive<u8>,
    ) -> Result<()> {
        ensure!(
            self.events
                .iter()
                .flat_map(EventState::abilities)
                .all(|n| range.contains(&n)),
            "recorded ability outside {range:?}"
        );
        Ok(())
    }

    pub(in crate::world::community) fn recruited(&self, id: u32) -> bool {
        self.events.as_ref().is_some_and(|e| e.allies.contains(&id))
    }

    pub(in crate::world::community) fn validate_events(
        &self,
        c: &Community,
        now: u64,
        starting_factions: &[&str],
        [initial_training, training]: [Option<&crate::character::Training>; 2],
        data: &crate::Catalog,
        flags: RestoreFlags,
    ) -> Result<()> {
        let RestoreFlags {
            class_lessons,
            standard_clearance,
        } = flags;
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
            .map(|(i, n)| {
                if let Some(source) = c.state.npcs.get(i) {
                    initial(n, Some(source), &c.data)
                } else if let Some(d) = c.distant_for_template(&n.template) {
                    let base = d.job_baseline(n);
                    initial(n, Some(&base), &c.data)
                } else {
                    initial(n, None, &c.data)
                }
            })
            .collect();
        // New campaigns replay each teacher's credit independently of the
        // saved final amount. Later arrivals have no opening credit or debt.
        if replay.private.is_some() {
            for (index, actor) in actors.iter_mut().enumerate() {
                if let Some(source) = c.state.npcs.get(index) {
                    actor.credit = source.credit;
                    actor.debt = source.debt;
                } else if let Some(d) = c.distant_for_template(&actor.template) {
                    actor.credit = d.owed_credit();
                    actor.debt = d.owed_debt();
                } else {
                    actor.credit = 0;
                    actor.debt = 0;
                }
            }
        }
        let mut contacts: BTreeMap<(u32, &str), BTreeSet<u32>> = BTreeMap::new();
        // An active, non-suspendable BN reading can only occupy the
        // interval before the first other action in the new world.
        let mut last = saved.replay_native_reading(&mut replay, data, now)?;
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
        replay.check_practice_exercise(data, initial_training, training, &mut awards)?;
        let mut readings = saved.readings(data, initial_training, training);
        for (index, event) in saved.history.iter().enumerate() {
            readings.before(&mut replay, &mut last, event.at, &mut awards)?;
            ensure!(
                last.map_or(true, |v| v < event.at) && event.at < now,
                "invalid mission event time"
            );
            last = Some(event.at);
            let id = event.giver;
            ensure!(
                event.claim.is_none()
                    || (matches!(event.phase, Phase::Report | Phase::Caught)
                        && !event.unpaid
                        && event.lesson.is_none()),
                "invalid claim event"
            );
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
                    topic.available(mission, resident, actors.iter(), standard_clearance),
                    "invalid expedition contact"
                );
            }
            replay.replay_tracker(c, &mut actors, event)?;
            if replay.replay_dave(&c.data, &mut actors, &saved.history[..index], event)? {
                continue;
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
                ensure!(
                    !work.after_private
                        || index.checked_sub(1).is_some_and(|i| {
                            let previous = &saved.history[i];
                            previous.giver == id
                                && matches!(previous.phase,
                            Phase::Private(booking @ super::private::Booking::Start{..})
                            if booking.end(previous.at).ok()==Some(event.at))
                        }),
                    "lesson does not follow enrollment"
                );
                let end = replay.study_step(event, work, initial_training, data)?;
                ensure!(end <= now, "unfinished study interval");
                let lesson = &replay.lessons.as_ref().expect("validated lesson")[&id];
                work.check_student(lesson, training, &mut awards)?;
                last = Some(end - 1);
                continue;
            }
            if let Some(lesson) = &event.lesson {
                ensure!(
                    matches!(event.phase, Phase::Report | Phase::Private(_))
                        && lesson.matches_teacher(c, n, data)
                        && lesson.matches_student(training),
                    "invalid lesson teacher"
                );
                ensure!(
                    lesson.matches_spell_class(
                        data,
                        replay.spell_training.as_ref(),
                        initial_training,
                        class_lessons,
                    ),
                    "unavailable spell class"
                );
            }
            if let Phase::Trade(change) = event.phase {
                replay.replay_trade(event, n, change)?;
                continue;
            }
            if let Phase::Loan(amount) = event.phase {
                replay.replay_loan(event, n, amount)?;
                continue;
            }
            let faction = replay
                .rewards
                .as_ref()
                .and_then(|r| r.residents.get(&id))
                .and_then(|r| r.faction.as_deref())
                .unwrap_or(starting_factions[id as usize - 1])
                .to_owned();
            if let Phase::Private(booking) = event.phase {
                let chat = &c.data.templates()[&n.template].chat;
                replay.book(
                    event,
                    booking,
                    n,
                    c.teacher_seed.context("missing instructor seed")?,
                    chat,
                    &faction,
                )?;
                let end = booking.end(event.at)?;
                ensure!(end <= now, "unfinished training conversation");
                last = Some(end - 1);
                continue;
            }
            if matches!(event.phase, Phase::Recruit | Phase::StopEscort) {
                ensure!(
                    event.independent() && replay.change_company(id, event.phase),
                    "invalid change of company"
                );
                continue;
            }
            if event.phase == Phase::Accept && n.gave(&event.mission) {
                n.put_first(&event.mission)?;
            }
            let slot = n
                .quests()
                .position(|q| q.id == event.mission && q.native_uid == event.uid)
                .context("invalid mission event")?;
            n.select_quest(slot)?;
            let q = n.quest.as_ref().context("missing mission")?;
            ensure!(
                replay.past_claim(id, q).is_none(),
                "mission already resolved by claim"
            );
            let mut hostile = false;
            if let Some(input) = event.claim {
                ensure!(
                    input.speech <= training.map_or(0, |t| t.level("speech")),
                    "invalid speech level at claim"
                );
                ensure!(
                    input.valid_target(self, &q.id, &c.data.missions()[&q.id].goal),
                    "invalid claim target"
                );
                let record = replay
                    .claim_record(c, n, q, event.at, input)
                    .context("invalid mission claim")?;
                ensure!(
                    record.result.success == (event.phase == Phase::Report),
                    "claim outcome mismatch"
                );
                hostile = record.hostile;
                replay.store_claim(&c.data.0.claims, record)?;
            }
            let q = n.quest.as_mut().context("unknown job")?;
            let def = c.data.missions().get(&q.id).context("unknown job")?;
            ensure!(
                q.deadline.map_or(true, |end| end >= event.at),
                "expired mission event"
            );
            match event.phase {
                Phase::Accept => {
                    ensure!(
                        q.status == QuestStatus::Offered
                            && def.goal != Goal::Unsupported
                            && replay.can_accept_native(q, def),
                        "duplicate acceptance"
                    );
                    q.status = QuestStatus::Active;
                    q.accepted_at = Some(event.at);
                    q.deadline = def.deadline(id, event.at);
                }
                Phase::Vault(_) => {}
                Phase::Caught => {
                    ensure!(
                        event.claim.is_some() && event.pet_zone.is_none(),
                        "missing failed claim"
                    );
                    if !hostile {
                        finish(
                            n,
                            def,
                            &c.data,
                            c.origin.as_deref(),
                            Some(&mut replay),
                            event.at,
                            false,
                        );
                    }
                }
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
                        true,
                    );
                }
                Phase::Recruit
                | Phase::StopEscort
                | Phase::Study(_)
                | Phase::Private(_)
                | Phase::Dave(_)
                | Phase::Trade(_)
                | Phase::Loan(_) => unreachable!(),
            }
            // Report to the faction in force before the end script. A
            // mission can recruit or dismiss its own giver on completion.
            if replay.private.is_some()
                && event.phase == Phase::Report
                && !event.unpaid
                && event.lesson.is_none()
                && (def.generic_rewards
                    || !replay
                        .payments
                        .as_ref()
                        .is_some_and(|p| p.scripted_enabled()))
                && !replay.companion_after(id, &faction, def, QuestStatus::Active)
            {
                n.earn(def.value)?;
            }
            replay.apply(event, def, &faction, &n.name, standard_clearance)?;
            n.select_quest(slot)?;
        }
        readings.before(&mut replay, &mut last, now, &mut awards)?;
        ensure!(
            awards
                .values()
                .try_fold(0u64, |n, &xp| n.checked_add(xp))
                .is_some_and(|total| total <= training.map_or(0, |t| t.experience)),
            "missing lesson experience"
        );
        if let Some(ranch) = &self.ranch {
            replay.place_foreman(&c.data, ranch.foreman)?;
        }
        if let Some(q) = self.scenario.as_ref().filter(|q| q.completed_at.is_some()) {
            let def = &c.data.missions()[&q.id];
            if def.scenario_hunt() {
                replay.finish_scenario_hunt(def);
            }
        }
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
                && saved.spell_training == replay.spell_training
                && saved.private == replay.private
                && saved.claims == replay.claims
                && saved.tracker == replay.tracker
                && saved.hordes == replay.hordes
                && saved.packs == replay.packs
                && saved.city_rules == replay.city_rules
                && saved.cat_rules == replay.cat_rules
                && saved.contained_rules == replay.contained_rules
                && saved.cat_seed == replay.cat_seed
                && saved.rewards == replay.rewards,
            "invalid mission variables"
        );
        for (n, expected) in self.npcs.iter().zip(actors) {
            replay.validate_tracker_actor(c, n)?;
            ensure!(
                (saved.private.is_none() || n.balance() == expected.balance())
                    && n.completed == expected.completed
                    && n.quests().count() == expected.quests().count(),
                "invalid mission offers"
            );
            for (q, start) in n.quests().zip(expected.quests()) {
                let def = &c.data.missions()[&q.id];
                ensure!(
                    q.id == start.id
                        && replay
                            .past_claim(n.id, q)
                            .map_or(true, |r| r.matches_progress(q))
                        && q.native_uid == start.native_uid
                        && q.followup_of == start.followup_of
                        && q.accepted_at == start.accepted_at
                        && q.deadline == start.deadline
                        && (q.status == start.status
                            || (start.status == QuestStatus::Active
                                && q.status == QuestStatus::Failed))
                        && (q.status != QuestStatus::Failed
                            || self.claimed(n.id, q, false)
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
