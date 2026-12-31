//! The exchange of several goods at once. The lists Buy and Sell are the two
//! sides of one draft, and only the confirmed deal enters the history.
mod filter;
#[cfg(test)]
mod tests;

pub(super) use filter::Filters;
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use crt_core::{
    community::{Deal, Npc, NpcAction, Quote, Refusal},
    World,
};
use serde::{Deserialize, Serialize};

use super::{CommunityInput, CommunityMenu, CommunityReport, TradeRow};
use crate::controls::{rest::Look, Session};
use crate::mission::{Mission, Phase};

/// What the player has chosen so far.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Draft {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub take: BTreeMap<String, u16>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub give: BTreeSet<u64>,
    /// Filled containers to buy back.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub back: BTreeSet<u64>,
    /// The packs of a pile in the hands, if more than one goes.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub packs: BTreeMap<u64, u16>,
    /// The row of a private lesson that the goods pay for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lesson: Option<usize>,
    /// The resident said that it will not owe all of it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub warned: bool,
}

impl Draft {
    pub(crate) fn chosen(&self, row: &TradeRow) -> u16 {
        match row.physical {
            Some(id) if self.give.contains(&id) => self.packs.get(&id).copied().unwrap_or(1),
            Some(id) => u16::from(self.back.contains(&id)),
            None => self.take.get(&row.name).copied().unwrap_or(0),
        }
    }

    /// `buying`: the row is in the list of the resident.
    fn set(&mut self, row: &TradeRow, amount: u16, buying: bool) {
        if let Some(id) = row.physical {
            self.packs.remove(&id);
            if amount > 1 {
                self.packs.insert(id, amount);
            }
        }
        match row.physical {
            Some(id) if amount > 0 && buying => {
                self.back.insert(id);
            }
            Some(id) if amount > 0 => {
                self.give.insert(id);
            }
            Some(id) => {
                self.back.remove(&id);
                self.give.remove(&id);
            }
            None if amount > 0 => {
                self.take.insert(row.name.clone(), amount);
            }
            None => {
                self.take.remove(&row.name);
            }
        }
        self.warned = false;
    }

    fn deal(&self, forgive: bool) -> Deal {
        Deal {
            take: self.take.clone(),
            give: self.give.clone(),
            back: self.back.clone(),
            packs: self.packs.clone(),
            forgive,
        }
    }
}

/// Whether this game trades several goods at once.
pub(crate) fn deals(world: &World) -> bool {
    world.in_wave(crt_core::gates::NPC_TRADE_BARTER)
}

fn side(input: CommunityInput) -> bool {
    matches!(input, CommunityInput::Buy | CommunityInput::Sell)
}

impl CommunityMenu {
    /// Whether this is one of the two lists of a draft.
    pub(crate) fn drafting(&self, world: &World) -> bool {
        !self.field && side(self.input) && deals(world)
    }

    pub(super) fn other_trade_side(&self) -> CommunityInput {
        if self.input == CommunityInput::Buy {
            CommunityInput::Sell
        } else {
            CommunityInput::Buy
        }
    }

    pub(crate) fn draft(&self) -> Draft {
        self.deal.clone().unwrap_or_default()
    }

    /// The lesson rows as the private lesson screen lists them, with the
    /// lesson that the draft pays for.
    fn lesson_choice(&self, world: &World, npc: &Npc, row: usize) -> Option<(NpcAction, u32)> {
        let menu = Self {
            input: CommunityInput::PrivateLesson,
            index: row,
            ..self.clone()
        };
        let offer = menu.private_offer(world, npc)?;
        if offer.chance.is_some() || offer.blocked.is_some() {
            return None;
        }
        let list = menu.lessons(world, npc);
        let fee = list.price(row, offer)?;
        let action = if let Some(spell) = list.spells.get(row) {
            NpcAction::PrivateSpell {
                spell: spell.id.to_owned(),
            }
        } else if let Some(style) = list.style(row) {
            NpcAction::PrivateStyle {
                style: style.id.to_owned(),
            }
        } else {
            NpcAction::PrivateLesson {
                skill: list.skill(row)?.id.to_owned(),
            }
        };
        Some((action, fee))
    }

    pub(crate) fn tuition(&self, world: &World, npc: &Npc) -> u32 {
        let row = self.deal.as_ref().and_then(|d| d.lesson);
        row.and_then(|row| self.lesson_choice(world, npc, row))
            .map_or(0, |choice| choice.1)
    }

    /// The totals and limits of the draft, as the rules see them.
    pub(crate) fn quote(&self, world: &World, npc: &Npc) -> Option<Quote> {
        let deal = self.draft().deal(false);
        world
            .trade_quote(npc.id, &deal, self.tuition(world, npc))
            .ok()
    }

