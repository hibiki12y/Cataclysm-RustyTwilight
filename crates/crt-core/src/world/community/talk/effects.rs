//! What a reply or a resident's own line does. Missions, company and trade go
//! through the actions the game already has, so their history stays the only
//! record of them. The rest changes the conversation's own state.
use super::super::{
    events::standing::cash_to_favor, Gift, LaborKind, NpcAction, NpcReport, QuestStatus, World,
    MAX_STOCK,
};
use super::{
    conditions::{variable, Who},
    topics::{number, Factor, Opinion, Outcome},
    TalkLock, TalkMenu,
};
use crate::{
    character::{MoraleGain, MoraleSubject},
    world::gates,
    Dose,
};
use anyhow::{ensure, Context, Result};
use serde_json::Value;

const HOUR: u32 = 3600;

#[derive(Clone, Debug)]
pub(super) enum Effect {
    /// The reply says something that has no meaning in CRT.
    Nothing,
    Set(Who, String, String),
    Forget(Who, String),
    Adjust(Who, String, i32),
    /// Seconds, unless the effect is permanent.
    Affect(Who, String, Option<u32>),
    Cure(Who, String),
    Learn(String),
    /// The topic of the next conversation.
    First(&'static str),
    FirstNamed(String),
    Buy {
        item: String,
        count: u16,
        cost: u32,
        container: Option<String>,
    },
    Give {
        item: String,
        count: u32,
        cost: u32,
        /// The resident keeps it.
        kept: bool,
    },
    /// All that is carried of the topic's item, for its full price in the
    /// money of the faction. One without money takes it as a present.
    SellAll,
    Standing(i16),
    Credit(Vec<(Factor, i32)>),
    Equipment,
    Accept,
    /// Give and accept a mission of another chain.
    Add(String),
    Report,
    Clear,
    Reward,
    Fail,
    Follow,
    StopGuard,
    Guard,
    Work(LaborKind),
    StopWork,
    Hostile,
    /// BN `drop_stolen_item`.
    DropStolen,
    /// BN `remove_stolen_status`.
    KeepStolen,
    Calm,
    /// BN `morale_chat_activity`: ten pleasant minutes.
    Chat,
    Die,
    Trade,
    Unsupported(String),
}

fn labor_effect_name(kind: LaborKind) -> &'static str {
    match kind {
        LaborKind::Sort => "sort_loot",
        LaborKind::Build => "do_construction",
        LaborKind::Mine => "do_mining",
        LaborKind::ChopPlanks => "do_chop_plank",
        LaborKind::Butcher => "do_butcher",
        LaborKind::Dissect => "do_dissect",
        LaborKind::ChopTrees => "do_chop_trees",
        LaborKind::Fish => "do_fishing",
        LaborKind::Till => "do_farming",
    }
}

