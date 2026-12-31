//! Check catalog identities and all active and parked occupancy before
//! replacing the recipient world. Never spawn a second copy on restore.
use super::features::{Case, Feature};
use super::{NpcGear, QuestStatus, State, World, MAX_NPCS, MAX_STOCK};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

/// Only imported residents walk on webs, and the dead are never caught.
pub(super) const WEBS: Feature = Feature {
    name: "webs",
    check: Some(|case| {
        let (npc, enabled) = (case.npc, case.saved.web_rolls.is_some());
        let web_walker = case.start.map_or_else(
            || {
                case.world
                    .distant_for_npc(case.npc)
                    .is_some_and(|d| d.web_walker())
            },
            |n| n.web_walker,
        );
        ensure!(
            npc.webbed <= 3
                && (npc.webbed == 0 || (npc.alive() && enabled))
                && npc.web_walker == web_walker
                && (!npc.web_walker || enabled),
            "invalid resident webs"
        );
        Ok(())
    }),
    ..Feature::NONE
};

#[cfg(feature = "lua")]
pub(super) const PROGRESS: Feature = Feature {
    name: "progress",
    check: Some(|case| {
        ensure!(
            case.npc.rpg.is_none()
                || case
                    .world
                    .lua_rpg()
                    .is_some_and(|r| r.shared_kills.is_some()),
            "unexpected RPG character"
        );
        Ok(())
    }),
    ..Feature::NONE
};

/// The order in which things were pocketed depends on who handed them over.
fn sorted(gear: Option<NpcGear>) -> Option<NpcGear> {
    gear.map(|mut gear| {
        gear.carried.sort_unstable();
        gear
    })
}

