//! Dialogue, equipment offers, mission conditions and finite barter stock.
use super::{distance, events::Phase, Duty, Gift, Goal, QuestStatus, Reputation, World, MAX_STOCK};
use crate::{community::Camp, random::Random, world::gates, Freshness, MOVES_PER_TURN};
use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NpcAction {
    Talk,
    Dave(super::DaveReply),
    Persuade,
    Intimidate,
    Follow,
    Guard,
    Settle,
    Forage,
    /// Set a companion to work alone.
    Work(super::LaborKind),
    StopWork,
    Accept,
    ClaimVictory,
    Complete {
        skills: BTreeMap<String, u8>,
    },
    Volunteer {
        skills: BTreeMap<String, u8>,
    },
    Train {
        skills: BTreeMap<String, u8>,
        skill: String,
    },
    TrainStyle {
        skills: BTreeMap<String, u8>,
        style: String,
    },
    TrainSpell {
        skills: BTreeMap<String, u8>,
        spell: String,
    },
    AskTraining,
    PrivateLesson {
        skill: String,
    },
    PrivateStyle {
        style: String,
    },
    PrivateSpell {
        spell: String,
    },
    ResumeLesson,
    Abandon,
    Buy(String),
    Sell(u64),
    /// Trade several goods at once. A lesson can be paid in the same deal.
    Barter {
        deal: super::Deal,
        lesson: Option<Box<NpcAction>>,
    },
    Donate(u64),
    /// Start a conversation, or go on with the open one.
    Open,
    /// Choose a reply of the open topic by its place in the list.
    Reply(usize),
    Leave,
}

#[derive(Clone, Debug, Serialize)]
pub struct Conversation {
    pub id: u32,
    pub greeting: String,
    /// The greeting for a screen in another language.
    #[serde(skip)]
    pub speech: super::Speech,
    pub offer: Option<String>,
    pub advice: Option<String>,
    pub reputation: Reputation,
    pub stock: BTreeMap<String, u32>,
    /// The open topic with its replies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub talk: Option<super::TalkView>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct NpcReport {
    pub id: u32,
    pub credit: u32,
    pub received: Vec<u64>,
    pub learned: Vec<String>,
    pub completed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim: Option<super::ClaimResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub talk: Option<super::TalkStep>,
    pub message: String,
    pub elapsed: u64,
}

/// How long BN `ACT_SOCIALIZE` takes.
const CHAT: u32 = 600 * MOVES_PER_TURN;