impl Effect {
    /// Some words of BN do two things. Each of them is one effect here.
    pub fn read(value: &Value) -> Vec<Self> {
        use Who::{Player, Resident};
        let deny = |id: &str, hours| Self::Affect(Resident, id.to_owned(), Some(hours * HOUR));
        if let Some(word) = value.as_str() {
            return match word {
                // Residents never leave their duty for these.
                "wake_up" | "clear_overrides" | "" => vec![Self::Nothing],
                "revert_activity" => vec![Self::StopWork],
                "sort_loot" => vec![Self::Work(LaborKind::Sort)],
                "do_construction" => vec![Self::Work(LaborKind::Build)],
                "do_mining" => vec![Self::Work(LaborKind::Mine)],
                "do_chop_plank" => vec![Self::Work(LaborKind::ChopPlanks)],
                "do_butcher" => vec![Self::Work(LaborKind::Butcher)],
                "do_dissect" => vec![Self::Work(LaborKind::Dissect)],
                "do_chop_trees" => vec![Self::Work(LaborKind::ChopTrees)],
                "do_fishing" => vec![Self::Work(LaborKind::Fish)],
                "do_farming" => vec![Self::Work(LaborKind::Till)],
                "assign_mission" => vec![Self::Accept],
                "mission_success" => vec![Self::Report],
                "mission_failure" => vec![Self::Fail],
                "clear_mission" => vec![Self::Clear],
                "mission_reward" => vec![Self::Reward, Self::Trade],
                "start_trade" => vec![Self::Trade],
                "follow" => vec![Self::Follow],
                "assign_guard" => vec![Self::Guard],
                "stop_guard" => vec![Self::StopGuard],
                "hostile" => vec![Self::Hostile],
                "drop_stolen_item" => vec![Self::DropStolen],
                "remove_stolen_status" => vec![Self::KeepStolen],
                "stranger_neutral" => vec![Self::First("TALK_STRANGER_NEUTRAL")],
                "end_conversation" => vec![Self::First(super::topics::DONE)],
                "insult_combat" => vec![Self::First(super::topics::DONE), Self::Hostile],
                "npc_thankful" => vec![Self::Calm],
                "morale_chat_activity" => vec![Self::Chat],
                "npc_die" => vec![Self::Die],
                "give_equipment" => vec![Self::Equipment, deny("asked_for_item", 3)],
                "deny_follow" => vec![deny("asked_to_follow", 6)],
                "deny_lead" => vec![deny("asked_to_lead", 6)],
                "deny_equipment" => vec![deny("asked_for_item", 6)],
                "deny_train" => vec![deny("asked_to_train", 6)],
                "deny_personal_info" => vec![deny("asked_personal_info", 3)],
                "u_bulk_trade_accept" => vec![Self::SellAll],
                _ => vec![Self::Unsupported(word.to_owned())],
            };
        }
        let keys = value.as_object().into_iter().flat_map(|row| row.keys());
        let mut name = "";
        for key in keys {
            let (who, act) = match (key.strip_prefix("u_"), key.strip_prefix("npc_")) {
                (Some(act), _) => (Player, act),
                (_, Some(act)) => (Resident, act),
                _ => (Resident, key.as_str()),
            };
            if let Some(effect) = Self::keyed(who, act, key, value) {
                return vec![effect];
            }
            let details = ["count", "cost", "duration", "om_terrain", "success", "z"];
            if name.is_empty() || !details.contains(&key.as_str()) {
                name = key;
            }
        }
        vec![Self::Unsupported(name.to_owned())]
    }

    fn keyed(who: Who, act: &str, key: &str, row: &Value) -> Option<Self> {
        let word = || row[key].as_str().map(str::to_owned);
        let count = || row.get("count").map_or(1, number).max(1).unsigned_abs();
        let cost = number(&row["cost"]).max(0).unsigned_abs();
        Some(match (who, act) {
            (_, "add_var") => {
                Self::Set(who, variable(row, key)?, row["value"].as_str()?.to_owned())
            }
            (_, "lose_var") => Self::Forget(who, variable(row, key)?),
            (_, "adjust_var") => Self::Adjust(who, variable(row, key)?, number(&row["adjustment"])),
            (_, "add_effect") => Self::Affect(who, word()?, lasts(&row["duration"])?),
            (_, "lose_effect") => Self::Cure(who, word()?),
            (Who::Resident, "add_trait") => Self::Learn(word()?),
            (Who::Resident, "first_topic") => Self::FirstNamed(word()?),
            (Who::Resident, "add_mission") => Self::Add(word()?),
            (Who::Player, "buy_item") => Self::Buy {
                item: word()?,
                count: u16::try_from(count()).ok()?,
                cost,
                container: row["container"].as_str().map(str::to_owned),
            },
            (Who::Player, "sell_item" | "consume_item") => Self::Give {
                item: word()?,
                count: count(),
                cost,
                kept: act == "sell_item",
            },
            (Who::Player, "faction_rep") => Self::Standing(number(&row[key]) as i16),
            (_, "add_debt") => Self::Credit(Factor::list(&row[key])),
            _ => return None,
        })
    }

    /// The key that this row writes, if it is an effect on a variable.
    pub fn variable(row: &Value) -> Option<String> {
        let row_keys = row.as_object()?.keys();
        let key = row_keys.into_iter().find(|key| {
            let act = key.strip_prefix("u_").or_else(|| key.strip_prefix("npc_"));
            matches!(act, Some("add_var" | "lose_var" | "adjust_var"))
        })?;
        variable(row, key)
    }