impl World<'_> {
    /// Before 0.219.0 a stolen thing left the pockets of a resident and no
    /// record said so. Add the record, else such a game does not open.
    fn explain_stolen_gear(&self, mut saved: State) -> State {
        let old = self.ownership_enabled() && !self.in_wave(super::super::gates::NPC_THEFT_RECORDS);
        let Some(community) = self.community.as_ref().filter(|_| old) else {
            return saved;
        };
        let mut stolen = Vec::new();
        for (npc, start) in saved.npcs.iter().zip(&community.state.npcs) {
            if !npc.alive() || npc.exchanged() {
                continue;
            }
            let case = Case {
                world: self,
                saved: &saved,
                npc,
                start: Some(start),
            };
            let had = case.gear(saved.expected_gear(start, &community.medicine));
            let has = |id: &u64| npc.gear.iter().flat_map(NpcGear::ids).any(|own| own == *id);
            let had = had.into_iter().flat_map(|gear| gear.carried);
            stolen.extend(had.filter(|id| !has(id)).map(|id| (npc.id, id)));
        }
        for (id, item) in stolen {
            if let Some(npc) = saved.npcs.iter_mut().find(|n| n.id == id) {
                npc.forget_item(item);
            }
        }
        saved
    }

    pub(in crate::world) fn restore_community(
        &mut self,
        saved: Option<&State>,
        initial: Option<&crate::character::Training>,
        own: Option<&crate::character::Training>,
    ) -> Result<()> {
        ensure!(
            saved.is_some() == self.community.is_some(),
            "community rule mismatch"
        );
        let Some(saved) = saved else { return Ok(()) };
        let saved = &self.explain_stolen_gear(saved.clone());
        self.restore_random_npcs(saved)?;
        let community = self.community.as_ref().expect("enabled");
        let data = &community.data;
        saved.validate_rescues()?;
        saved.check_abilities(&self.stat_range())?;
        saved.check_cat_cages(self)?;
        self.validate_native_actions(saved)?;
        self.validate_scenario(saved)?;
        self.validate_refuge(saved)?;
        self.validate_ranch(saved)?;
        self.validate_ranch_arrivals(saved)?;
        self.validate_drop(saved)?;
        self.validate_hospital(saved)?;
        self.validate_convoy(saved)?;
        self.validate_factory(saved)?;
        self.validate_distant(saved)?;
        ensure!(!self.needs_cabin_stock(saved), "missing cabin supplies");
        // Permanent IDs are never recycled, even when a resident dies or
        // moves away. Original residents must survive as the same records.
        ensure!(
            community.state.npcs.iter().all(|n| {
                saved.npcs.get(n.id as usize - 1).is_some_and(|saved| {
                    n.template == saved.template
                        && (saved.exchanged() || n.strength == saved.strength)
                        && saved.native_contact == n.native_contact
                })
            }),
            "missing or replaced starting resident"
        );
        ensure!(
            saved.rules == community.state.rules
                && saved.web_rolls.is_some() == community.state.web_rolls.is_some()
                && saved.npcs.len() <= MAX_NPCS
                && saved.valid_factions(data),
            "NPC rules changed"
        );
        ensure!(
            saved.populated.iter().all(|id| self.zone_map(id).is_some()),
            "unknown settlement zone"
        );
        // A guard who followed the survivor upstairs retains the faction
        // assigned on arrival. Recruitment is checked by event replay.
        let hub = saved
            .populated
            .iter()
            .filter_map(|id| self.zone_map(id))
            .find(|m| m.hub_stop().is_some_and(|stop| stop > 0));
        let mut starting_factions = Vec::with_capacity(saved.npcs.len());
        let mut occupied = BTreeSet::new();
        let mut recipes = std::collections::BTreeSet::new();
        let mut kills = 0_u64;
        for (i, n) in saved.npcs.iter().enumerate() {
            let map = self.zone_map(&n.zone).context("unknown NPC zone")?;
            let start = community.state.npcs.get(i);
            if n.template == super::hallu::HALLU_NPC_TEMPLATE {
                let class = data
                    .classes()
                    .get(super::hallu::HALLU_CLASS)
                    .context("unknown NC_HALLU class")?;
                let [low, high] = class
                    .strength
                    .map(|v| (8 + i32::from(v)).clamp(1, 40) as u16);
                let case = Case {
                    world: self,
                    saved,
                    npc: n,
                    start,
                };
                ensure!(
                    self.in_wave(super::super::gates::COMBAT_HALLUCINATIONS)
                        && start.is_none()
                        && n.id as usize == i + 1
                        && n.name == class.name
                        && data.factions().contains_key(&n.faction)
                        && !n.hostile
                        && n.alive() == n.features.hallu.is_some()
                        && n.features
                            == super::Features {
                                hallu: n.features.hallu.clone(),
                                ..super::Features::default()
                            }
                        && n.duty == super::Duty::Guard
                        && n.field_role.is_none()
                        && n.webbed == 0
                        && !n.web_walker
                        && n.gear.is_none()
                        && n.stock.is_empty()
                        && n.stocked_items.is_empty()
                        && n.completed.is_empty()
                        && n.credit == 0
                        && n.debt == 0
                        && n.kills == 0
                        && n.food_kcal == 0
                        && n.water == 0
                        && n.moves == 0
                        && n.quest.is_none()
                        && n.other_quests.is_empty()
                        && n.native_contact.is_none()
                        && n.script_values.is_empty()
                        && (low..=high).contains(&n.strength)
                        && n.hp <= n.max_hp()
                        && map.at(n.position).is_some()
                        && (!n.alive()
                            || self.stands_or_rides(map, n.position)
                            || self.may_hover(map, n.position)),
                    "invalid hallucination resident"
                );
                case.check()?;
                if n.alive() {
                    let actors = if n.zone == self.active_zone() {
                        ensure!(n.position != self.player, "NPC on player");
                        self.monsters()
                    } else {
                        &self.zones.parked[&n.zone].monsters
                    };
                    ensure!(
                        occupied.insert((&n.zone, n.position))
                            && !actors.iter().any(|a| a.position == n.position),
                        "NPC on occupied square"
                    );
                }
                starting_factions.push(n.faction.as_str());
                continue;
            }
            let template = data
                .templates()
                .get(&n.template)
                .context("unknown NPC template")?;
            let guard_home =
                hub.filter(|_| i >= community.state.npcs.len() && saved.recruited(n.id));
            let initial = saved.initial_faction(template, guard_home.unwrap_or(map));
            starting_factions.push(initial);
            let [low, high] = data.classes()[&template.class]
                .strength
                .map(|v| (8 + i32::from(v)).clamp(1, 40) as u16);
            let distant = start
                .is_none()
                .then(|| community.distant_for_template(&n.template))
                .flatten();
            let case = Case {
                world: self,
                saved,
                npc: n,
                start,
            };
            let exchanged = n.exchanged();
            let gear_ok = if exchanged
                || start.is_none() && self.in_wave(super::super::gates::NPC_STARTING_GEAR)
            {
                n.gear.as_ref().map_or(true, |g| {
                    n.alive() && g.ids().all(|id| self.cargo_item(id).is_some())
                })
            } else {
                let left = start.and_then(|n| saved.expected_gear(n, &community.medicine));
                sorted(n.gear.clone()) == sorted(case.gear(left))
            };
            ensure!(
                n.id as usize == i + 1
                    && (exchanged || template.name == n.name)
                    && n.faction == saved.expected_faction(n.id, initial)
                    && n.hostile
                        == case.hostile(
                            template.hostile
                                || saved
                                    .faction_rule(data, &n.faction)
                                    .context("unknown saved NPC faction")?
                                    .hostile
                                || saved.claim_hostility(n.id)
                                || n.field_role
                                    .as_deref()
                                    .and_then(|m| saved.claimed_target(n.id, m))
                                    == Some(true)
                                || saved.challenged(n.id)
                        )
                    && gear_ok
                    && (exchanged || (low..=high).contains(&n.strength))
                    && n.hp <= n.max_hp()
                    && n.moves <= 5_000_000
                    && (n.credit == 0 || n.debt == 0)
                    && u64::from(n.debt)
                        <= start.map_or_else(
                            || distant.map_or(0, |d| u64::from(d.owed_debt())),
                            |n| u64::from(n.debt),
                        ) + saved.lent(n.id)
                    && if start.is_some() {
                        true
                    } else if let Some(d) = distant {
                        n.native_contact.as_ref() == Some(&d.contact)
                    } else {
                        n.native_contact.is_none()
                    }
                    && (n.script_values.is_empty()
                        || (self.in_wave(super::super::gates::LUA_LIVE_API)
                            && super::super::tactics::valid_script_values(&n.script_values))),
                "invalid NPC statistics"
            );
            if let Some(mission) = &n.field_role {
                ensure!(saved.claimed_target(n.id,mission).is_some() || saved.npcs.iter().filter_map(|giver|giver.quest.as_ref()).any(|q|{
                    q.id==*mission && matches!(&q.evidence,
                        Some(super::QuestEvidence::Field{progress:super::FieldProgress::Eliminate{npc,..},..}) if *npc==n.id)
                }),"invalid assignment target");
            }
            case.check()?;
            kills += u64::from(n.kills);
            ensure!(
                map.at(n.position).is_some()
                    && (!n.alive()
                        || self.stands_or_rides(map, n.position)
                        || self.may_hover(map, n.position)),
                "invalid NPC position"
            );
            if n.alive() {
                let actors = if n.zone == self.active_zone() {
                    ensure!(n.position != self.player, "NPC on player");
                    self.monsters()
                } else {
                    &self.zones.parked[&n.zone].monsters
                };
                ensure!(
                    occupied.insert((&n.zone, n.position))
                        && !actors.iter().any(|a| a.position == n.position),
                    "NPC on occupied square"
                );
            }
            ensure!(
                n.stock.len() <= MAX_STOCK
                    && n.stock
                        .iter()
                        .all(|(name, count)| *count > 0 && self.stocks(name)),
                "invalid shop inventory"
            );
            if let Some(source) =
                start.filter(|old| old.quest.as_ref().is_some_and(|q| q.native_uid.is_some()))
            {
                self.validate_native_jobs(source, n, &mut recipes, saved)?;
                continue;
            }
            if let Some(d) = distant.filter(|d| d.has_native_job()) {
                let source = d.job_baseline(n);
                self.validate_native_jobs(&source, n, &mut recipes, saved)?;
                continue;
            }
            let badge = saved.tracker_badge(n.id);
            // A mission that a reply gave stands beside the chain.
            let own = |id: &str| !n.gave(id);
            let ids: BTreeSet<_> = n.quests().map(|q| &q.id).collect();
            ensure!(
                ids.len() == n.quests().count()
                    && (ids.iter().all(|id| own(id))
                        || self.in_wave(super::super::gates::NPC_DIALOGUE_PROGRESS)),
                "unexpected given mission"
            );
            let mut chain = n.quests().filter(|q| own(&q.id));
            let main = chain.next();
            ensure!(
                chain.next().is_none()
                    && main.map_or(badge.is_none(), |q| q.native_uid == badge
                        && q.followup_of.is_none()),
                "unexpected BN mission instance"
            );
            let mut expected = template.mission.as_ref();
            let mut finished = BTreeSet::new();
            let mut visited = BTreeSet::new();
            while let Some(id) =
                expected.filter(|id| n.completed.contains(*id) || saved.exposed_job(n.id, id))
            {
                ensure!(visited.insert(id), "cyclic completed mission");
                let def = data
                    .missions()
                    .get(id)
                    .context("unknown completed mission")?;
                if n.completed.contains(id) {
                    finished.insert(id);
                    recipes.extend(def.recipes.iter().cloned());
                } else if main.is_some_and(|q| q.id == *id) {
                    break;
                }
                if main.is_some_and(|q| q.id == *id && q.status == QuestStatus::Completed) {
                    break;
                }
                expected = if saved.events.is_some() {
                    def.assigned_visit(data)
                        .map(|d| &d.id)
                        .or_else(|| data.route_followup(def))
                } else {
                    def.followup.as_ref()
                };
            }
            ensure!(
                finished.len() == n.completed.iter().filter(|id| own(id)).count()
                    && expected == main.map(|q| &q.id),
                "invalid mission history"
            );
            for q in n.quests() {
                let def = data.missions().get(&q.id).context("unknown mission")?;
                ensure!(
                    (q.status != QuestStatus::Offered || q.kills == 0)
                        && q.kills <= def.kills
                        && q.kills <= self.kills
                        && q.accepted_at.map_or(true, |t| t <= self.elapsed_moves)
                        && (q.status == QuestStatus::Offered) == q.accepted_at.is_none()
                        // A given mission that repeats is offered again.
                        && (q.status == QuestStatus::Completed || !own(&q.id) && def.followup.as_ref() == Some(&q.id))
                            >= n.completed.contains(&q.id)
                        && (q.status != QuestStatus::Completed || n.completed.contains(&q.id))
                        && (q.status != QuestStatus::Active
                            || (n.alive() && q.deadline.map_or(true, |v| v >= self.elapsed_moves))),
                    "invalid quest state"
                );
                self.validate_evidence(n, q, saved, &def.goal)?;
                ensure!(
                    q.status == QuestStatus::Offered || def.goal != super::Goal::Unsupported,
                    "unsupported active quest"
                );
                match (def.deadline_days, q.accepted_at, q.deadline) {
                    (Some([low, high]), Some(start), Some(end)) => {
                        let delta = end.checked_sub(start).context("invalid deadline")?;
                        ensure!(
                            delta % 100 == 0
                                && (u64::from(low) * 86400..=u64::from(high) * 86400)
                                    .contains(&(delta / 100)),
                            "invalid deadline"
                        );
                    }
                    (None, _, None) | (_, None, None) => {}
                    _ => anyhow::bail!("unexpected mission deadline"),
                }
            }
        }
        ensure!(
            kills <= u64::from(self.kills) && recipes == saved.recipes,
            "invalid NPC progress"
        );
        for (zone, camp) in &saved.camps {
            ensure!(
                zone == &camp.zone
                    && saved.factions.contains_key(&camp.faction)
                    && self
                        .zone_map(zone)
                        .and_then(|m| m.at(camp.position))
                        .is_some(),
                "invalid camp"
            );
        }
        ensure!(
            self.barters() || !saved.paid_with_goods(),
            "goods for tuition need newer rules"
        );
        saved.validate_events(
            community,
            self.elapsed_moves,
            &starting_factions,
            [initial, own.or_else(|| self.training())],
            self.map.catalog(),
            super::events::RestoreFlags {
                class_lessons: self.in_wave(super::super::gates::NPC_CLASS_LESSON),
                standard_clearance: self.in_wave(super::super::gates::W_NECROPOLIS_CLEARANCE),
            },
        )?;
        self.community.as_mut().expect("enabled").state = saved.clone();
        Ok(())
    }
}

