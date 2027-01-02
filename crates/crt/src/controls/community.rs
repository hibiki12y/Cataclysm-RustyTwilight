//! Browse friendly survivors in talking range for free. Only a confirmed NPC
//! action changes the world and enters the replay history.

mod accost;
pub(crate) mod control;
mod dialogue;
pub(in crate::controls) mod examine;
mod journal;
pub(crate) use journal::{MissionEntry, MissionTab};
mod markers;
pub(crate) mod orders;
mod trade;
#[cfg(test)]
mod work_tests;
pub(crate) use accost::{Accost, ATTACK, DISARM, STEAL};
pub(crate) use markers::{AnimalJob, NativeMissionHint};
pub(crate) use trade::{deals, Draft};

use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    community::{
        ClaimResult, DaveReply, LaborKind, Npc, NpcAction, NpcReport, QuestStatus, Speech,
        TeacherSkill, TeacherSpell, TeacherStyle, TrainingOffer,
    },
    Direction, Freshness, World,
};
use dialogue::Reading;
pub(crate) use dialogue::{Aside, DialogueAside, Exchange, OKAY, TALK};
use serde::{Deserialize, Serialize};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::{direction_for_key, rest::Look, step_key, Mode, Session};
use crate::mission::{Mission, Phase};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommunityInput {
    #[default]
    Talk,
    Dave(DaveReply),
    Persuade,
    Intimidate,
    Mission,
    Follow,
    Guard,
    Settle,
    Forage,
    Work(LaborKind),
    StopWork,
    Accept,
    Complete,
    ClaimVictory,
    Volunteer,
    Teach,
    Train,
    AskTraining,
    PrivateLesson,
    Abandon,
    Buy,
    Sell,
    Donate,
}

impl CommunityInput {
    pub(crate) fn key(self) -> char {
        use CommunityInput::*;
        match self {
            Talk => 'i',
            Dave(DaveReply::Ask) => '1',
            Dave(DaveReply::Invite) => '2',
            Dave(DaveReply::Promise) => '3',
            Dave(DaveReply::Decline) => '4',
            Persuade => 'p',
            Intimidate => 'h',
            Mission => 'm',
            Follow => 'f',
            Guard => 'g',
            Settle => 't',
            Forage => 'v',
            Work(LaborKind::Sort) => '5',
            Work(LaborKind::Till) => '6',
            Work(LaborKind::ChopTrees) => '7',
            Work(LaborKind::ChopPlanks) => '#',
            Work(LaborKind::Fish) => '8',
            Work(LaborKind::Mine) => '$',
            Work(LaborKind::Butcher) => '%',
            Work(LaborKind::Dissect) => '&',
            Work(LaborKind::Build) => '^',
            StopWork => '9',
            Accept => 'a',
            Complete => 'c',
            ClaimVictory => '!',
            Volunteer => 'u',
            Teach => 'y',
            Train => 'z',
            AskTraining | PrivateLesson => 'w',
            Abandon => 'x',
            Buy => 'b',
            Sell => 's',
            Donate => 'd',
        }
    }

    fn training_menu(offer: TrainingOffer) -> Self {
        if offer.chance.is_none() && offer.blocked.is_none() {
            Self::PrivateLesson
        } else {
            Self::AskTraining
        }
    }

    /// Caught claims remain readable in the journal but no longer belong
    /// to the player. Pending lessons are independent of that assignment.
    fn changes_mission(self) -> bool {
        use CommunityInput::*;
        matches!(self, Accept | Complete | ClaimVictory | Volunteer | Abandon)
    }

    pub(crate) fn lists_lessons(self) -> bool {
        matches!(self, Self::Teach | Self::Train | Self::PrivateLesson)
    }

    pub fn negotiation(self) -> bool {
        matches!(self, Self::Persuade | Self::Intimidate)
    }

    pub fn trade(self) -> bool {
        matches!(self, Self::Buy | Self::Sell | Self::Donate)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommunityReport {
    pub id: u32,
    pub input: CommunityInput,
    pub moves: u64,
    pub received: usize,
    pub learned: Vec<String>,
    pub completed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim: Option<ClaimResult>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CommunityMenu {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) journal: Option<MissionTab>,
    pub npc: usize,
    #[serde(skip_serializing_if = "first_row")]
    pub quest_index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    reading: Option<Reading>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub field: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cat_direction: Option<Direction>,
    pub input: CommunityInput,
    pub index: usize,
    /// BN keeps a separate cursor for each side of the open trade.
    #[serde(skip_serializing_if = "first_row")]
    other_trade_index: usize,
    #[serde(skip_serializing_if = "trade::Filters::is_empty")]
    trade_filters: trade::Filters,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) trade_category: bool,
    /// Page of the open item information window, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) trade_info: Option<u16>,
    typing: bool,
    /// The lesson makes the survivor a class and waits for Y or N.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) confirm: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) deal: Option<Draft>,
    /// An attack or a grab that waits for Y or N.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) accost: Option<Accost>,
    #[serde(skip)]
    pub blocked: bool,
    #[cfg(feature = "lua")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lua: Option<crt_core::mods::LuaConversation>,
}

fn first_row(index: &usize) -> bool {
    *index == 0
}

#[derive(Serialize)]
pub struct TradeRow {
    pub name: String,
    pub physical: Option<u64>,
    pub price: Option<u32>,
    pub quantity: u16,
}

/// Fixed-width lines keep a saved reading position meaningful across resizes.
fn wrap(text: &str, out: &mut Vec<String>) {
    const WIDTH: usize = 52;
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() {
            if line.width() + 1 + word.width() > WIDTH {
                out.push(std::mem::take(&mut line));
            } else {
                line.push(' ');
            }
        }
        for ch in word.chars().filter(|ch| !ch.is_control()) {
            if line.width() + ch.width().unwrap_or(0) > WIDTH {
                out.push(std::mem::take(&mut line));
            }
            line.push(ch);
        }
    }
    if !line.is_empty() {
        out.push(line);
    }
}

/// The displayed rows, command replay and JSON all share one index.
/// Native spells precede styles and skills. Only the spells are sorted.
pub(crate) struct LessonList<'a> {
    pub spells: Vec<TeacherSpell<'a>>,
    pub styles: Vec<TeacherStyle<'a>>,
    pub skills: Vec<TeacherSkill<'a>>,
}

impl LessonList<'_> {
    pub fn len(&self) -> usize {
        self.spells.len() + self.styles.len() + self.skills.len()
    }

    pub fn price(&self, index: usize, offer: TrainingOffer) -> Option<u32> {
        if let Some(spell) = self.spells.get(index) {
            Some(spell.price(offer.free))
        } else if self.style(index).is_some() {
            Some(offer.price(None))
        } else {
            Some(offer.price(Some(self.skill(index)?.student)))
        }
    }

    pub fn style(&self, index: usize) -> Option<&TeacherStyle<'_>> {
        self.styles.get(index.checked_sub(self.spells.len())?)
    }

    pub fn skill(&self, index: usize) -> Option<&TeacherSkill<'_>> {
        self.skills
            .get(index.checked_sub(self.spells.len() + self.styles.len())?)
    }
}