    pub fn writes(&self, who: Who, key: &str) -> bool {
        matches!(self, Self::Set(side, name, _) | Self::Forget(side, name)
            | Self::Adjust(side, name, _) if *side == who && name == key)
    }

    pub fn affects(&self, who: Who, id: &str) -> bool {
        matches!(self, Self::Affect(side, name, _) | Self::Cure(side, name)
            if *side == who && name == id)
    }

    /// Steps that the mission history or the trade history records. A reply
    /// can take only one of each moment.
    fn booked(&self) -> bool {
        matches!(
            self,
            Self::Accept
                | Self::Add(_)
                | Self::Clear
                | Self::Reward
                | Self::Fail
                | Self::Follow
                | Self::StopGuard
                | Self::Guard
        )
    }

    fn paid(&self) -> bool {
        match self {
            Self::Buy { cost, .. } | Self::Give { cost, .. } => *cost > 0,
            Self::SellAll | Self::Credit(_) | Self::Equipment => true,
            _ => false,
        }
    }
}

/// The time of an effect in seconds. A bare number counts turns.
#[allow(clippy::option_option)]
fn lasts(value: &Value) -> Option<Option<u32>> {
    let turns = |n: i64| u32::try_from(n).ok().filter(|&n| n > 0).map(Some);
    match value {
        Value::Null => Some(Some(1)),
        Value::Number(n) => turns(n.as_i64()?),
        Value::String(s) if s == "PERMANENT" => Some(None),
        Value::String(s) => match s.trim().parse() {
            Ok(n) => turns(n),
            Err(_) => turns(crate::catalog::duration(value)?),
        },
        _ => None,
    }
}

impl Outcome {
    /// How many entries of the history this needs.
    pub fn steps(&self) -> usize {
        let paid = self.opinion.owed != 0 || self.effects.iter().any(Effect::paid);
        self.effects.iter().filter(|e| e.booked()).count() + usize::from(paid)
    }
}