    /// Both sides of the draft, each as its list shows it.
    fn sides(&self, world: &World, npc: &Npc) -> [Vec<TradeRow>; 2] {
        [CommunityInput::Buy, CommunityInput::Sell].map(|input| {
            let menu = Self {
                input,
                ..self.clone()
            };
            // A search only changes what is visible. Quotes, checkpoints
            // and replay always use the complete inventory on both sides.
            menu.all_goods(world, npc)
        })
    }

    pub(super) fn valid_draft(&self, world: &World, npc: &Npc) -> bool {
        let Some(draft) = &self.deal else {
            return true;
        };
        if !self.drafting(world) {
            return false;
        }
        let [theirs, mine] = self.sides(world, npc);
        draft.take.iter().all(|(name, &n)| {
            n > 0
                && theirs.iter().any(|r| {
                    r.physical.is_none() && r.name == *name && u32::from(n) <= u32::from(r.quantity)
                })
        }) && draft
            .give
            .iter()
            .all(|id| mine.iter().any(|r| r.physical == Some(*id)))
            && draft.packs.iter().all(|(id, &n)| {
                let row = mine.iter().find(|r| r.physical == Some(*id));
                draft.give.contains(id) && n > 1 && row.is_some_and(|r| n <= r.quantity)
            })
            && draft
                .back
                .iter()
                .all(|id| theirs.iter().any(|r| r.physical == Some(*id)))
            && draft
                .lesson
                .map_or(true, |row| self.lesson_choice(world, npc, row).is_some())
            && (!draft.warned
                || matches!(
                    self.quote(world, npc).and_then(|q| q.refusal),
                    Some(Refusal::Surplus(_))
                ))
    }

    /// The keys that replay the confirmed deal, however it was chosen.
    fn record(&self, world: &World, npc: &Npc, draft: &Draft) -> String {
        let mut keys = format!("\"{}", "]".repeat(self.npc));
        if let Some(row) = draft.lesson {
            keys.push(CommunityInput::PrivateLesson.key());
            keys.push_str(&"j".repeat(row));
        }
        let sides = self.sides(world, npc);
        for (input, rows) in [CommunityInput::Buy, CommunityInput::Sell]
            .into_iter()
            .zip(sides)
        {
            // A lesson can only be left for the side of the resident.
            if input == CommunityInput::Sell && draft.give.is_empty() {
                continue;
            }
            keys.push(input.key());
            let mut cursor = 0;
            for (i, row) in rows.iter().enumerate() {
                let amount = draft.chosen(row);
                if amount > 0 {
                    keys.push_str(&"j".repeat(i - cursor));
                    keys.push_str(&amount.to_string());
                    cursor = i;
                }
            }
        }
        keys.push_str(if draft.warned { ".." } else { "." });
        keys
    }
}

impl Mission<'_> {
    /// Confirm the draft. Returns false if only the question about a lost
    /// surplus was asked.
    fn trade_draft(&mut self, menu: &mut CommunityMenu) -> Result<bool> {
        let npc = menu.selected(&self.world).context("no adjacent survivor")?;
        let id = npc.id;
        let draft = menu.draft();
        ensure!(
            draft.lesson.is_some()
                || !draft.take.is_empty()
                || !draft.give.is_empty()
                || !draft.back.is_empty(),
            "choose something to trade"
        );
        let quote = menu.quote(&self.world, npc);
        if !draft.warned && matches!(quote.and_then(|q| q.refusal), Some(Refusal::Surplus(_))) {
            menu.deal = Some(Draft {
                warned: true,
                ..draft
            });
            return Ok(false);
        }
        let lesson = match draft.lesson {
            None => None,
            Some(row) => Some(Box::new(
                menu.lesson_choice(&self.world, npc, row)
                    .context("no private lesson")?
                    .0,
            )),
        };
        ensure!(self.campaign.is_some(), "not a campaign");
        let paid = lesson.is_some();
        let deal = draft.deal(draft.warned);
        let report = self
            .world
            .interact_npc(id, NpcAction::Barter { deal, lesson })?;
        self.clear_work_reports();
        let input = if paid {
            CommunityInput::PrivateLesson
        } else if report.received.is_empty() {
            CommunityInput::Sell
        } else {
            CommunityInput::Buy
        };
        let message = if self.world.mission_variables().is_some() {
            report.message
        } else {
            String::new()
        };
        self.campaign.as_mut().expect("campaign").community_report = Some(CommunityReport {
            id: report.id,
            input,
            moves: report.elapsed,
            received: report.received.len(),
            learned: report.learned,
            completed: report.completed,
            claim: report.claim,
            message,
        });
        self.last = None;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        Ok(true)
    }
}