/// Matches `talk.rs` `TALK_DEAF` so shortcuts cannot bypass spoken refusals (#348).
fn player_is_deaf(world: &World) -> bool {
    world.has_mutation("DEAF")
        || world
            .worn_armor_ids()
            .filter_map(|id| world.instance(id))
            .filter_map(|it| world.item_definition(it.kind))
            .any(|def| def.flags.contains("DEAF"))
}

impl CommunityMenu {
    pub fn neighbors<'a>(world: &'a World) -> impl Iterator<Item = &'a Npc> {
        world.npcs().filter(move |npc| {
            npc.alive()
                && !npc.hostile
                && npc.zone == world.active_zone()
                && world.in_talking_range(npc)
        })
    }

    pub fn selected<'a>(&self, world: &'a World) -> Option<&'a Npc> {
        if self.journal.is_some() {
            return None;
        }
        Self::neighbors(world).nth(self.npc)
    }

    pub fn dialogue_paragraphs(&self, game: &Mission, npc: &Npc) -> Vec<Speech> {
        let world = &game.world;
        use CommunityInput::*;
        let mut paragraphs = Vec::new();
        #[cfg(feature = "lua")]
        if let Some(line) = self
            .lua
            .as_ref()
            .and_then(|s| s.topic.as_deref())
            .and_then(|s| world.dialogue_line(s))
        {
            paragraphs.push(line.into());
            return paragraphs;
        }
        if let Dave(choice) = self.input {
            if let Some(answer) = world
                .dave_dialogue(npc.id)
                .and_then(|d| d.replies.into_iter().find(|r| r.0 == choice))
            {
                paragraphs.push(answer.1.into());
            }
        } else if self.input == Talk {
            if let Ok(chat) = world.talk_npc(npc.id) {
                paragraphs.push(chat.speech);
            }
        } else if let Some(speech) = self.speech(game, npc) {
            paragraphs.push(speech.name.into());
            for line in [speech.text, speech.offer, speech.advice]
                .into_iter()
                .flatten()
            {
                paragraphs.push(world.mission_speech(line));
            }
        } else if matches!(
            self.input,
            Mission | Accept | Complete | Volunteer | Abandon
        ) {
            if let Some(q) = world.npc_quest_at(npc.id, self.quest_index) {
                let status = npc
                    .quests()
                    .nth(self.quest_index)
                    .filter(|_| world.mission_variables().is_some())
                    .map(|q| q.status);
                paragraphs.push(q.name.as_str().into());
                match status {
                    Some(QuestStatus::Active) => {
                        paragraphs.push(q.events.inquire.as_str().into());
                        paragraphs.push(q.advice.as_str().into());
                    }
                    Some(QuestStatus::Completed) => paragraphs.push(q.success.as_str().into()),
                    Some(QuestStatus::Failed) => paragraphs.push(q.events.failure.as_str().into()),
                    _ => {
                        paragraphs.push(q.offer.as_str().into());
                        paragraphs.push(q.advice.as_str().into());
                    }
                }
            }
        }
        paragraphs
    }

    pub fn dialogue(&self, game: &Mission, npc: &Npc) -> Vec<String> {
        let mut rows = Vec::new();
        for paragraph in self.dialogue_paragraphs(game, npc) {
            wrap(&paragraph.text(), &mut rows);
        }
        rows
    }

    fn all_goods(&self, world: &World, npc: &Npc) -> Vec<TradeRow> {
        if !world.npc_in_reach(npc) {
            return Vec::new();
        }
        if self.input == CommunityInput::Buy {
            // Individually stocked items come back whole, in a draft only.
            let held = world
                .npc_stocked_items(npc.id)
                .iter()
                .filter(|_| deals(world));
            let held = held.filter_map(|&id| {
                Some(TradeRow {
                    name: world.item_id(world.cargo_item(id)?.kind).into(),
                    physical: Some(id),
                    price: Some(world.npc_buy_item_price(npc.id, id)?),
                    quantity: 1,
                })
            });
            return npc
                .stock
                .iter()
                .filter_map(|(name, &quantity)| {
                    Some(TradeRow {
                        name: name.clone(),
                        physical: None,
                        price: Some(world.npc_buy_price(npc.id, name)?),
                        quantity,
                    })
                })
                .chain(held)
                .collect();
        }
        world
            .instances()
            .filter(|it| {
                let in_hand = self.input == CommunityInput::Sell
                    && deals(world)
                    && world.weapon_instance() == Some(it.id);
                it.position.is_none() && (!it.equipped || in_hand)
            })
            .filter_map(|it| {
                let (kind, price, quantity) = match self.input {
                    CommunityInput::Sell => {
                        let price = world.npc_sell_price(npc.id, it.id)?;
                        // Of a pile in the hands any number of packs can go.
                        let packs = world.held_packs(it.id).unwrap_or(1);
                        (it.kind, Some(price), packs)
                    }
                    CommunityInput::Donate => {
                        let food = world.food(it.id)?;
                        if food.freshness == Freshness::Rotten
                            || food.stats.unsafe_to_eat
                            || (food.stats.effective_kcal() <= 0 && food.stats.quench <= 0)
                        {
                            return None;
                        }
                        (food.kind, None, food.portions)
                    }
                    _ => return None,
                };
                Some(TradeRow {
                    name: world.item_id(kind).into(),
                    physical: Some(it.id),
                    price,
                    quantity,
                })
            })
            .collect()
    }

    /// A follow-up may be listed even when the imported world does not
    /// contain its target. Keep the offer readable in that slot.
    pub(crate) fn missing_target(&self, world: &World, npc: &Npc) -> bool {
        npc.quests().nth(self.quest_index).is_some_and(|q| {
            q.status == QuestStatus::Offered
                && !world.mission_target_available(npc.id, self.quest_index)
        })
    }

    pub(crate) fn read_only_mission(&self, world: &World, npc: &Npc) -> bool {
        world.mission_claim_exposed(npc.id, self.quest_index) || self.missing_target(world, npc)
    }

    /// The first screen only shows what the resident says. There is no answer
    /// to confirm, unless the resident asked for this talk.
    pub(crate) fn only_greets(&self, world: &World, npc: &Npc) -> bool {
        #[cfg(feature = "lua")]
        if self.lua.is_some() {
            return false;
        }
        self.input == CommunityInput::Talk && !world.quest_contact(npc.id)
    }

    pub(crate) fn can_browse_skills(&self, world: &World, npc: &Npc) -> bool {
        #[cfg(feature = "lua")]
        if self.lua.is_some() {
            return false;
        }
        !self.field && world.teacher_skills_enabled() && world.npc_in_reach(npc)
    }

    pub(crate) fn can_train(&self, world: &World, npc: &Npc) -> bool {
        self.can_browse_skills(world, npc)
            && (world.pending_lesson(npc.id).is_some()
                || (!world.mission_claim_exposed(npc.id, self.quest_index)
                    && world.offers_lesson(npc.id, self.quest_index)))
    }

    pub(crate) fn private_offer(&self, world: &World, npc: &Npc) -> Option<TrainingOffer> {
        if !self.can_browse_skills(world, npc) {
            return None;
        }
        world.private_training(npc.id)
    }

    pub(crate) fn lessons<'a>(&self, world: &'a World, npc: &Npc) -> LessonList<'a> {
        let mut list = LessonList {
            spells: world.teachable_spells(npc.id).unwrap_or_default(),
            styles: world.teachable_styles(npc.id).unwrap_or_default(),
            skills: world.teachable_skills(npc.id).unwrap_or_default(),
        };
        if let Some(lesson) = world
            .pending_lesson(npc.id)
            .filter(|l| l.paused && self.input == CommunityInput::PrivateLesson)
        {
            // A suspended style is excluded from offers for new lessons.
            // Only this teacher's original subject can be requested again.
            list.spells
                .retain(|s| lesson.is_spell() && s.id == lesson.subject_id());
            list.skills.retain(|s| {
                !lesson.is_style() && !lesson.is_spell() && s.id == lesson.subject_id()
            });
            list.styles.clear();
            if lesson.is_style() {
                if let Some(style) = world.map().catalog().martial_style(lesson.subject_id()) {
                    list.styles.push(TeacherStyle {
                        id: &style.id,
                        name: &style.name,
                    });
                }
            }
        }
        list
    }

    /// Reopening a pending lesson always targets its original subject.
    pub(crate) fn pending_class<'a>(world: &'a World, npc: &Npc) -> Option<&'a str> {
        let lesson = world.pending_lesson(npc.id).filter(|l| l.is_spell())?;
        let spell = world
            .teachable_spells(npc.id)?
            .into_iter()
            .find(|s| s.id == lesson.subject_id())?;
        Self::new_spell_class(world, &spell)
    }

    pub(crate) fn new_spell_class<'a>(world: &World, spell: &TeacherSpell<'a>) -> Option<&'a str> {
        spell.class.filter(|id| {
            spell.student.is_none()
                && !world.has_mutation(id)
                && !world.training().is_some_and(|t| t.has_trait(id))
        })
    }

    /// The class of the lesson that '.' would start, and what it locks out.
    pub(crate) fn lockout<'a>(
        &self,
        world: &'a World,
        npc: &Npc,
    ) -> Option<(&'a str, Vec<&'a str>)> {
        use CommunityInput::{PrivateLesson, Train};
        if self.field {
            return None;
        }
        if self.input == Train && world.pending_lesson(npc.id).is_some() {
            return world.lesson_lockout(npc.id);
        }
        let (menu, row) = match self.deal.as_ref().and_then(|d| d.lesson) {
            Some(row) if self.drafting(world) => {
                let menu = Self {
                    input: PrivateLesson,
                    ..self.clone()
                };
                (menu, row)
            }
            _ if matches!(self.input, Train | PrivateLesson) => (self.clone(), self.index),
            _ => return None,
        };
        let spell = menu.lessons(world, npc).spells.get(row)?.id;
        world.spell_class_lockout(spell)
    }

    fn len(&self, game: &Mission, npc: &Npc) -> usize {
        let world = &game.world;
        if self.input == CommunityInput::Train && world.pending_lesson(npc.id).is_some() {
            1
        } else if self.input.lists_lessons() {
            self.lessons(world, npc).len()
        } else if self.input.trade() {
            self.goods(world, npc).len()
        } else {
            self.dialogue(game, npc).len()
        }
    }

    /// A former field prompt let scroll keys move the first neighbor's
    /// hidden greeting. Repair only a cursor that those keys could reach.
    pub(crate) fn restore(mut self, game: &Mission, mode: Mode) -> Result<Self> {
        let hidden_cursor = Self {
            field: true,
            index: self.index,
            ..Self::default()
        };
        if self.index > 0
            && !game.choosing_cat_direction()
            && !game.world.convoy_status().is_some_and(|s| s.on_site)
            && self == hidden_cursor
            && self
                .selected(&game.world)
                .is_some_and(|npc| self.index < self.dialogue(game, npc).len())
        {
            self.index = 0;
        }
        ensure!(self.valid(game, mode), "invalid community selection");
        Ok(self)
    }

    pub fn valid(&self, game: &Mission, mode: Mode) -> bool {
        if mode != Mode::Community {
            return *self == Self::default();
        }
        let world = &game.world;
        if game.phase.finished() || !world.community_enabled() || game.campaign.is_none() {
            return false;
        }
        if let Some(tab) = self.journal {
            return game.scenario_world()
                && self.index < tab.entries(world).count().max(1)
                && *self
                    == Self {
                        journal: Some(tab),
                        index: self.index,
                        ..Self::default()
                    };
        }
        if let Some(accost) = self.accost {
            let selected = self.selected(world);
            if self.field || !selected.is_some_and(|npc| accost.possible(world, npc.id)) {
                return false;
            }
        }
        if self.cat_direction.is_some() && !self.field {
            return false;
        }
        if self.field {
            if game.choosing_cat_direction() {
                return game.cat_action_in(self.cat_direction).is_some()
                    && *self
                        == Self {
                            field: true,
                            cat_direction: self.cat_direction,
                            ..Self::default()
                        };
            }
            let count = world
                .convoy_status()
                .filter(|s| s.on_site)
                .map_or(1, |s| s.cards.len().max(1));
            return world.field_target().is_some()
                && self.index < count
                && *self
                    == Self {
                        field: true,
                        index: self.index,
                        ..Self::default()
                    };
        }
        let Some(npc) = self.selected(world) else {
            return *self == Self::default() && Self::neighbors(world).next().is_none();
        };
        #[cfg(feature = "lua")]
        if world.has_lua_dialogue() || self.lua.is_some() {
            let mut check = world.clone();
            let answer = self
                .lua
                .as_ref()
                .filter(|s| s.question.is_none())
                .map(|_| true);
            let Ok(mut expected) = check.lua_open_dialogue(npc.id, answer) else {
                return false;
            };
            if let Some(state) = &mut expected {
                if state.question.is_some()
                    && (self.input != CommunityInput::Talk
                        || self.index != 0
                        || self.quest_index != 0
                        || self.typing)
                {
                    return false;
                }
                if self.input == CommunityInput::Mission {
                    let Ok(topic) = check.lua_dialogue_option(npc.id, "TALK_MISSION_LIST") else {
                        return false;
                    };
                    state.topic = topic;
                } else if self.input != CommunityInput::Talk {
                    state.topic = None;
                }
            }
            if self.lua != expected {
                return false;
            }
        }
        if !world.npc_in_reach(npc) && (self.input != CommunityInput::Talk || self.quest_index != 0)
        {
            return false;
        }
        if let CommunityInput::Dave(choice) = self.input {
            if self.quest_index != 0
                || !world
                    .dave_dialogue(npc.id)
                    .is_some_and(|d| d.replies.iter().any(|r| r.0 == choice))
            {
                return false;
            }
        }
        if self.input == CommunityInput::Follow && !world.can_order_follow(npc.id) {
            return false;
        }
        if self.input == CommunityInput::Teach && !self.can_browse_skills(world, npc) {
            return false;
        }
        if self.input == CommunityInput::Train
            && (!self.can_train(world, npc)
                || (world.pending_lesson(npc.id).is_some() && self.quest_index != 0))
        {
            return false;
        }
        if matches!(
            self.input,
            CommunityInput::AskTraining | CommunityInput::PrivateLesson
        ) && (self.quest_index != 0
            || self
                .private_offer(world, npc)
                .map(CommunityInput::training_menu)
                != Some(self.input))
        {
            return false;
        }
        if self.input.changes_mission() && self.read_only_mission(world, npc) {
            return false;
        }
        if self.input == CommunityInput::ClaimVictory && self.claim_chance(game, npc).is_none() {
            return false;
        }
        if self.input == CommunityInput::Volunteer
            && !world.can_decline_payment(npc.id, self.quest_index)
        {
            return false;
        }
        if self.input.negotiation() && world.negotiation(npc.id).is_none() {
            return false;
        }
        if self.reading.is_some()
            && (self.input != CommunityInput::Mission || self.speech(game, npc).is_none())
        {
            return false;
        }
        if !self.valid_trade_filters(game) || !self.valid_draft(world, npc) {
            return false;
        }
        if (self.other_trade_index != 0 || self.trade_info.is_some() || self.trade_category)
            && (!game.scenario_world() || !self.drafting(world))
        {
            return false;
        }
        if self.other_trade_index != 0
            && self.other_trade_index >= self.opposite().goods(world, npc).len()
        {
            return false;
        }
        if self.trade_category && self.typing {
            return false;
        }
        if self.trade_info.is_some()
            && (self.trade_category
                || self.typing
                || self.confirm
                || self.accost.is_some()
                || self.trade_query().is_some()
                || self.goods(world, npc).is_empty())
        {
            return false;
        }
        if self.confirm && self.lockout(world, npc).is_none() {
            return false;
        }
        let len = self.len(game, npc);
        self.quest_index < npc.quests().count().max(1)
            && self.index < len.max(1)
            && (!self.typing || (self.input.trade() && len > 0))
    }

    fn action(&self, game: &Mission, npc: &Npc) -> Result<NpcAction> {
        use CommunityInput::*;
        Ok(match self.input {
            Dave(choice) => NpcAction::Dave(choice),
            Talk if game.world.quest_contact(npc.id) => NpcAction::Talk,
            Persuade => NpcAction::Persuade,
            Intimidate => NpcAction::Intimidate,
            Talk | Mission | Teach => bail!("select an order, mission or trade"),
            Follow => NpcAction::Follow,
            Guard => NpcAction::Guard,
            Settle => NpcAction::Settle,
            Forage => NpcAction::Forage,
            Work(kind) => NpcAction::Work(kind),
            StopWork => NpcAction::StopWork,
            Accept => {
                ensure!(!player_is_deaf(&game.world), "You are deaf and can't talk.");
                NpcAction::Accept
            }
            ClaimVictory => {
                self.claim_chance(game, npc)
                    .context("cannot claim this kill")?;
                NpcAction::ClaimVictory
            }
            Train if game.world.pending_lesson(npc.id).is_some() => NpcAction::ResumeLesson,
            AskTraining => NpcAction::AskTraining,
            PrivateLesson => {
                let list = self.lessons(&game.world, npc);
                let offer = self
                    .private_offer(&game.world, npc)
                    .context("no private lesson")?;
                let fee = list
                    .price(self.index, offer)
                    .context("no selected lesson")?;
                ensure!(
                    fee <= npc.credit,
                    "sell items to this teacher for credit first"
                );
                if let Some(row) = list.spells.get(self.index) {
                    NpcAction::PrivateSpell {
                        spell: row.id.to_owned(),
                    }
                } else if let Some(row) = list.style(self.index) {
                    NpcAction::PrivateStyle {
                        style: row.id.to_owned(),
                    }
                } else {
                    let row = list.skill(self.index).context("no selected lesson")?;
                    NpcAction::PrivateLesson {
                        skill: row.id.to_owned(),
                    }
                }
            }
            Complete | Volunteer | Train => {
                let skills = game
                    .training()
                    .map(|t| t.skills.clone())
                    .unwrap_or_default();
                if self.input == Train {
                    let list = self.lessons(&game.world, npc);
                    if let Some(row) = list.spells.get(self.index) {
                        NpcAction::TrainSpell {
                            skills,
                            spell: row.id.to_owned(),
                        }
                    } else if let Some(row) = list.style(self.index) {
                        NpcAction::TrainStyle {
                            skills,
                            style: row.id.to_owned(),
                        }
                    } else {
                        let row = list.skill(self.index).context("no selected lesson")?;
                        NpcAction::Train {
                            skills,
                            skill: row.id.to_owned(),
                        }
                    }
                } else if self.input == Volunteer {
                    NpcAction::Volunteer { skills }
                } else {
                    NpcAction::Complete { skills }
                }
            }
            Abandon => NpcAction::Abandon,
            Buy | Sell | Donate => {
                let rows = self.goods(&game.world, npc);
                let selected = rows.get(self.index).context("no matching goods")?;
                match self.input {
                    Buy => NpcAction::Buy(selected.name.clone()),
                    Sell => NpcAction::Sell(selected.physical.context("select a carried item")?),
                    _ => NpcAction::Donate(selected.physical.context("select a donation")?),
                }
            }
        })
    }
}