impl World<'_> {
    /// BN permits a visible conversation target within two submaps.
    /// This does not allow trading, recruiting or reporting at a distance.
    pub fn in_talking_range(&self, npc: &super::Npc) -> bool {
        self.npc_in_reach(npc)
            || (self.mission_chains_enabled()
                && npc.zone == self.active_zone()
                && distance(self.player, npc.position) <= 24
                && self.person_contact(npc.id)
                && self.can_see(npc.position))
    }

    /// Keep ordinary interactions adjacent, including the established
    /// exception for the scientists behind a low, transparent sandbag.
    pub fn npc_in_reach(&self, npc: &super::Npc) -> bool {
        let at = npc.position;
        match distance(self.player, at) {
            1 => true,
            2 if self.map.faction_owner(at) == Some(npc.faction.as_str()) => {
                crate::Direction::ALL.into_iter().any(|d| {
                    self.player.neighbor(d).is_some_and(|mid| {
                        mid.neighbor(d) == Some(at)
                            && self.map.at(mid).is_some_and(|c| {
                                c.transparent()
                                    && c.furniture.is_some_and(|f| f.id == "f_sandbag_half")
                            })
                    })
                })
            }
            _ => self.speaks_through_intercom(npc),
        }
    }

    /// BN `iexamine::intercom` calls `talk_to`: the speaker behind the
    /// intercom talks as if they stood there, seen or not.
    fn speaks_through_intercom(&self, npc: &super::Npc) -> bool {
        self.in_wave(crate::world::gates::W_NERVE_CLUSTER)
            && npc.zone == self.active_zone()
            && self.intercom_voice(npc)
            && crate::Direction::ALL.into_iter().any(|d| {
                self.player
                    .neighbor(d)
                    .filter(|&p| self.examine_action(p) == Some("intercom"))
                    .is_some_and(|p| self.intercom_speaker(p) == Some(npc.id))
            })
    }

    pub(in crate::world) fn can_talk(&self, id: u32) -> Result<()> {
        self.check_npc_range(id, false)
    }

    fn check_npc_range(&self, id: u32, speech: bool) -> Result<()> {
        let npc = self.npc(id).context("unknown NPC")?;
        ensure!(!self.is_left_body(id), "your own body cannot talk");
        ensure!(
            self.hp > 0
                && npc.alive()
                && !npc.hostile
                && npc.zone == self.active_zone()
                && if speech {
                    self.in_talking_range(npc)
                } else {
                    self.npc_in_reach(npc)
                },
            "no friendly survivor adjacent"
        );
        Ok(())
    }

    pub(crate) fn npc_topic(&self, id: u32) -> Result<&str> {
        self.check_npc_range(id, true)?;
        self.speaker_topic(id)
    }

    /// The caller has checked the range for its own kind of conversation.
    pub(super) fn speaker_topic(&self, id: u32) -> Result<&str> {
        let n = self.npc(id).context("unknown NPC")?;
        let templates = self.community.as_ref().expect("enabled").data.templates();
        // Somebody whom the survivor only imagines has no template.
        let topic = &templates.get(&n.template).context("nobody is there")?.chat;
        if n.template == "refugee_beggar2"
            && n.completed.contains(super::roof_permission::JOB)
            && self
                .community
                .as_ref()
                .expect("enabled")
                .data
                .permission_region()
                .is_some()
        {
            return Ok(super::roof_permission::NEXT);
        }
        if topic == "TALK_TCLHSCIENTIST_DOCMISSION"
            && self
                .mission_definition("MISSION_TCL_CLEANUP_1")
                .is_some_and(|q| q.encounter().is_some())
        {
            let state = self.mission_variables().and_then(|v| v.residents.get(&id));
            return Ok(
                match state
                    .and_then(|vars| vars.get("npctalk_var_mission_docmission_5_cleanup_killed"))
                    .map(String::as_str)
                {
                    Some("yes") => "TALK_TCLHSCIENTIST_DESCRIBE_SAFE",
                    Some("no") => "TALK_TCLHSCIENTIST_DESCRIBE_NOTSAFE",
                    _ => "TALK_TCLHSCIENTIST_DESCRIBE",
                },
            );
        }
        let friendly = self
            .mission_rewards()
            .and_then(|r| r.residents.get(&id))
            .is_some_and(|r| {
                r.faction.as_deref().is_some_and(|f| {
                    f == "no_faction" || f.strip_prefix("solo_") == Some(n.name.as_str())
                }) || (r.thanked && topic != "TALK_FRIEND")
            });
        Ok(if friendly {
            "TALK_STRANGER_FRIENDLY"
        } else {
            topic
        })
    }
    #[cfg(feature = "lua")]
    pub fn dialogue_line(&self, topic: &str) -> Option<&str> {
        self.community
            .as_ref()?
            .data
            .0
            .greetings
            .get(topic)
            .map(String::as_str)
    }
    pub fn talk_npc(&self, id: u32) -> Result<Conversation> {
        let topic = self.npc_topic(id)?;
        let n = self.npc(id).expect("nearby");
        let data = &self.community.as_ref().expect("enabled").data;
        let template = &data.templates()[&n.template];
        let known = || data.0.greetings.get(topic);
        let speech = self
            .dave_dialogue(id)
            .map(|d| d.greeting.into())
            .or_else(|| self.talk_greeting(id, topic))
            .or_else(|| known().map(|line| line.as_str().into()))
            .unwrap_or_else(|| data.classes()[&template.class].description.as_str().into());
        let nearby = self.npc_in_reach(n);
        let quest = self.npc_quest(id).filter(|_| nearby);
        let stock = n
            .stock
            .keys()
            .filter(|_| nearby)
            .filter_map(|name| Some((name.clone(), self.npc_buy_price(id, name)?)))
            .collect();
        Ok(Conversation {
            id,
            greeting: speech.text(),
            speech,
            stock,
            offer: quest.map(|q| q.offer.clone()),
            advice: quest.map(|q| q.advice.clone()),
            reputation: self.reputation(&n.faction).expect("checked faction"),
            talk: self.conversation(id),
        })
    }

    pub fn npc_buy_price(&self, id: u32, name: &str) -> Option<u32> {
        let n = self.npc(id)?;
        n.stock.get(name)?;
        if self.barters() {
            return u32::try_from(self.stock_price(id, name)?).ok();
        }
        let likes = self.reputation(&n.faction)?.likes.clamp(-50, 50);
        let raw = u64::from(self.trade_base(name)?) * (120 - i32::from(likes) / 2) as u64;
        u32::try_from(raw.div_ceil(100)).ok()
    }

    /// None if the merchant does not take this item. A stock is a mere count,
    /// so an item with a label or other state of its own cannot join it.
    pub fn npc_sell_price(&self, id: u32, item: u64) -> Option<u32> {
        if self.barters() {
            let price = self.offer_price(id, item)?;
            return u32::try_from(price)
                .ok()
                .filter(|_| self.item_state(item).is_none());
        }
        self.plain_price(id, item)
            .filter(|_| self.item_state(item).is_none())
    }

    /// Whether only a label, a note or other state of its own keeps this
    /// item from a sale.
    pub fn npc_refuses_state(&self, id: u32, item: u64) -> bool {
        let price = if self.barters() {
            self.offer_price(id, item).map(drop)
        } else {
            self.plain_price(id, item).map(drop)
        };
        self.item_state(item).is_some() && price.is_some()
    }

    /// Whether the contents of this container keep it from a sale: from the
    /// moves gate on only those that a stock cannot count.
    pub fn npc_refuses_contents(&self, id: u32, item: u64) -> bool {
        self.in_wave(gates::ITEMS_NESTED_STORAGE_MOVES)
            && !self.stocked_container(item)
            && self.npc(id).is_some()
            && !self.occupied_carrier(item)
            && self.sellable_when_empty(item)
            && self.sale_lot(item).is_none()
    }

    /// Containers with contents currently held in this resident's shop beside
    /// the per-kind counts in `stock`.
    pub fn npc_stocked_items(&self, id: u32) -> &[u64] {
        self.npc(id).map_or(&[], |n| n.stocked_items.as_slice())
    }

    /// The price to buy back a stocked container with its contents.
    pub fn npc_buy_item_price(&self, id: u32, item: u64) -> Option<u32> {
        let n = self.npc(id)?;
        if !n.stocked_items.contains(&item) {
            return None;
        }
        if self.barters() {
            return self
                .buy_stocked_item_price(n, item)
                .and_then(|p| u32::try_from(p).ok());
        }
        let base = u64::try_from(self.container_tree_price(item)?).ok()?;
        let likes = self.reputation(&n.faction)?.likes.clamp(-50, 50);
        let raw = base * (140 - i32::from(likes) / 2) as u64;
        Some((raw / 100).max(1) as u32)
    }

    fn plain_price(&self, id: u32, item: u64) -> Option<u32> {
        if self.occupied_carrier(item) || self.carried_creature(item).is_some() {
            return None;
        }
        let n = self.npc(id)?;
        let likes = self.reputation(&n.faction)?.likes.clamp(-50, 50);
        // BN item::price adds up the item and everything inside it.
        let base = if self.stocked_container(item) {
            u64::try_from(self.container_tree_price(item)?).ok()?
        } else {
            let lot = self.sale_lot(item)?;
            lot.iter().try_fold(0_u64, |sum, name| {
                Some(sum + u64::from(self.trade_base(name)?))
            })?
        };
        let raw = base * (60 + i32::from(likes) / 2) as u64;
        Some((raw / 100).max(1) as u32)
    }

    pub(super) fn earn_trust(&mut self, id: u32, points: i16) {
        let community = self.community.as_mut().expect("enabled");
        let faction = community.state.npcs[id as usize - 1].faction.clone();
        let r = community.state.trust_mut(&faction);
        r.likes = r.likes.saturating_add(points);
        r.respect = r.respect.saturating_add(points.signum());
    }

    pub fn mission_target_available(&self, id: u32, index: usize) -> bool {
        self.npc(id)
            .and_then(|n| n.quests().nth(index))
            .is_some_and(|q| {
                self.mission_definition(&q.id)
                    .is_some_and(|def| self.native_offer_available(q, def))
            })
    }

    /// Whether direct Follow orders require the resident to already be an ally.
    /// In Bright Nights, recruitment happens through dialogue (`talk_function::follow`)
    /// or mission scripts; legacy valley campaigns keep direct menu recruitment.
    pub fn follow_requires_ally(&self) -> bool {
        self.in_wave(gates::NPC_FOLLOW_ALLY) && self.map.native.is_some()
    }

    /// Whether the survivor menu can order this resident to follow.
    pub fn can_order_follow(&self, id: u32) -> bool {
        let Some(npc) = self.npc(id) else {
            return false;
        };
        npc.alive() && !npc.hostile && (!self.follow_requires_ally() || self.is_ally(npc))
    }

    /// Apply BN `talk_function::follow` (recruit into the party and set `Duty::Follow`)
    /// or resume following for an already-recruited ally.
    pub(super) fn recruit_follow(&mut self, id: u32) -> Result<()> {
        let faction = self.npc(id).expect("registered").faction.clone();
        ensure!(
            self.reputation(&faction).is_some_and(|r| r.likes >= 0),
            "faction distrusts you"
        );
        self.end_labor(id);
        let returns = self.is_ally(self.npc(id).expect("registered"));
        self.change_company(id, Phase::Recruit);
        self.clear_orders_on_leave(id);
        self.npc_mut(id).duty = Duty::Follow;
        if returns {
            self.greet_next(id, "TALK_FRIEND");
        }
        Ok(())
    }

    /// Execute on a staging copy so a missing second ingredient, a full
    /// output stack or a rejected trade cannot consume an item or a turn.
    pub fn interact_npc(&mut self, id: u32, action: NpcAction) -> Result<NpcReport> {
        self.interact_npc_quest(id, 0, action)
    }

    /// Select a mission inside the staged transaction. Its original position
    /// is restored before time advances, including on the last deadline turn.
    pub fn interact_npc_quest(
        &mut self,
        id: u32,
        index: usize,
        action: NpcAction,
    ) -> Result<NpcReport> {
        self.check_npc_range(id, action == NpcAction::Talk && index == 0)?;
        if self.vanish_hallu_npc(id) {
            return Ok(NpcReport {
                id,
                ..NpcReport::default()
            });
        }
        let trades = match &action {
            NpcAction::Buy(_) | NpcAction::Sell(_) => true,
            NpcAction::Barter { lesson, .. } => lesson.is_none(),
            _ => false,
        };
        ensure!(
            !trades || self.can_trade(id),
            "this survivor does not trade"
        );
        let settles = matches!(
            action,
            NpcAction::Accept
                | NpcAction::Abandon
                | NpcAction::ClaimVictory
                | NpcAction::Complete { .. }
                | NpcAction::Volunteer { .. }
                | NpcAction::Train { .. }
                | NpcAction::TrainStyle { .. }
                | NpcAction::TrainSpell { .. }
        );
        ensure!(
            !settles || !self.mission_claim_exposed(id, index),
            "mission already cleared"
        );
        let mut next = self.clone();
        let mut report = NpcReport {
            id,
            ..NpcReport::default()
        };
        #[cfg(feature = "lua")]
        if next.has_lua_dialogue() {
            next.lua_close_dialogue(id)?;
        }
        let resumes = action == NpcAction::ResumeLesson;
        let trains = matches!(
            action,
            NpcAction::Train { .. } | NpcAction::TrainStyle { .. } | NpcAction::TrainSpell { .. }
        );
        let private = matches!(
            action,
            NpcAction::PrivateLesson { .. }
                | NpcAction::PrivateStyle { .. }
                | NpcAction::PrivateSpell { .. }
                | NpcAction::Barter {
                    lesson: Some(_),
                    ..
                }
        );
        ensure!(
            index == 0 || !(resumes || private || action == NpcAction::AskTraining),
            "a lesson has no mission slot"
        );
        let talks = matches!(
            action,
            NpcAction::Open | NpcAction::Reply(_) | NpcAction::Leave
        );
        ensure!(index == 0 || !talks, "a conversation chooses its mission");
        let mut busy = !resumes;
        next.npc_mut(id).select_quest(index)?;
        if talks {
            busy = next.converse(id, &action, &mut report)?;
        } else if !resumes {
            next.perform_npc(id, action, &mut report)?;
        }
        if next.in_wave(super::talk::WAVE) {
            next.release_dead_riders();
            next.release_hostile_riders()?;
        }
        if settles {
            next.drop_mission_talk(id);
        }
        #[cfg(feature = "lua")]
        next.rpg_dialogue_end(id)?;
        next.npc_mut(id).select_quest(index)?;
        if report.talk.as_ref().is_some_and(|step| step.chatted) {
            next.advance_activity(CHAT)?;
        } else if busy {
            next.advance_time(next.elapsed_cost(MOVES_PER_TURN))?;
        }
        if resumes
            || ((trains || private)
                && next.can_talk(id).is_ok()
                && next.damage_taken == 0
                && next.blocked_damage == 0)
        {
            next.study_with(id, trains || private)?;
        }
        report.elapsed = next.elapsed_moves - self.elapsed_moves;
        report.credit = next.npc(id).expect("registered").credit;
        *self = next;
        Ok(report)
    }

    pub(super) fn perform_npc(
        &mut self,
        id: u32,
        action: NpcAction,
        report: &mut NpcReport,
    ) -> Result<()> {
        ensure!(
            !self.orders_enabled()
                || !self.companion_is_asleep(id)
                || matches!(action, NpcAction::Follow | NpcAction::Guard),
            "this companion is asleep"
        );
        ensure!(
            !self.is_vehicle_passenger(id)
                || !matches!(
                    action,
                    NpcAction::Guard | NpcAction::Settle | NpcAction::Forage
                ),
            "leave the vehicle before changing duties"
        );
        let claim = if action == NpcAction::ClaimVictory {
            let Some(input) = self.resolve_mission_claim(id, report)? else {
                return Ok(());
            };
            Some(input)
        } else {
            None
        };
        // Another duty ends the work of a companion.
        if matches!(
            action,
            NpcAction::Follow | NpcAction::Guard | NpcAction::Settle | NpcAction::Forage
        ) {
            self.end_labor(id);
        }
        let npc = self.npc(id).expect("registered");
        let zone = npc.zone.clone();
        let faction = npc.faction.clone();
        let unpaid = matches!(action, NpcAction::Volunteer { .. });
        let lesson = match &action {
            NpcAction::Train { skill, .. } => Some(self.enroll_for(id, skill)?),
            NpcAction::TrainStyle { style, .. } => Some(self.enroll_style(id, style)?),
            NpcAction::TrainSpell { spell, .. } => {
                ensure!(self.offers_lesson(id, 0), "no reward lesson");
                Some(self.spell_subject(id, spell)?)
            }
            _ => None,
        };
        match action {
            NpcAction::Dave(choice) => {
                self.choose_dave_reply(id, choice)?;
                if choice == super::DaveReply::Promise {
                    self.perform_npc(id, NpcAction::Accept, report)?;
                }
            }
            NpcAction::AskTraining => self.request_training(id)?,
            NpcAction::PrivateLesson { skill } => {
                let choice = self.skill_subject(id, &skill)?;
                self.buy_lesson(id, choice, None)?;
            }
            NpcAction::PrivateSpell { spell } => {
                let choice = self.spell_subject(id, &spell)?;
                self.buy_lesson(id, choice, None)?;
            }
            NpcAction::PrivateStyle { style } => {
                let choice = self.style_subject(id, &style)?;
                self.buy_lesson(id, choice, None)?;
            }
            NpcAction::Persuade => self.negotiate(id, super::Approach::Persuade, report)?,
            NpcAction::Intimidate => self.negotiate(id, super::Approach::Intimidate, report)?,
            NpcAction::Talk if self.prospectus_contact(id) => self.issue_prospectus(report)?,
            NpcAction::Talk if self.writ_contact(id) => self.issue_writ(id, None, report)?,
            NpcAction::Talk => {
                if let Some(topic) = self.vault_topic(id) {
                    self.vault_dialogue(id, topic, report)?;
                } else {
                    self.confirm_contact(id)?;
                    if let Some(approval) = self.roof_approval_message(id) {
                        report.message = approval.into();
                    }
                }
            }
            NpcAction::Follow => {
                if self.follow_requires_ally() {
                    ensure!(
                        self.is_ally(self.npc(id).expect("registered")),
                        "recruit this survivor first"
                    );
                }
                self.recruit_follow(id)?;
            }
            NpcAction::Guard => {
                let ally = self.is_ally(self.npc(id).expect("registered"));
                if ally {
                    self.greet_next(id, "TALK_FRIEND_GUARD");
                }
                self.change_company(id, Phase::StopEscort);
                let at = self.npc(id).expect("registered").position;
                if self.orders_enabled() && (ally || !self.follow_requires_ally()) {
                    self.set_order_place(id, Some(at));
                    self.set_order_rest(id, None);
                }
                self.npc_mut(id).duty = Duty::Guard;
            }
            NpcAction::Settle => {
                ensure!(npc.duty == Duty::Follow, "recruit this survivor first");
                let at = npc.position;
                let c = self.community.as_mut().expect("enabled");
                let camp = c.state.camps.entry(zone.clone()).or_insert(Camp {
                    zone,
                    position: at,
                    faction,
                    food_kcal: 0,
                    water: 0,
                });
                ensure!(distance(camp.position, at) <= 3, "outside the local camp");
                let n = &mut c.state.npcs[id as usize - 1];
                camp.food_kcal = camp
                    .food_kcal
                    .saturating_add(std::mem::take(&mut n.food_kcal));
                camp.water = camp.water.saturating_add(std::mem::take(&mut n.water));
                n.duty = Duty::Settled;
                self.change_company(id, Phase::StopEscort);
                self.clear_orders_on_leave(id);
            }
            NpcAction::Work(kind) => self.assign_labor(id, kind)?,
            NpcAction::StopWork => self.stop_labor(id)?,
            NpcAction::Forage => {
                ensure!(npc.duty == Duty::Settled, "assign a resident to forage");
                self.npc_mut(id).duty = Duty::Forage;
                self.clear_orders_on_leave(id);
            }
            NpcAction::Donate(item) => {
                ensure!(
                    self.instance(item)
                        .is_some_and(|it| self.in_bag_or_hand(&it)),
                    "carry the donation first"
                );
                let food = self.food_for_npc(item).context("not a provision")?;
                ensure!(
                    food.freshness != Freshness::Rotten
                        && !food.stats.unsafe_to_eat
                        && !self.resident_refuses(item)
                        && (food.stats.effective_kcal() > 0 || food.stats.quench > 0),
                    "unsafe or empty provision"
                );
                let calories = food.stats.effective_kcal().max(0) as u32;
                let water = food.stats.quench.max(0) as u32;
                if matches!(npc.duty, Duty::Settled | Duty::Forage) {
                    let camp = self
                        .community
                        .as_mut()
                        .expect("enabled")
                        .state
                        .camps
                        .get_mut(&zone)
                        .context("missing camp")?;
                    camp.food_kcal = camp
                        .food_kcal
                        .checked_add(calories)
                        .context("camp stores full")?;
                    camp.water = camp.water.checked_add(water).context("camp water full")?;
                } else {
                    let n = self.npc_mut(id);
                    n.food_kcal = n.food_kcal.checked_add(calories).context("food full")?;
                    n.water = n.water.checked_add(water).context("water full")?;
                }
                self.remove_portion(item, food);
                self.earn_trust(id, 1);
            }
            NpcAction::Barter { deal, lesson } => {
                self.barter(id, &deal, lesson.map(|v| *v), report)?;
            }
            NpcAction::Sell(item) if self.barters() => {
                let deal = super::Deal {
                    give: [item].into(),
                    ..Default::default()
                };
                self.barter(id, &deal, None, report)?;
            }
            NpcAction::Buy(name) if self.barters() => {
                let deal = super::Deal {
                    take: [(name, 1)].into(),
                    ..Default::default()
                };
                self.barter(id, &deal, None, report)?;
            }
            NpcAction::Sell(item) => {
                let price = self.npc_sell_price(id, item).context("cannot trade item")?;
                if self.stocked_container(item) {
                    self.store_stocked_container(item)?;
                    let n = self.npc_mut(id);
                    ensure!(n.stocked_items.len() < MAX_STOCK, "shop full");
                    n.stocked_items.push(item);
                    n.earn(price)?;
                    self.record_trade(id, i64::from(price));
                } else {
                    let lot: Vec<String> = self
                        .sale_lot(item)
                        .context("invalid trade")?
                        .into_iter()
                        .map(str::to_owned)
                        .collect();
                    self.remove_lot(item)?;
                    let n = self.npc_mut(id);
                    for name in lot {
                        ensure!(
                            n.stock.len() < MAX_STOCK || n.stock.contains_key(&name),
                            "shop full"
                        );
                        let count = n.stock.entry(name).or_default();
                        *count = count.checked_add(1).context("shop stack full")?;
                    }
                    n.earn(price)?;
                    self.record_trade(id, i64::from(price));
                }
            }
            NpcAction::Buy(name) => {
                let supply = name == "microcentrifuge" && self.negotiation(id).is_some();
                let price = self.npc_buy_price(id, &name).context("not in stock")?;
                let def = self
                    .map
                    .catalog()
                    .item_definition(&name)
                    .context("unknown item")?;
                let count = if def.count_by_charges {
                    def.default_charges.max(1)
                } else {
                    1
                };
                let n = self.npc_mut(id);
                n.credit = n
                    .credit
                    .checked_sub(price)
                    .context("insufficient trade credit")?;
                let stock = n.stock.get_mut(&name).expect("in stock");
                *stock -= 1;
                if *stock == 0 {
                    n.stock.remove(&name);
                }
                self.pay_gifts(
                    &[Gift {
                        item: name,
                        count,
                        container: None,
                    }],
                    report,
                )?;
                self.record_trade(id, -i64::from(price));
                if supply {
                    self.purchase_supply(report)?;
                }
            }
            NpcAction::Accept => {
                let quest = npc.quest.as_ref().context("no mission")?;
                ensure!(quest.status == QuestStatus::Offered, "no outstanding offer");
                ensure!(self.expedition_offer(id), "missing expedition clearance");
                let def = self.npc_quest(id).context("unknown mission")?;
                ensure!(
                    def.goal != Goal::Unsupported && self.native_offer_available(quest, def),
                    "unsupported mission objective"
                );
                if matches!(def.goal, Goal::Assignment(_)) {
                    ensure!(
                        !self.npcs().any(|other| other.id != id
                            && (other.completed.contains(&quest.id)
                                || other.quest.as_ref().is_some_and(
                                    |q| q.id == quest.id && q.status != QuestStatus::Offered
                                ))),
                        "assignment already claimed"
                    );
                }
                let now = self.elapsed_moves;
                let deadline = def.deadline(id, now);
                if self.mission_variables().is_some() {
                    report.message.clone_from(&def.events.accepted);
                }
                let convoy = def.encounter() == Some(super::Encounter::Convoy);
                let supplies = def.supplies.clone();
                let native = quest.native_uid.is_some();
                self.issue_tracker(id)?;
                self.issue_native_horde(id)?;
                if native
                    && self
                        .community
                        .as_ref()
                        .expect("enabled")
                        .data
                        .0
                        .native_provision
                {
                    self.issue_native_supplies(&supplies, report)?;
                } else {
                    self.pay_gifts(&supplies, report)?;
                }
                if convoy {
                    self.issue_convoy(report)?;
                }
                let q = self.npc_mut(id).quest.as_mut().expect("offered");
                q.status = QuestStatus::Active;
                q.deadline = deadline;
                q.accepted_at = Some(now);
                #[cfg(feature = "lua")]
                let started_id = q.id.clone();
                self.mission_event(id, Phase::Accept)?;
                self.update_objectives()?;
                #[cfg(feature = "lua")]
                self.lua_mission_start(&started_id);
            }
            NpcAction::Open | NpcAction::Reply(_) | NpcAction::Leave => {
                unreachable!("a conversation has its own transaction")
            }
            NpcAction::ResumeLesson => unreachable!("handled before the mission transaction"),
            NpcAction::ClaimVictory
            | NpcAction::Complete { .. }
            | NpcAction::Volunteer { .. }
            | NpcAction::Train { .. }
            | NpcAction::TrainSpell { .. }
            | NpcAction::TrainStyle { .. } => {
                ensure!(
                    !unpaid || self.can_decline_payment(id, 0),
                    "no optional payment"
                );
                let q = npc.quest.as_ref().context("no mission")?;
                ensure!(q.status == QuestStatus::Active, "mission is not active");
                let kills = q.kills;
                let native_pack = q.native_uid.is_some()
                    && self.native_packs_enabled()
                    && super::events::horde::is_pack(&q.id);
                let def = self.npc_quest(id).context("unknown mission")?.clone();
                if let NpcAction::Complete { skills }
                | NpcAction::Volunteer { skills }
                | NpcAction::Train { skills, .. }
                | NpcAction::TrainSpell { skills, .. }
                | NpcAction::TrainStyle { skills, .. } = action
                {
                    if self.native_analysis(q) {
                        self.report_analysis(q.native_uid.expect("native analysis"))?;
                    } else if def.encounter() == Some(super::Encounter::Convoy) {
                        self.turn_in_convoy(id)?;
                    } else {
                        self.fulfill(id, &def.goal, &skills, kills >= def.kills)?;
                    }
                }
                if claim.is_none() && matches!(def.goal, Goal::Assignment(_)) {
                    self.finish_field(id)?;
                }
                if native_pack {
                    self.issue_native_supplies(&def.rewards, report)?;
                } else {
                    self.pay_gifts(&def.rewards, report)?;
                }
                let credit = self
                    .mission_trade_credit_at(id, 0)
                    .filter(|_| !unpaid && lesson.is_none());
                self.record_mission_event(id, Phase::Report, unpaid, lesson, claim)?;
                if let Some(credit) = credit {
                    self.npc_mut(id).earn(credit)?;
                }
                self.close_mission(id, &def, true);
                #[cfg(feature = "lua")]
                self.lua_mission_end(&def.id, true);
                self.open_back_bay(&def)?;
                self.install_camp_upgrade(&def)?;
                self.install_worksites(&def)?;
                self.stock_cabin()?;
                self.install_ranch_arrivals(&def)?;
                self.install_factory(&def)?;
                self.claim_land();
                if def.encounter() == Some(super::Encounter::Ranch) {
                    self.install_ranch_gates(&def)?;
                }
                self.see_new_works();
                report.message = self
                    .mission_report_line(&def.id)
                    .context("missing completion reply")?
                    .into();
                report.completed = Some(def.id.clone());
                report.learned = def.recipes;
                let c = self.community.as_mut().expect("enabled");
                c.state.recipes.extend(report.learned.iter().cloned());
                if !c
                    .state
                    .events
                    .as_ref()
                    .is_some_and(|s| s.standing_enabled())
                {
                    self.earn_trust(id, 5);
                }
            }
            NpcAction::Abandon => {
                let mut lethal = false;
                if self.mission_variables().is_some() {
                    let def = self.npc_quest(id).context("unknown mission")?;
                    report.message.clone_from(&def.events.failure);
                    lethal = def.events.lethal_failure;
                }
                let q = self.npc_mut(id).quest.as_mut().context("no mission")?;
                ensure!(q.status == QuestStatus::Active, "mission is not active");
                q.status = QuestStatus::Failed;
                #[cfg(feature = "lua")]
                let failed_id = q.id.clone();
                if lethal {
                    self.hurt_npc(id, u16::MAX);
                }
                self.earn_trust(id, -3);
                #[cfg(feature = "lua")]
                self.lua_mission_end(&failed_id, false);
            }
        }
        Ok(())
    }

    fn fulfill(
        &mut self,
        giver: u32,
        goal: &Goal,
        skills: &BTreeMap<String, u8>,
        kills: bool,
    ) -> Result<()> {
        if let Some(target) = self.selected_tracker(giver) {
            ensure!(
                target.alive() && target.duty == Duty::Follow,
                "tracker has not joined"
            );
            return Ok(());
        }
        match goal {
            Goal::Item { .. }
                if self.npc_quest(giver).and_then(|d| d.encounter())
                    == Some(super::Encounter::Hospital) =>
            {
                self.hand_in_hospital()?;
            }
            Goal::Item { item, count } => self.hand_in(item, *count)?,
            Goal::ItemGroup {
                group,
                choices,
                count,
            } => {
                // BN requires the entire count of one alternative, never
                // a mixture of different items from the same group.
                for item in choices {
                    let mut branch = self.clone();
                    if branch.hand_in(item, *count).is_ok() {
                        *self = branch;
                        return Ok(());
                    }
                }
                bail!("need {count} of one item from {group}")
            }
            Goal::Days(days) => ensure!(
                self.quest_days() >= u64::from(*days),
                "not enough days have passed"
            ),
            Goal::NativeReport => self.report_native(giver)?,
            Goal::Visit(_) | Goal::Person { .. } | Goal::Assignment(_) => {
                ensure!(
                    self.objective_met(giver, goal),
                    "mission objective not reached"
                )
            }
            Goal::Skill { skill, level } => ensure!(
                skills.get(skill).copied().unwrap_or_default() >= *level,
                "need {skill} {level}"
            ),
            Goal::KillType(_) | Goal::KillSpecies(_) => ensure!(kills, "kill target not reached"),
            Goal::All(goals) => {
                for g in goals {
                    self.fulfill(giver, g, skills, kills)?;
                }
            }
            Goal::Any(goals) => {
                for g in goals {
                    let mut branch = self.clone();
                    if branch.fulfill(giver, g, skills, kills).is_ok() {
                        *self = branch;
                        return Ok(());
                    }
                }
                bail!("no mission alternative satisfied")
            }
            Goal::Unsupported => bail!("unsupported mission objective"),
        }
        Ok(())
    }

    /// BN's u_buy_item on assignment gives the player the actual items.
    /// Keep purchases and final rewards on their existing delivery paths.
    fn issue_native_supplies(&mut self, gifts: &[Gift], report: &mut NpcReport) -> Result<()> {
        for gift in gifts {
            if gift.container.is_some()
                || self
                    .map
                    .catalog()
                    .item_definition(&gift.item)
                    .is_some_and(|def| def.liquid)
            {
                self.pay_gifts(std::slice::from_ref(gift), report)?;
                continue;
            }
            let first = report.received.len();
            self.make_product(
                &gift.item,
                u32::from(gift.count),
                self.player,
                None,
                &mut report.received,
            )?;
            for &id in &report.received[first..] {
                self.receive_native_supply(id)?;
            }
        }
        Ok(())
    }

    pub(in crate::world) fn pay_gifts(
        &mut self,
        gifts: &[Gift],
        report: &mut NpcReport,
    ) -> Result<()> {
        if gifts.is_empty() {
            return Ok(());
        }
        ensure!(
            self.can_drop_at(self.player),
            "no accessible place for reward"
        );
        for gift in gifts {
            if self.mission_chains_enabled() && self.give_sealed_drink(gift, report)? {
                continue;
            }
            self.make_product(
                &gift.item,
                u32::from(gift.count),
                self.player,
                gift.container.as_deref(),
                &mut report.received,
            )?;
        }
        Ok(())
    }
}

impl super::MissionDefinition {
    pub(super) fn deadline(&self, id: u32, now: u64) -> Option<u64> {
        self.deadline_days.map(|[low, high]| {
            let seconds = u64::from(low) * 86400
                + Random(now ^ u64::from(id)).below(u64::from(high - low) * 86400 + 1);
            now.saturating_add(seconds * u64::from(MOVES_PER_TURN))
        })
    }
}