impl Session<'_> {
    /// A key in one of the two lists of a draft. None for a key that leaves
    /// the trade, which drops the draft.
    pub(super) fn draft_key(&mut self, key: char) -> Option<Result<()>> {
        let world = &self.mission.world;
        if !self.community.drafting(world) {
            return None;
        }
        if self.mission.scenario_world() && matches!(key, '/' | '!' | '<' | '>') {
            return Some(self.edit_draft(key));
        }
        if !matches!(key, 'b' | 's' | 'j' | 'k' | 'l' | 'h' | '.' | '0'..='9') {
            // A key the trade does not handle must not silently discard
            // selected goods. Only explicit links leave this scenario menu.
            if self.mission.scenario_world() && !matches!(key, 'i' | 'm' | 'd') {
                return Some(Err(anyhow::anyhow!("choose a trade action")));
            }
            self.community.deal = None;
            self.community.other_trade_index = 0;
            self.community.trade_filters = Filters::default();
            return None;
        }
        Some(self.edit_draft(key))
    }

    fn edit_draft(&mut self, key: char) -> Result<()> {
        let scenario = self.mission.scenario_world();
        let world = &self.mission.world;
        let menu = &mut self.community;
        let npc = menu.selected(world).context("no adjacent survivor")?;
        ensure!(world.npc_in_reach(npc), "move closer to interact");
        menu.blocked = false;
        let rows = menu.goods(world, npc);
        match key {
            'b' | 's' => {
                let input = if key == 'b' {
                    CommunityInput::Buy
                } else {
                    CommunityInput::Sell
                };
                if !scenario {
                    menu.index = 0;
                } else if input != menu.input {
                    std::mem::swap(&mut menu.index, &mut menu.other_trade_index);
                    menu.trade_filters.switch();
                }
                menu.input = input;
                menu.typing = false;
            }
            'j' | 'k' => {
                let len = rows.len().max(1);
                menu.index = (menu.index + if key == 'k' { len - 1 } else { 1 }) % len;
                menu.typing = false;
            }
            '/' | '!' | '<' | '>' => menu.browse_trade(key, rows.len()),
            '.' => {
                // The rows of the record are those before the trade.
                let draft = menu.draft();
                let mut keys = menu.record(world, npc, &draft);
                if menu.confirm {
                    keys.push('y');
                } else if menu.lockout(world, npc).is_some() {
                    // A lesson that cannot start reports why. The question
                    // about a lost surplus is asked before this one.
                    let mut trial = world.clone();
                    let surplus = !draft.warned
                        && matches!(
                            menu.quote(world, npc).and_then(|q| q.refusal),
                            Some(Refusal::Surplus(_))
                        );
                    if !surplus {
                        let lesson = draft
                            .lesson
                            .and_then(|row| menu.lesson_choice(world, npc, row))
                            .context("no private lesson")?;
                        let action = NpcAction::Barter {
                            deal: draft.deal(draft.warned),
                            lesson: Some(Box::new(lesson.0)),
                        };
                        if let Err(error) = trial.interact_npc(npc.id, action) {
                            menu.blocked = true;
                            return Err(error);
                        }
                        menu.confirm = true;
                        return Ok(());
                    }
                }
                let look = Look::new(world);
                match self.mission.trade_draft(&mut self.community) {
                    Err(error) => {
                        self.community.blocked = true;
                        return Err(error);
                    }
                    Ok(false) => {}
                    Ok(true) => {
                        self.cancel();
                        self.legacy_pickup = None;
                        self.commands.truncate(self.committed);
                        self.commands.push_str(&keys);
                        self.commit_commands();
                        self.follow_work(look, Default::default());
                    }
                }
            }
            _ => {
                let row = rows.get(menu.index).context("no eligible items")?;
                let mut draft = menu.draft();
                let available = u32::from(row.quantity).min(u32::from(u16::MAX));
                let amount = match key {
                    // Digits already update the quote and are the legacy
                    // replay encoding. Right accepts that count, or all
                    // when the player has not entered a positive amount.
                    'l' if scenario && menu.typing && draft.chosen(row) > 0 => {
                        u32::from(draft.chosen(row))
                    }
                    'l' => available,
                    'h' => 0,
                    _ => {
                        let typed = if menu.typing {
                            u32::from(draft.chosen(row))
                        } else {
                            0
                        };
                        let digit = key as u32 - '0' as u32;
                        (typed * 10 + digit).min(available)
                    }
                };
                draft.set(row, amount as u16, menu.input == CommunityInput::Buy);
                menu.typing = key.is_ascii_digit();
                menu.deal = (draft != Draft::default()).then_some(draft);
            }
        }
        Ok(())
    }
}