impl Mission<'_> {
    pub(crate) fn cat_direction_for_key(&self, key: char) -> Option<Direction> {
        let direction = direction_for_key(key)?;
        self.cat_action_in(Some(direction))?;
        Some(direction)
    }

    pub fn community_report(&self) -> Option<&CommunityReport> {
        self.campaign.as_ref()?.community_report.as_ref()
    }

    fn interact(&mut self, menu: &CommunityMenu) -> Result<()> {
        let npc = menu.selected(&self.world).context("no adjacent survivor")?;
        let action = menu.action(self, npc)?;
        ensure!(self.campaign.is_some(), "not a campaign");
        let imagined = self.world.is_hallu_npc(npc.id);
        let report = self
            .world
            .interact_npc_quest(npc.id, menu.quest_index, action)?;
        if imagined {
            // Nobody is there any more, and nobody has said anything.
            self.clear_work_reports();
            self.last = None;
        } else {
            self.note_talk(report, menu.input);
        }
        Ok(())
    }

    /// Go on with a lesson. True unless something disturbs it again.
    pub(super) fn study_on(&mut self, teacher: u32) -> Result<bool> {
        let before = self.community_report();
        let input = before.filter(|report| report.id == teacher);
        let input = input.map_or(CommunityInput::Train, |report| report.input);
        ensure!(self.campaign.is_some(), "not a campaign");
        let report = self.world.interact_npc(teacher, NpcAction::ResumeLesson)?;
        self.note_talk(report, input);
        Ok(!self.world.disturbed())
    }

    fn note_talk(&mut self, report: NpcReport, input: CommunityInput) {
        self.clear_work_reports();
        let campaign = self.campaign.as_mut().expect("campaign");
        campaign.community_report = Some(CommunityReport {
            id: report.id,
            input,
            moves: report.elapsed,
            received: report.received.len(),
            learned: report.learned,
            completed: report.completed,
            claim: report.claim,
            message: if self.world.mission_variables().is_some() {
                report.message
            } else {
                String::new()
            },
        });
        self.last = None;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
    }
}