impl World<'_> {
    /// Whether this belongs to the timed effects of the survivor, like the one
    /// of a drug. The conversation then keeps nothing of its own about it.
    pub(super) fn is_timed(&self, who: Who, name: &str) -> bool {
        who == Who::Player
            && self
                .map
                .catalog()
                .effect_rule(name)
                .is_some_and(|rule| self.in_wave(rule.wave))
    }

    /// Why the player cannot get this outcome now.
    pub(super) fn outcome_lock(
        &self,
        id: u32,
        out: &Outcome,
        item: Option<&str>,
    ) -> Option<TalkLock> {
        let npc = self.npc(id)?;
        let topics = &self.community.as_ref()?.data.0.topics;
        if let Some(name) = out.unsupported().next() {
            return Some(TalkLock::Unsupported(name.to_owned()));
        }
        if self.steps(out) > 1 {
            return Some(TalkLock::Unsupported("combined effects".to_owned()));
        }
        let mut wallet = npc.balance();
        out.effects.iter().find_map(|effect| match effect {
            Effect::Add(mission) => self.gift_lock(id, mission),
            Effect::Set(Who::Player, key, value)
                if key == super::super::necropolis::CLEARANCE
                    && value == "yes"
                    && self.in_wave(gates::W_NECROPOLIS_CLEARANCE)
                    && self.vault_clearance_topic(id).is_some() =>
            {
                None
            }
            Effect::Set(_, key, _)
                if topics.shares(key) && self.in_wave(gates::W_SHARED_VARIABLES) =>
            {
                None
            }
            Effect::Set(_, key, _) | Effect::Forget(_, key) | Effect::Adjust(_, key, _)
                if topics.keeps(key) =>
            {
                Some(TalkLock::Mission(key.clone()))
            }
            Effect::Affect(Who::Player, name, _) | Effect::Cure(Who::Player, name)
                if self.paper_mark(name).is_some() && !out.earns(name) =>
            {
                Some(TalkLock::Mission(name.clone()))
            }
            Effect::Affect(who, name, seconds) if self.is_timed(*who, name) => (seconds.is_none()
                || !self.ailments_enabled())
            .then(|| TalkLock::Unsupported(name.clone())),
            Effect::Cure(who, name) if self.is_timed(*who, name) && self.ailments_enabled() => None,
            Effect::Cure(who, name)
                if self
                    .scene(id)
                    .is_some_and(|scene| scene.has_outer_effect(*who, name)) =>
            {
                Some(TalkLock::Unsupported(name.clone()))
            }
            Effect::Buy { item, .. }
                if self
                    .paper(item)
                    .is_some_and(|paper| !self.offers_paper(id, paper, item)) =>
            {
                Some(TalkLock::Mission(item.clone()))
            }
            Effect::Buy { item, cost, .. } => {
                if self.map.catalog().item_kind(item).is_none() {
                    return Some(TalkLock::Unsupported(item.clone()));
                }
                wallet -= i64::from(*cost);
                (wallet < 0).then(|| TalkLock::Credit(wallet.unsigned_abs() as u32))
            }
            Effect::Give {
                item, count, cost, ..
            } => {
                wallet += i64::from(*cost);
                let enough = self.carried_count(item) >= u64::from(*count)
                    && self.clone().hand_in(item, *count).is_ok();
                (!enough).then(|| TalkLock::Items {
                    item: item.clone(),
                    count: *count,
                })
            }
            Effect::SellAll => {
                let item = item.unwrap_or_default();
                let count = self.carried_total(item);
                let sold = count > 0 && self.clone().hand_in(item, count).is_ok();
                (!sold).then(|| TalkLock::Items {
                    item: item.to_owned(),
                    count: count.max(1),
                })
            }
            Effect::Equipment if npc.stock.is_empty() => Some(TalkLock::NothingToGive),
            Effect::Equipment if !self.keeps_accounts() => {
                Some(TalkLock::Unsupported("give_equipment".to_owned()))
            }
            Effect::Follow | Effect::StopGuard | Effect::Guard if self.is_vehicle_passenger(id) => {
                Some(TalkLock::Unsupported("leave the vehicle first".to_owned()))
            }
            Effect::Follow | Effect::StopGuard => self
                .reputation(&npc.faction)
                .map_or(true, |r| r.likes < 0)
                .then_some(TalkLock::Distrust),
            Effect::Work(kind) if !self.in_wave(gates::NPC_TALK_LABOR) => {
                Some(TalkLock::Unsupported(labor_effect_name(*kind).to_owned()))
            }
            Effect::Work(_) if self.is_vehicle_passenger(id) => {
                Some(TalkLock::Unsupported("leave the vehicle first".to_owned()))
            }
            Effect::Work(kind) if !self.labor_ready(id, *kind) => Some(TalkLock::WorkUnavailable),
            _ => None,
        })
    }

    pub(super) fn apply_outcome(
        &mut self,
        id: u32,
        out: &Outcome,
        item: Option<&str>,
        report: &mut NpcReport,
    ) -> Result<()> {
        // The history of a report already holds the opinion of its reply.
        let books = out.effects.iter().any(|e| matches!(e, Effect::Clear))
            && self.selected_quest(id).is_some();
        let favor = self.mission_favor(id, &out.favor).filter(|_| !books);
        let mut change = i64::from(out.opinion.owed);
        let mut lends = false;
        for effect in &out.effects {
            lends |= matches!(effect, Effect::Equipment);
            self.apply_effect(id, effect, item, &mut change, report)
                .with_context(|| format!("the reply cannot take effect: {effect:?}"))?;
        }
        self.settle(id, change, lends)?;
        if !books {
            let opinion = &mut self.talk_mut(id).opinion;
            opinion.add(out.opinion);
            opinion.add(favor.unwrap_or_default());
        }
        Ok(())
    }

    /// What the mission of the talk is worth to the resident. Asked before the
    /// reply takes effect, because that can settle the mission.
    fn mission_favor(&mut self, id: u32, shares: &Opinion) -> Option<Opinion> {
        if *shares == Opinion::default() {
            return None;
        }
        let scene = self.scene(id)?;
        let value = self.mission_definition(&scene.quest()?.1.id)?.value;
        let points = cash_to_favor(value, self.talk_rolls());
        let share = |by| if by == 0 { 0 } else { points / by };
        Some(Opinion {
            trust: share(shares.trust),
            fear: share(shares.fear),
            value: share(shares.value),
            anger: share(shares.anger),
            owed: 0,
        })
    }

    /// Pay for a delivery in the money of the resident's faction. It also
    /// settles the open balance, and only what is left over stays there.
    /// Returns what the delivery itself adds to the balance.
    fn pay_delivery(&mut self, id: u32, price: i64, report: &mut NpcReport) -> Result<i64> {
        let n = self.npc(id).context("unknown NPC")?;
        let topics = &self.community.as_ref().expect("enabled").data.0.topics;
        let Some(money) = topics.money(&n.faction).map(str::to_owned) else {
            return Ok(0);
        };
        let (total, pack) = (price.saturating_add(n.balance()), self.pack_size(&money));
        let value = self.trade_base(&money).map_or(0, i64::from);
        let most = i64::from(u16::MAX / pack);
        let packs = total.checked_div(value).unwrap_or(0).clamp(0, most);
        if packs > 0 {
            let gift = Gift {
                item: money,
                count: packs as u16 * pack,
                container: None,
            };
            self.pay_gifts(&[gift], report)?;
        }
        Ok(price - packs * value)
    }

    fn apply_effect(
        &mut self,
        id: u32,
        effect: &Effect,
        item: Option<&str>,
        change: &mut i64,
        report: &mut NpcReport,
    ) -> Result<()> {
        let now = self.elapsed_moves;
        match effect {
            Effect::Nothing => (),
            Effect::Set(Who::Player, key, value)
                if key == super::super::necropolis::CLEARANCE
                    && value == "yes"
                    && self.in_wave(gates::W_NECROPOLIS_CLEARANCE)
                    && self.vault_clearance_topic(id).is_some() =>
            {
                let topic = self.vault_clearance_topic(id).expect("checked clearance");
                self.mission_event(id, super::super::events::Phase::Vault(topic))?;
            }
            Effect::Set(who, key, value) => {
                self.talk_variables(id, *who)
                    .insert(key.clone(), value.clone());
            }
            Effect::Forget(who, key) => {
                self.talk_variables(id, *who).remove(key);
            }
            Effect::Adjust(who, key, by) => {
                let value = self
                    .scene(id)
                    .and_then(|s| s.variable(*who, key)?.parse::<i32>().ok())
                    .unwrap_or(0)
                    .saturating_add(*by);
                self.talk_variables(id, *who)
                    .insert(key.clone(), value.to_string());
            }
            // The record of the paper is enough.
            Effect::Affect(Who::Player, name, _) if self.paper_mark(name).is_some() => (),
            Effect::Affect(who, name, seconds) if self.is_timed(*who, name) => {
                self.take_dose(Dose {
                    id: name,
                    seconds: seconds.context("an effect without an end")?,
                    ..Dose::default()
                })?;
            }
            Effect::Affect(who, name, seconds) => {
                let old = self.talk_effects(id, *who).get(name).copied();
                let data = &self.community.as_ref().expect("enabled").data;
                let timing = data.0.topics.people.timing(name);
                let until = timing.extend(old, *seconds, now);
                self.talk_effects(id, *who).insert(name.clone(), until);
            }
            Effect::Cure(who, name) if self.is_timed(*who, name) => {
                self.end_effect(name, None)?;
            }
            Effect::Cure(who, name) => {
                self.talk_effects(id, *who).remove(name);
            }
            Effect::Learn(name) => {
                self.talk_mut(id).traits.insert(name.clone());
            }
            Effect::First(topic) => self.start_next(id, topic),
            Effect::FirstNamed(topic) => self.start_next(id, topic),
            Effect::Calm => {
                let friend = self.talk_mut(id).first.as_deref() == Some("TALK_FRIEND");
                if !friend {
                    self.start_next(id, "TALK_STRANGER_FRIENDLY");
                }
            }
            Effect::Buy {
                item,
                count,
                cost,
                container,
            } => {
                *change -= i64::from(*cost);
                if let Some(paper) = self.paper(item) {
                    return self.hand_paper(id, paper, item, report);
                }
                let gift = Gift {
                    item: item.clone(),
                    count: *count,
                    container: container.clone(),
                };
                self.pay_gifts(&[gift], report)?;
            }
            Effect::Give {
                item,
                count,
                cost,
                kept,
            } => {
                self.hand_in(item, *count)?;
                *change += i64::from(*cost);
                if *kept {
                    self.stock_goods(id, item, *count);
                }
            }
            Effect::SellAll => {
                let name = item.context("no item in this topic")?;
                let count = self.carried_total(name);
                ensure!(count > 0, "nothing left to sell");
                let price = i64::try_from(self.bulk_price(name, count))?;
                self.hand_in(name, count)?;
                self.stock_goods(id, name, count);
                *change += self.pay_delivery(id, price, report)?;
            }
            Effect::Standing(points) => {
                let c = self.community.as_mut().expect("enabled");
                let faction = c.state.npcs[id as usize - 1].faction.clone();
                if faction != "no_faction" {
                    let r = c.state.trust_mut(&faction);
                    r.likes = r.likes.saturating_add(*points);
                    r.respect = r.respect.saturating_add(*points);
                }
            }
            Effect::Credit(parts) => {
                let scene = self.scene(id).context("no conversation")?;
                let times = parts.iter().filter(|(f, _)| *f == Factor::Total);
                let total = times.fold(scene.weigh(parts), |n, &(_, by)| {
                    n.saturating_mul(by.into())
                });
                *change = change.saturating_add(total);
            }
            Effect::Equipment if self.barters() => self.hand_out_equipment(id, change, report)?,
            Effect::Equipment => {
                let count = self.npc(id).map_or(0, |n| n.stock.len());
                ensure!(count > 0, "nothing to give");
                let pick = self.talk_rolls().below(count as u64) as usize;
                let n = self.npc(id).expect("registered");
                let name = n.stock.keys().nth(pick).expect("in stock").clone();
                *change -= i64::from(self.npc_buy_price(id, &name).unwrap_or(0));
                let stock = self.npc_mut(id).stock.get_mut(&name).expect("in stock");
                *stock -= 1;
                if *stock == 0 {
                    self.npc_mut(id).stock.remove(&name);
                }
                let gift = Gift {
                    count: self.pack_size(&name),
                    item: name,
                    container: None,
                };
                self.pay_gifts(&[gift], report)?;
            }
            Effect::Accept => self.for_mission(id, NpcAction::Accept, report)?,
            Effect::Add(mission) => self.give_mission(id, mission, report)?,
            Effect::Report => {
                let ready = self.scene(id).is_some_and(|s| s.ready());
                ensure!(ready, "the mission is not complete");
            }
            Effect::Clear | Effect::Reward => {
                let Some(index) = self.selected_quest(id) else {
                    // The reward is booked already. Only the topic is left.
                    if matches!(effect, Effect::Clear) {
                        self.talk_mut(id).quest = None;
                    }
                    return Ok(());
                };
                let skills = self.all_skills();
                let declines =
                    matches!(effect, Effect::Clear) && self.can_decline_payment(id, index);
                let action = if declines {
                    NpcAction::Volunteer { skills }
                } else {
                    NpcAction::Complete { skills }
                };
                self.for_mission(id, action, report)?;
                // The thanks for a reward are still about this mission.
                if matches!(effect, Effect::Clear) {
                    self.talk_mut(id).quest = None;
                }
            }
            Effect::Fail => self.for_mission(id, NpcAction::Abandon, report)?,
            Effect::Follow => self.recruit_follow(id)?,
            Effect::StopGuard => self.perform_npc(id, NpcAction::Follow, report)?,
            Effect::Guard => self.perform_npc(id, NpcAction::Guard, report)?,
            Effect::Work(kind) if self.in_wave(gates::NPC_TALK_LABOR) => {
                self.perform_npc(id, NpcAction::Work(*kind), report)?;
            }
            Effect::Work(_) => {}
            Effect::StopWork if self.in_wave(gates::NPC_TALK_LABOR) => {
                if self.resident_labor(id).is_some() {
                    self.perform_npc(id, NpcAction::StopWork, report)?;
                }
            }
            Effect::StopWork => {}
            Effect::Hostile => {
                self.npc_mut(id).hostile = true;
                self.talk_mut(id).hostile = true;
            }
            Effect::Chat => {
                let bonus = 3 + self.talk_rolls().below(8) as i32;
                self.add_morale(&MoraleGain {
                    kind: "morale_chat",
                    subject: MoraleSubject::None,
                    bonus,
                    max: 10,
                    lasts: 200 * 60,
                    fades: 150,
                    capped: false,
                })?;
                report.talk.get_or_insert_with(Default::default).chatted = true;
            }
            Effect::DropStolen => self.drop_stolen(id),
            Effect::KeepStolen => self.forgive_goods(),
            Effect::Die => self.hurt_npc(id, u16::MAX),
            Effect::Trade => {
                report.talk.get_or_insert_with(Default::default).menu = Some(TalkMenu::Trade)
            }
            Effect::Unsupported(name) => anyhow::bail!("{name} is not supported"),
        }
        Ok(())
    }

    /// Change the balance with a resident. Only equipment can be had on loan.
    fn settle(&mut self, id: u32, change: i64, lends: bool) -> Result<()> {
        if change == 0 {
            return Ok(());
        }
        let amount = u32::try_from(change.unsigned_abs()).context("too much credit")?;
        let n = self.npc_mut(id);
        if change > 0 {
            n.earn(amount)?;
        } else if lends {
            n.borrow(amount)?;
            self.record_loan(id, amount);
            return Ok(());
        } else {
            let left = n.credit.checked_sub(amount);
            n.credit = left.context("insufficient trade credit")?;
        }
        self.record_trade(id, change);
        Ok(())
    }

    /// One name in the data of BN is misspelt. The resident then starts as
    /// before.
    pub(super) fn start_next(&mut self, id: u32, topic: &str) {
        let data = &self.community.as_ref().expect("enabled").data;
        if topic == super::topics::DONE || super::known(&data.0.topics, topic) {
            self.talk_mut(id).first = Some(topic.to_owned());
        }
    }

    pub(super) fn carried_total(&self, name: &str) -> u32 {
        u32::try_from(self.carried_count(name)).unwrap_or(u32::MAX)
    }

    /// The price of a package covers all its charges.
    pub(super) fn bulk_price(&self, name: &str, count: u32) -> u64 {
        let price = self.trade_base(name).map_or(0, u64::from);
        price * u64::from(count) / u64::from(self.pack_size(name))
    }

    pub(super) fn pack_size(&self, name: &str) -> u16 {
        let def = self.map.catalog().item_definition(name);
        def.filter(|def| def.count_by_charges)
            .map_or(1, |def| def.default_charges.max(1))
    }

    /// A stock counts whole packages. An opened rest is used up.
    fn stock_goods(&mut self, id: u32, name: &str, count: u32) {
        let units = count / u32::from(self.pack_size(name));
        if units == 0 || self.trade_base(name).is_none() {
            return;
        }
        let stock = &mut self.npc_mut(id).stock;
        if stock.len() < MAX_STOCK || stock.contains_key(name) {
            let count = stock.entry(name.to_owned()).or_default();
            *count = count.saturating_add(u16::try_from(units).unwrap_or(u16::MAX));
        }
    }

    /// Run an ordinary mission action for the mission that the talk is about.
    pub(super) fn for_mission(
        &mut self,
        id: u32,
        action: NpcAction,
        report: &mut NpcReport,
    ) -> Result<()> {
        let index = self
            .npc(id)
            .and_then(|n| n.features.talk.as_ref()?.quest)
            .context("no mission selected")?;
        self.npc_mut(id).select_quest(index)?;
        self.perform_npc(id, action, report)?;
        self.npc_mut(id).select_quest(index)
    }

    /// The active mission that this conversation is about.
    fn selected_quest(&self, id: u32) -> Option<usize> {
        let n = self.npc(id)?;
        let index = n.features.talk.as_ref()?.quest?;
        let quest = n.quests().nth(index)?;
        (quest.status == QuestStatus::Active).then_some(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Point, Wave};

    /// A conversation hands an effect to the timed store only when its rules
    /// know it. An earlier campaign keeps the new ids in the talk memory.
    #[test]
    fn an_earlier_campaign_keeps_new_effects_in_the_talk_memory() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
        for (wave, timed) in [
            (Wave::CURRENT, true),
            (Wave::of_release("0.209.0").unwrap(), false),
        ] {
            let map = spec.build(&data).unwrap();
            let mut w = World::new(map, Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            assert_eq!(w.is_timed(Who::Player, "blind"), timed);
        }
    }
}