impl World<'_> {
    /// Each native slot belongs to one immutable source uid. Repeating a
    /// mission type is valid, but replacing a completed job with an offer,
    /// enlarging the remaining time or inventing earlier kills is not.
    fn validate_native_jobs(
        &self,
        source: &super::Npc,
        current: &super::Npc,
        recipes: &mut std::collections::BTreeSet<String>,
        saved: &State,
    ) -> Result<()> {
        use QuestStatus::*;
        let data = &self.community.as_ref().expect("enabled").data;
        ensure!(
            current.quest.is_some() && current.other_quests.len() >= source.other_quests.len(),
            "missing BN mission instance"
        );
        let mut completed = std::collections::BTreeSet::new();
        for (start, q) in source.quests().zip(current.quests()) {
            let def = data
                .missions()
                .get(&start.id)
                .context("unknown native mission")?;
            ensure!(
                (self.elapsed_moves != 0 || q == start)
                    && q.native_uid == start.native_uid
                    && q.followup_of.is_none()
                    && q.id == start.id
                    && q.evidence.is_none()
                    && q.kills >= start.kills
                    && q.kills <= def.kills
                    && q.kills - start.kills <= self.kills
                    && (q.status != Active
                        || (current.alive()
                            && q.deadline.map_or(true, |end| end >= self.elapsed_moves)))
                    && (q.status != Completed
                        || q.kills == def.kills
                        || saved.claimed(current.id, q, true)),
                "invalid BN mission progress"
            );
            match start.status {
                Active => ensure!(
                    q.status != Offered
                        && q.accepted_at == start.accepted_at
                        && q.deadline == start.deadline,
                    "changed BN mission deadline"
                ),
                Offered if q.status != Offered => {
                    let accepted = q.accepted_at.context("missing BN acceptance time")?;
                    ensure!(
                        accepted < self.elapsed_moves
                            && q.deadline == def.deadline(current.id, accepted),
                        "invalid BN mission acceptance"
                    );
                }
                _ => ensure!(q == start, "changed BN mission history"),
            }
            if q.status == Completed {
                completed.insert(q.id.clone());
                recipes.extend(def.recipes.iter().cloned());
            }
        }
        // Extra local slots must be reachable by replaying the source
        // transitions. The event validator checks their exact order and clock.
        let first = self
            .community
            .as_ref()
            .and_then(|c| c.origin.as_ref())
            .and_then(|origin| origin.next_mission_id);
        for q in current.quests().skip(source.quests().count()) {
            let def = data.missions().get(&q.id).context("unknown BN follow-up")?;
            ensure!(
                self.mission_variables().is_some()
                    && match (first, q.native_uid, q.followup_of) {
                        (None, None, None) => true,
                        (Some(start), Some(uid), Some(parent)) =>
                            parent > 0 && parent < uid && uid as u32 >= start,
                        _ => false,
                    }
                    && q.evidence.is_none()
                    && q.kills <= self.kills
                    && q.kills <= def.kills
                    && (q.status != Offered || q.kills == 0)
                    && (q.status != Active
                        || (current.alive()
                            && q.deadline.map_or(true, |end| end >= self.elapsed_moves)))
                    && (q.status != Completed
                        || q.kills == def.kills
                        || saved.claimed(current.id, q, true)),
                "invalid BN follow-up progress"
            );
            if q.status == Completed {
                completed.insert(q.id.clone());
                recipes.extend(def.recipes.iter().cloned());
            }
        }
        ensure!(completed == current.completed, "invalid BN mission history");
        Ok(())
    }
}