impl Session<'_> {
    pub(super) fn begin_community(&mut self) -> Result<()> {
        self.begin_community_at(0)
    }

    /// Enter directly at the chosen speaker. Opening unrelated conversations
    /// on the way to this one would run Lua hooks on the wrong residents.
    pub(super) fn begin_community_at(&mut self, index: usize) -> Result<()> {
        ensure!(
            self.mission.campaign.is_some()
                && self.mission.world.community_enabled()
                && !self.mission.phase.finished(),
            "community unavailable"
        );
        self.cancel();
        self.mode = Mode::Community;
        self.community.npc = index;
        #[cfg(feature = "lua")]
        self.open_lua_dialogue(None)?;
        Ok(())
    }

    #[cfg(feature = "lua")]
    fn open_lua_dialogue(&mut self, answer: Option<bool>) -> Result<()> {
        let w = &mut self.mission.world;
        if !w.has_lua_dialogue() {
            return Ok(());
        }
        let Some(id) = self.community.selected(w).map(|n| n.id) else {
            return Ok(());
        };
        let response = w.lua_open_dialogue(id, answer)?;
        if response
            .as_ref()
            .is_some_and(|s| s.question.is_none() && !s.allowed && !s.forced)
        {
            self.cancel();
        } else {
            self.community.lua = response;
        }
        Ok(())
    }
    pub(super) fn community_key(&mut self, key: char) -> Result<()> {
        if let Some(tab) = self.community.journal {
            return self.journal_key(tab, key);
        }
        // Tab and Shift+Tab switch the two trade lists. Resolve them before
        // the conversation processes a change of partner or closes Lua.
        let trading = self.mission.scenario_world() && self.community.drafting(&self.mission.world);
        if trading && self.community.trade_info.is_some() {
            return self.trade_info_key(key);
        }
        let key = if trading && matches!(key, '[' | ']') {
            self.community.other_trade_side().key()
        } else {
            key
        };
        use CommunityInput::*;
        #[cfg(feature = "lua")]
        if let Some(lua) = &self.community.lua {
            if lua.question.is_some() {
                ensure!(
                    matches!(key, 'y' | 'n' | '"'),
                    "confirm the NPC interaction first"
                );
                return self.open_lua_dialogue(Some(key == 'y'));
            }
            let w = &mut self.mission.world;
            let id = self
                .community
                .selected(w)
                .context("missing conversation partner")?
                .id;
            if matches!(key, '"' | '[' | ']') {
                w.lua_close_dialogue(id)?;
            }
        }
        if key == '"'
            || (key == '.' && (self.community.reading.is_some() || self.community.input == Teach))
        {
            self.cancel();
            return Ok(());
        }
        // The answer to the class question confirms or drops the lesson.
        let key = if self.community.confirm {
            ensure!(matches!(key, 'y' | 'n' | '"'), "confirm the lesson first");
            match key {
                'y' => '.',
                'n' => {
                    self.community.confirm = false;
                    return Ok(());
                }
                _ => key,
            }
        } else {
            key
        };
        // Attack, disarm and steal belong to Talk. Still allow answers
        // to questions already pending in a checkpoint from an older game.
        if self.community.input == Talk || self.community.accost.is_some() {
            if let Some(result) = self.accost_key(key) {
                return result;
            }
        }
        if let Some(result) = self.draft_key(key) {
            return result;
        }
        // P saves in both live clients. Replay files keep the old letter.
        let key = if key == '+' { Persuade.key() } else { key };
        let world = &self.mission.world;
        let menu = &mut self.community;
        if menu.input == ClaimVictory {
            ensure!(
                matches!(key, 'm' | '.' | 'j' | 'k'),
                "confirm the false report or return to the mission"
            );
        }
        if key == 'e' && world.field_target().is_some() {
            *menu = CommunityMenu {
                field: true,
                ..Default::default()
            };
            return Ok(());
        }
        let cat = menu.field && self.mission.choosing_cat_direction();
        if cat && key != '.' {
            let direction = self
                .mission
                .cat_direction_for_key(key)
                .context("choose a marked cat or a release square")?;
            menu.cat_direction = Some(direction);
            return Ok(());
        }
        if menu.field && matches!(key, 'j' | 'k') {
            if let Some(state) = world.convoy_status().filter(|s| s.on_site) {
                let count = state.cards.len().max(1);
                menu.index = (menu.index + if key == 'k' { count - 1 } else { 1 }) % count;
            }
            return Ok(());
        }
        if menu.field && key == '.' {
            let selected = menu.index;
            let direction = menu.cat_direction;
            let report = if cat {
                Some(self.mission.world.interact_native_cat(direction)?)
            } else {
                self.mission.world.interact_field_at(selected)?;
                None
            };
            self.mission.clear_work_reports();
            if let Some(report) = report {
                self.mission.campaign.as_mut().expect("campaign").cat_report = Some(report);
            }
            self.mission.last = None;
            if self.mission.world.hp() == 0 {
                self.mission.phase = Phase::Dead;
            }
            self.cancel();
            self.legacy_pickup = None;
            self.commands.truncate(self.committed);
            self.commands.push_str("\"e");
            if let Some(direction) = direction {
                self.commands.push(step_key(direction));
            } else {
                self.commands.push_str(&"j".repeat(selected));
            }
            self.commands.push('.');
            self.commit_commands();
            return Ok(());
        }
        let npc = menu.selected(world).context("no adjacent survivor")?;
        menu.blocked = false;
        match key {
            '[' | ']' => {
                let count = CommunityMenu::neighbors(world).count();
                let npc = (menu.npc + if key == '[' { count - 1 } else { 1 }) % count;
                *menu = CommunityMenu {
                    npc,
                    ..Default::default()
                };
                #[cfg(feature = "lua")]
                self.open_lua_dialogue(None)?;
            }
            'o' | 'l' => {
                let reading = if key == 'o' {
                    ensure!(
                        menu.can_decline(&self.mission, npc),
                        "no available mission offer"
                    );
                    Reading::Declined
                } else {
                    ensure!(
                        menu.can_read_reply(&self.mission, npc),
                        "no recent mission reply"
                    );
                    Reading::Reply
                };
                *menu = CommunityMenu {
                    npc: menu.npc,
                    quest_index: menu.quest_index,
                    input: Mission,
                    reading: Some(reading),
                    ..Default::default()
                };
            }
            'j' | 'k' => {
                let len = menu.len(&self.mission, npc).max(1);
                menu.index = (menu.index + if key == 'k' { len - 1 } else { 1 }) % len;
                menu.typing = false;
            }
            '0'..='9' if menu.input.trade() => {
                let base = if menu.typing { menu.index + 1 } else { 0 };
                let n = base * 10 + (key as usize - '0' as usize);
                ensure!(
                    (1..=menu.len(&self.mission, npc)).contains(&n),
                    "invalid trade row"
                );
                menu.index = n - 1;
                menu.typing = true;
            }
            '.' => {
                let id = npc.id;
                if menu.can_converse(&self.mission, npc) {
                    return self.start_talk(id);
                }
                let continuing_dave =
                    matches!(menu.input, Dave(DaveReply::Ask | DaveReply::Invite));
                let asking = menu.input == AskTraining;
                if asking
                    && menu
                        .private_offer(world, npc)
                        .is_some_and(|o| o.blocked.is_some())
                {
                    self.cancel();
                    return Ok(());
                }
                // Ask only for a lesson that can start, so that a refusal
                // for money or a condition shows first.
                if !menu.confirm && menu.lockout(world, npc).is_some() {
                    let action = menu.action(&self.mission, npc)?;
                    let mut trial = world.clone();
                    if let Err(error) = trial.interact_npc_quest(npc.id, menu.quest_index, action) {
                        menu.blocked = true;
                        return Err(error);
                    }
                    menu.confirm = true;
                    return Ok(());
                }
                let look = Look::new(world);
                if let Err(error) = self.mission.interact(menu) {
                    menu.blocked = true;
                    return Err(error);
                }
                let mut command = format!(
                    "\"{}{}{}",
                    "]".repeat(menu.npc),
                    "n".repeat(menu.quest_index),
                    menu.input.key()
                );
                if matches!(menu.input, Train | PrivateLesson) {
                    command.push_str(&"j".repeat(menu.index));
                } else if menu.input.trade() {
                    command.push_str(&(menu.index + 1).to_string());
                }
                command.push('.');
                if menu.confirm {
                    command.push('y');
                }
                self.cancel();
                if continuing_dave && !self.mission.phase.finished() {
                    let world = &self.mission.world;
                    let dave = CommunityMenu::neighbors(world).position(|n| n.id == id);
                    if let Some(index) = dave.filter(|_| world.dave_dialogue(id).is_some()) {
                        self.mode = Mode::Community;
                        self.community.npc = index;
                        // Save the open topic in the menu, with replay ending
                        // in move mode as for other continued conversations.
                        command.push('"');
                        #[cfg(feature = "lua")]
                        self.open_lua_dialogue(None)?;
                    }
                }
                if asking && !self.mission.phase.finished() {
                    let world = &self.mission.world;
                    let teacher = CommunityMenu::neighbors(world).position(|n| n.id == id);
                    if let Some(index) = teacher.filter(|_| {
                        world
                            .private_training(id)
                            .is_some_and(|o| o.blocked.is_none() && o.chance.is_none())
                    }) {
                        self.mode = Mode::Community;
                        self.community.npc = index;
                        self.community.input = PrivateLesson;
                        // Action history always ends in move mode. The checkpoint
                        // stores the live, still-open lesson selector separately.
                        command.push('"');
                    }
                }
                self.legacy_pickup = None;
                self.commands.truncate(self.committed);
                self.commands.push_str(&command);
                self.commit_commands();
                self.follow_work(look, Default::default());
            }
            _ => {
                ensure!(
                    key == 'i' || world.npc_in_reach(npc),
                    "move closer to interact"
                );
                ensure!(
                    world.left_body() != Some(npc.id) || matches!(key, 'i' | 'm' | 'l'),
                    "cannot do that to your old body"
                );
                let (key, quest_index) = if key == 'n' {
                    let count = npc.quests().count();
                    ensure!(count > 1, "no other mission");
                    ('m', (menu.quest_index + 1) % count)
                } else {
                    (key, menu.quest_index)
                };
                let input = [
                    Talk,
                    Dave(DaveReply::Ask),
                    Dave(DaveReply::Invite),
                    Dave(DaveReply::Promise),
                    Dave(DaveReply::Decline),
                    Persuade,
                    Intimidate,
                    Mission,
                    Follow,
                    Guard,
                    Settle,
                    Forage,
                    Work(LaborKind::Sort),
                    Work(LaborKind::Till),
                    Work(LaborKind::ChopTrees),
                    Work(LaborKind::ChopPlanks),
                    Work(LaborKind::Fish),
                    Work(LaborKind::Mine),
                    Work(LaborKind::Butcher),
                    Work(LaborKind::Dissect),
                    Work(LaborKind::Build),
                    StopWork,
                    Accept,
                    Complete,
                    ClaimVictory,
                    Volunteer,
                    Teach,
                    Train,
                    AskTraining,
                    Abandon,
                    Buy,
                    Sell,
                    Donate,
                ]
                .into_iter()
                .find(|i| i.key() == key)
                .context("choose a conversation action")?;
                // A lesson can be paid with goods, whoever teaches it.
                ensure!(
                    !matches!(input, Buy | Sell)
                        || menu.input == PrivateLesson
                        || menu.drafting(world)
                        || world.can_trade(npc.id),
                    "this survivor does not trade"
                );
                ensure!(
                    input != Follow || world.can_order_follow(npc.id),
                    "recruit this survivor first"
                );
                ensure!(
                    !input.changes_mission() || !menu.read_only_mission(world, npc),
                    "this assignment is read-only"
                );
                if input == ClaimVictory {
                    menu.claim_chance(&self.mission, npc)
                        .context("cannot claim this kill")?;
                }
                if let Dave(choice) = input {
                    ensure!(
                        !menu.field
                            && world
                                .dave_dialogue(npc.id)
                                .is_some_and(|d| d.replies.iter().any(|r| r.0 == choice)),
                        "unavailable Dave reply"
                    );
                }
                ensure!(
                    input != Train || menu.can_train(world, npc),
                    "no reward lesson"
                );
                let input = if input == AskTraining {
                    let offer = menu
                        .private_offer(world, npc)
                        .context("no private lesson")?;
                    CommunityInput::training_menu(offer)
                } else {
                    input
                };
                let continuing = matches!(input, Train | PrivateLesson)
                    && world.pending_lesson(npc.id).is_some();
                let index = if !continuing
                    && menu.input != input
                    && menu.input.lists_lessons()
                    && input.lists_lessons()
                {
                    menu.index
                } else {
                    0
                };
                let quest_index = if continuing || matches!(input, AskTraining | PrivateLesson) {
                    0
                } else {
                    quest_index
                };
                ensure!(
                    input != Teach || menu.can_browse_skills(world, npc),
                    "no teacher available"
                );
                ensure!(
                    input != Volunteer || world.can_decline_payment(npc.id, quest_index),
                    "no optional payment"
                );
                ensure!(
                    !input.negotiation() || world.negotiation(npc.id).is_some(),
                    "no pending supply negotiation"
                );
                // A fee above the credit is left to pay with goods. Read it
                // before a Lua topic borrows the world again.
                let lesson = (deals(world) && menu.input == PrivateLesson)
                    .then(|| {
                        let fee = menu.private_offer(world, npc);
                        let fee = fee.and_then(|o| menu.lessons(world, npc).price(menu.index, o));
                        fee.filter(|&fee| fee > npc.credit).map(|_| menu.index)
                    })
                    .flatten()
                    .filter(|_| matches!(input, Buy | Sell));
                #[cfg(feature = "lua")]
                let mut lua = menu.lua.clone();
                #[cfg(feature = "lua")]
                if let Some(state) = &mut lua {
                    let id = npc.id;
                    state.topic = match input {
                        Mission => self
                            .mission
                            .world
                            .lua_dialogue_option(id, "TALK_MISSION_LIST")?,
                        Talk => self
                            .mission
                            .world
                            .clone()
                            .lua_open_dialogue(id, Some(true))?
                            .and_then(|r| r.topic),
                        _ => None,
                    };
                }
                *menu = CommunityMenu {
                    #[cfg(feature = "lua")]
                    lua,
                    deal: lesson.map(|row| Draft {
                        lesson: Some(row),
                        ..Draft::default()
                    }),
                    npc: menu.npc,
                    quest_index,
                    input,
                    index,
                    ..Default::default()
                };
            }
        }
        Ok(())
    }
}

impl Session<'_> {
    pub(crate) fn community_info(&self) -> serde_json::Value {
        use serde_json::json;
        let menu = &self.community;
        let world = &self.mission.world;
        let mut info = json!(menu);
        if menu.journal.is_some() {
            return info;
        }
        if let Some(npc) = menu.selected(world).filter(|_| menu.drafting(world)) {
            info["deal"] = json!({"chosen": menu.draft(), "quote": menu.quote(world, npc)});
        }
        info["nearby"] = json!(CommunityMenu::neighbors(world)
            .map(|n| n.id)
            .collect::<Vec<_>>());
        if let Some(npc) = menu.selected(world) {
            info["selected"] = json!(npc.id);
            if let Some(moves) = world.restock_in(npc.id) {
                info["restock_in"] = json!(moves);
            }
            #[cfg(feature = "lua")]
            if menu.lua.as_ref().is_some_and(|s| s.question.is_some()) {
                return info;
            }
            if let Some(d) = world.dave_dialogue(npc.id) {
                info["dave"] = json!({"topic":d.topic,"responses":d.replies.into_iter().map(|(reply,text)|
                    json!({"key":CommunityInput::Dave(reply).key(),"reply":reply,"text":text})
                ).collect::<Vec<_>>()});
            }
            if let Some(terms) = world.negotiation(npc.id) {
                info["negotiation"] = json!(terms);
            }
            if world.quest_contact(npc.id) {
                info["contact_requested"] = json!(true);
                if let Some(topic) = world.vault_topic(npc.id) {
                    info["expedition_topic"] = json!(topic.id());
                }
            }
            info["conversation"] = json!(world.talk_npc(npc.id).ok());
            #[cfg(feature = "lua")]
            if let Some(line) = menu
                .lua
                .as_ref()
                .and_then(|s| s.topic.as_deref())
                .and_then(|s| world.dialogue_line(s))
            {
                info["conversation"]["greeting"] = json!(line);
            }
            if !world.npc_in_reach(npc) {
                return info;
            }
            let selected = world.npc_quest_at(npc.id, menu.quest_index);
            info["mission"] = json!(selected);
            if selected.is_some()
                && world
                    .mission_trade_credit_at(npc.id, menu.quest_index)
                    .is_none()
            {
                info["mission"]["trade_credit"] = json!(0);
            }
            if world.mission_claim_exposed(npc.id, menu.quest_index) {
                info["claim_exposed"] = json!(true);
            } else if menu.missing_target(world, npc) {
                info["target_available"] = json!(false);
            }
            if let Some(chance) = menu.claim_chance(&self.mission, npc) {
                info["claim_chance"] = chance.into();
            }
            if world.can_decline_payment(npc.id, menu.quest_index) {
                info["can_decline_payment"] = json!(true);
            }
            if let Some(speech) = menu.speech(&self.mission, npc) {
                info["dialogue"] = json!(speech);
                info["dialogue"]["rows"] = json!(menu.dialogue(&self.mission, npc).len());
            }
            if let Some(q) = npc.quests().nth(menu.quest_index).filter(|q| {
                q.native_uid.is_some()
                    || npc.native_contact.is_some() && world.mission_variables().is_some()
            }) {
                if self.native_tracker_job(q) {
                    // A mission definition also contains the mapgen template and
                    // its exact spawn square. Neither belongs in a journal entry.
                    if let Some(person) = info["mission"]["goal"]
                        .get_mut("Person")
                        .and_then(serde_json::Value::as_object_mut)
                    {
                        person.remove("template");
                        person.remove("at");
                    }
                }
                if let Some(target) = q.native_uid.and_then(|uid| world.native_objective(uid)) {
                    info["native_objective"] = json!(target);
                    match self.native_mission_hint(npc, q) {
                        Some(NativeMissionHint::Tracker { cabin, name, .. }) => {
                            info["native_objective"]["person"]["name"] = json!(name);
                            if let Some(tile) = cabin {
                                info["tracker_target"] = json!(tile);
                            }
                        }
                        Some(NativeMissionHint::Animal {
                            site: Some(tile), ..
                        }) => {
                            info["animal_target"] = json!(tile);
                            if self.native_city_job(q) {
                                info["city_target"] = json!(tile);
                            }
                        }
                        Some(NativeMissionHint::Mother { name, site, .. }) => {
                            if let Some(name) = name {
                                info["mother_name"] = json!(name);
                            }
                            if let Some(tile) = site {
                                info["city_target"] = json!(tile);
                            }
                        }
                        Some(NativeMissionHint::Horde { name, forest, .. }) => {
                            info["horde_name"] = json!(name);
                            if let Some(tile) = forest {
                                info["horde_target"] = json!(tile);
                            }
                        }
                        _ => {}
                    }
                }
                info["quest"] = json!(q);
                info["quest_count"] = json!(npc.quests().count());
                if let Some(def) = selected {
                    info["conversation"]["offer"] = json!(def.offer);
                    info["conversation"]["advice"] = json!(def.advice);
                }
            }
            if menu.can_train(world, npc) {
                info["can_train"] = json!(true);
            }
            let private = menu.private_offer(world, npc);
            if let Some(offer) = private {
                info["private_training"] = json!(offer);
            }
            if let Some((class, locked)) = menu.lockout(world, npc).filter(|_| menu.confirm) {
                info["confirm_class"] = json!({"class":class,"locks_out":locked});
            }
            if menu.input == CommunityInput::Train && world.pending_lesson(npc.id).is_some() {
                let lesson = world.pending_lesson(npc.id).expect("pending");
                let key = if lesson.is_spell() {
                    "selected_spell"
                } else if lesson.is_style() {
                    "selected_style"
                } else {
                    "selected_skill"
                };
                info[key] = json!(lesson.subject_id());
                if let Some(expert) = lesson.spell_expert() {
                    info["spell_expert"] = json!(expert);
                    info["remaining_work"] = json!(lesson.remaining());
                    info["resume_training"] = json!({"tuition":0,"credit":npc.balance()});
                    if let Some(class) = CommunityMenu::pending_class(world, npc) {
                        info["learn_class"] = json!(class);
                    }
                }
                info["remaining_moves"] = json!(world.lesson_duration(lesson));
            } else if menu.input.lists_lessons() {
                let list = menu.lessons(world, npc);
                if menu.input == CommunityInput::PrivateLesson {
                    if let Some(lesson) = world.pending_lesson(npc.id).filter(|l| l.paused) {
                        info["private_training"]["resume"] = json!(true);
                        info["remaining_moves"] = json!(world.lesson_duration(lesson));
                        if lesson.is_spell() {
                            info["remaining_work"] = json!(lesson.remaining());
                        }
                    }
                    if let Some(fee) = private.and_then(|o| list.price(menu.index, o)) {
                        info["private_training"]["tuition"] = json!(fee);
                        info["private_training"]["credit"] = json!(npc.balance());
                        info["private_training"]["can_afford"] = json!(fee <= npc.credit);
                    }
                }
                if let Some(row) = list.spells.get(menu.index) {
                    info["selected_spell"] = json!(row.id);
                    info["spell_expert"] = json!(row.expert);
                    if let Some(class) = CommunityMenu::new_spell_class(world, row) {
                        info["learn_class"] = json!(class);
                    }
                } else if let Some(row) = list.style(menu.index) {
                    info["selected_style"] = json!(row.id);
                } else {
                    info["selected_skill"] = json!(list.skill(menu.index).map(|r| r.id));
                }
                if !list.spells.is_empty() {
                    info["teachable_spells"] = json!(list.spells);
                }
                if !list.styles.is_empty() {
                    info["teachable_styles"] = json!(list.styles);
                }
                info["teachable_skills"] = json!(list.skills);
            }
            if menu.input.trade() {
                info["goods"] = json!(menu.goods(world, npc));
            }
        }
        info
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::tests::{assert_same, checkout},
        controls::panels::tests::reload,
        mission::{CampaignRules, Start},
    };
    use crt_core::Survivor;

    fn merchant_session() -> (Session<'static>, u32) {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(77),
            quest_giver: Some("evac_merchant"),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mission = start.build(data, Some(maps)).unwrap();
        let mut game = Session::new(mission);
        game.key('"').unwrap();
        assert_eq!(game.mode, Mode::Community);
        assert_eq!(game.community.input, CommunityInput::Talk);
        let id = game.community.selected(&game.mission.world).unwrap().id;
        assert!(game.mission.world.can_accost(id));
        assert!(game.mission.world.can_disarm(id));
        assert!(game.mission.world.steal_choices(id).len() > 1);
        (game, id)
    }

    /// Attack (`*`), Disarm (`/`), and Steal (`-`) must not open accost
    /// prompts on non-Talk community screens (`Buy`, `Sell`, `Mission`,
    /// `Teach`, `Donate`), while still opening and cancelling normally on
    /// `CommunityInput::Talk`. Reproduces #671 with the seed-77 evac merchant.
    #[test]
    fn accost_keys_only_open_on_talk_screen() {
        let (mut game, id) = merchant_session();
        let pages = [
            CommunityInput::Buy,
            CommunityInput::Sell,
            CommunityInput::Mission,
            CommunityInput::Teach,
            CommunityInput::Donate,
        ];
        for page in pages {
            game.key(page.key()).unwrap();
            assert_eq!(game.community.input, page);
            for key in [ATTACK, DISARM, STEAL] {
                assert!(
                    game.key(key).is_err(),
                    "key `{key}` should be rejected on {page:?}"
                );
                assert_eq!(
                    game.community.accost, None,
                    "key `{key}` must not open accost on {page:?}"
                );
                assert_eq!(game.community.input, page);
            }
        }

        game.key(CommunityInput::Talk.key()).unwrap();
        assert_eq!(game.community.input, CommunityInput::Talk);
        for (key, expected) in [
            (ATTACK, Accost::Attack),
            (DISARM, Accost::Disarm),
            (STEAL, Accost::Steal(0)),
        ] {
            game.key(key).unwrap();
            assert_eq!(game.community.accost, Some(expected));
            game.key('n').unwrap();
            assert_eq!(game.community.accost, None);
            assert_eq!(game.community.input, CommunityInput::Talk);
        }
        assert!(!game.mission.world.npc(id).unwrap().hostile);
    }

    /// A pending accost prompt restored from an older checkpoint on a non-Talk
    /// screen must remain answerable (`j`/`k` for Steal, `n` to cancel, `y` to
    /// confirm), while cancelling returns to the page without re-enabling
    /// accost shortcuts there. Verifies checkpoint compatibility for #671.
    #[test]
    fn pending_accost_from_checkpoint_still_answers_outside_talk() {
        let (mut game, id) = merchant_session();
        game.key(CommunityInput::Buy.key()).unwrap();
        assert_eq!(game.community.input, CommunityInput::Buy);
        game.community.accost = Some(Accost::Steal(0));

        let mut game = reload(&game);
        assert_eq!(game.community.input, CommunityInput::Buy);
        assert_eq!(game.community.accost, Some(Accost::Steal(0)));
        assert!(game.key('m').is_err());
        game.key('j').unwrap();
        assert_eq!(game.community.accost, Some(Accost::Steal(1)));
        game.key('k').unwrap();
        assert_eq!(game.community.accost, Some(Accost::Steal(0)));
        game.key('n').unwrap();
        assert_eq!(game.community.accost, None);
        assert_eq!(game.community.input, CommunityInput::Buy);
        for key in [ATTACK, DISARM, STEAL] {
            assert!(game.key(key).is_err());
            assert_eq!(game.community.accost, None);
        }

        game.key(CommunityInput::Mission.key()).unwrap();
        assert_eq!(game.community.input, CommunityInput::Mission);
        game.community.accost = Some(Accost::Attack);
        let mut game = reload(&game);
        assert_eq!(game.community.input, CommunityInput::Mission);
        assert_eq!(game.community.accost, Some(Accost::Attack));
        game.key('y').unwrap();
        assert_eq!(game.mode, Mode::Move);
        assert!(game.mission.world.npc(id).unwrap().hostile);

        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(77),
            quest_giver: Some("evac_merchant"),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut replayed = Session::new(start.build(data, Some(maps)).unwrap());
        replayed.replay(game.commands()).unwrap();
        assert_same(&game, &replayed, "replayed checkpointed accost");
    }
}
