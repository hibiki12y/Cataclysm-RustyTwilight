//! BN `inventory_drop_selector`: mark items and amounts, see the load that
//! remains, then drop everything at once. Marks are free. The history gets
//! one ordinary drop for each item that leaves the survivor. A star before a
//! drop says that it goes with the one before it, so that the log has one line
//! for each turn, as in BN.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use anyhow::{bail, ensure, Context, Result};
use crt_core::{BagDrop, Direction, DropPlan, Outcome, World};
use serde::{Deserialize, Serialize};

use super::{direction_for_key, selector, stacks::ItemStack, step_key, ItemMenu, Mode, Session};
use crate::{
    controls::{
        interrupt::{Distraction, Heed, Rest, Task},
        rest::Look,
        transfer, Notice,
    },
    messages::Message,
    view::{marks::Tone, transfer::left_behind},
};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct DropMenu {
    /// Chosen amounts by physical id, whatever the filter hides.
    marks: BTreeMap<u64, u16>,
    /// Older saves counted physical packs. A mark of one meant a whole pack.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    counts_charges: bool,
    /// The amount typed before the next choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) quantity: Option<u16>,
    /// The neighboring square. Without it everything lands underfoot.
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<Direction>,
}

/// The items of a drop list that something came before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DropRest {
    /// Ids and how many of each, in the order of the list.
    items: VecDeque<(u64, u16)>,
    /// What goes with a bag among them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bags: BTreeMap<u64, BagDrop>,
    /// The key of the direction, or a full stop for the square underfoot.
    key: char,
}

impl DropRest {
    pub(in crate::controls) fn valid(&self) -> bool {
        let bag = |id: &u64| self.items.iter().any(|(item, _)| item == id);
        !self.items.is_empty()
            && self.parts().all(|&(_, count)| count > 0)
            && self.bags.keys().all(bag)
            && (self.key == '.' || direction_for_key(self.key).is_some())
    }

    pub(in crate::controls) fn count(&self) -> u32 {
        self.parts().map(|&(_, count)| u32::from(count)).sum()
    }

    fn parts(&self) -> impl Iterator<Item = &(u64, u16)> {
        let bags = self.bags.values();
        self.items
            .iter()
            .chain(bags.flat_map(|bag| bag.contents.iter().chain(&bag.spilled)))
    }
}

impl DropMenu {
    pub(super) fn towards(to: Option<Direction>) -> Self {
        Self {
            to,
            counts_charges: true,
            ..Default::default()
        }
    }

    /// Only a restored world knows how many charges a marked pack contains.
    /// Check the old limit first so a malformed mark cannot become valid.
    pub(crate) fn restore_marks(&mut self, world: &World) -> Result<()> {
        if !self.counts_charges {
            for (&id, count) in &mut self.marks {
                let it = world
                    .instance(id)
                    .filter(|it| (1..=it.count).contains(count))
                    .context("invalid saved item selection")?;
                if *count == it.count {
                    *count = world.drop_units(it);
                }
            }
            self.counts_charges = true;
        }
        Ok(())
    }

    /// The chosen pieces of a line.
    pub(crate) fn marked(&self, line: &ItemStack) -> u32 {
        let marks = line.items().iter().filter_map(|it| self.marks.get(&it.id));
        marks.map(|&n| u32::from(n)).sum()
    }

    pub(crate) fn plan(&self, world: &World) -> DropPlan {
        world.plan_drops(&self.marks)
    }

    pub(super) fn valid(&self, menu: &ItemMenu, adjacent: bool) -> bool {
        self.to.is_some() == adjacent
            && menu.count.is_none()
            && !menu.aiming
            && !menu.typing_id
            && self.marks.values().all(|&n| n > 0)
    }

    pub(super) fn valid_source(&self, world: &World) -> bool {
        self.to.map_or(true, |dir| {
            world
                .player()
                .neighbor(dir)
                .is_some_and(|at| world.can_drop_at(at))
        }) && self.marks.iter().all(|(&id, &n)| {
            world.can_plan_drop(id)
                && world
                    .instance(id)
                    .is_some_and(|it| n <= world.drop_units(it))
        })
    }

    /// Choose the first `count` pieces of a line.
    fn set(&mut self, world: &World, line: &ItemStack, mut count: u32) {
        for &it in line.items() {
            let n = u16::try_from(count)
                .unwrap_or(u16::MAX)
                .min(world.drop_units(it));
            count -= u32::from(n);
            match n {
                0 => self.marks.remove(&it.id),
                n => self.marks.insert(it.id, n),
            };
        }
    }
}

/// The bag and the equipment are separate columns.
fn column(line: &ItemStack) -> bool {
    line.item().equipped
}

impl Session<'_> {
    /// A loaded bag may take other items with it. Show the whole plan before
    /// committing it, just as if the player had marked this bag in Multidrop.
    pub(super) fn preview_bag_drop(&mut self, id: u64) -> Result<()> {
        self.drop_at(self.mission.world.player())?;
        if self.menu.drop.is_some() {
            self.toggle_drop(id)?;
        }
        Ok(())
    }

    /// A click or the letter of an item: mark it, or take the mark away.
    pub(super) fn toggle_drop(&mut self, id: u64) -> Result<()> {
        let line = self.line_of(id)?;
        let world = &self.mission.world;
        let drop = self.menu.drop.as_mut().context("no items to drop")?;
        let count = match drop.quantity.take() {
            Some(n) => n.into(),
            None if drop.marked(&line) == 0 => line.drop_units(world),
            None => 0,
        };
        drop.set(world, &line, count);
        self.menu.id = Some(id);
        self.notice = None;
        Ok(())
    }

    pub(super) fn drop_key(&mut self, key: char) -> Result<()> {
        match key {
            '\t' | '[' | ']' | '{' | '}' | 'h' => {
                self.navigate_items(key);
                return Ok(());
            }
            'j' | 'k' if self.menu.by_category => {
                self.navigate_items(key);
                return Ok(());
            }
            'w' | 's' | 'k' | 'j' | 't' | '/' | '\'' | ';' => return self.item_list_key(key),
            _ => {}
        }
        let world = &self.mission.world;
        let rows = self.menu.stacks(world, self.mode);
        let current = match self.menu.id {
            Some(id) => rows.iter().find(|line| line.has(id)),
            None => rows.first(),
        };
        let drop = self.menu.drop.as_mut().context("no items to drop")?;
        match key {
            '0'..='9' => {
                let digit = u32::from(key) - u32::from('0');
                let n = u32::from(drop.quantity.unwrap_or(0)) * 10 + digit;
                drop.quantity = Some(u16::try_from(n).context("quantity too large")?);
            }
            '\u{8}' => drop.quantity = drop.quantity.map(|n| n / 10).filter(|&n| n > 0),
            // Without items, Enter still explains what is missing.
            '.' if drop.quantity.is_none() || current.is_none() => return self.drop_marked(),
            '.' | 'l' => {
                let line = current.context("no matching item in this list")?;
                let chosen: Vec<_> = if self.menu.by_category && key == 'l' {
                    let group = selector::group(world, line.item());
                    rows.iter()
                        .filter(|other| selector::group(world, other.item()) == group)
                        .collect()
                } else {
                    vec![line]
                };
                self.menu.id = Some(line.item().id);
                if let Some(count) = drop.quantity.take() {
                    let count = count.into();
                    chosen.iter().for_each(|line| drop.set(world, line, count));
                    return Ok(());
                }
                // First whatever is no favourite, then the favourites. A
                // group where everything is marked loses all its marks.
                let favored = |line: &ItemStack| world.item_favorite(line.item().id);
                let open = |favorite: bool| {
                    chosen
                        .iter()
                        .filter(|line| drop.marked(line) == 0)
                        .any(|line| favored(line) == favorite)
                };
                let favorite = if open(false) {
                    Some(false)
                } else {
                    open(true).then_some(true)
                };
                for line in chosen {
                    match favorite {
                        None => drop.set(world, line, 0),
                        Some(kind) if favored(line) == kind => {
                            drop.set(world, line, line.drop_units(world))
                        }
                        Some(_) => {}
                    }
                }
            }
            ',' => {
                let side = current.map(column);
                let loose: Vec<_> = rows
                    .iter()
                    .filter(|line| Some(column(line)) == side)
                    .filter(|line| {
                        let it = line.item();
                        !world.item_favorite(it.id)
                            && (!it.equipped || world.weapon_instance() == Some(it.id))
                    })
                    .collect();
                let count = match drop.quantity.take() {
                    Some(n) => n.into(),
                    None if loose.iter().any(|line| drop.marked(line) > 0) => 0,
                    None => u32::MAX,
                };
                loose
                    .into_iter()
                    .for_each(|line| drop.set(world, line, count));
            }
            '+' | '-' => {
                let line = current.context("no matching item in this list")?;
                let n = drop.marked(line);
                drop.set(
                    world,
                    line,
                    if key == '+' {
                        n.saturating_add(1)
                    } else {
                        n.saturating_sub(1)
                    },
                );
                self.menu.id = Some(line.item().id);
            }
            '*' => {
                let line = current.context("no matching item in this list")?;
                let id = line.item().id;
                self.menu.id = Some(id);
                self.favor_line(id)?;
            }
            _ => {
                let line = self.line_with(key).context("mark items and confirm")?;
                return self.toggle_drop(line.item().id);
            }
        }
        Ok(())
    }

    fn drop_marked(&mut self) -> Result<()> {
        let drop = self.menu.drop.as_ref().context("no items to drop")?;
        if drop.marks.is_empty() {
            self.notice = Some(Notice::Kept(Message::new(
                Tone::Plain,
                "고른 물품이 없습니다.  오른쪽 화살표로 고르세요.",
                "No items were selected.  Use RIGHT to select them.",
            )));
            return Ok(());
        }
        let DropPlan { drops, bags, .. } = drop.plan(&self.mission.world);
        let within: BTreeSet<_> = bags
            .values()
            .flat_map(|bag| bag.contents.iter().chain(&bag.spilled))
            .map(|&(id, _)| id)
            .collect();
        let items = drops
            .into_iter()
            .filter(|entry| !within.contains(&entry.id));
        let rest = DropRest {
            items: items.map(|entry| (entry.id, entry.count)).collect(),
            bags,
            key: drop.to.map_or('.', step_key),
        };
        self.cancel();
        self.drop_rest(rest, &BTreeSet::new())
    }

    pub(in crate::controls) fn drop_rest(
        &mut self,
        mut rest: DropRest,
        ignored: &BTreeSet<Distraction>,
    ) -> Result<()> {
        let world = &self.mission.world;
        let key = rest.key;
        let here = world.player();
        let zone = world.active_zone().to_owned();
        let mut first = true;
        while let Some((id, count)) = rest.items.pop_front() {
            let world = &self.mission.world;
            let Some(it) = world.instance(id) else {
                return Ok(());
            };
            let (look, start) = (Look::new(world), world.elapsed_moves());
            let units = world.drop_units(it);
            // What does not fit into the pockets that remain goes down with its bag.
            let can_drop = if rest.bags.contains_key(&id) {
                world.can_plan_drop(id)
            } else {
                world.drop_cost(id, count.min(it.count)).is_ok()
            };
            // An earlier drop can hurt, move or stop the survivor.
            if world.hp() == 0
                || world.player() != here
                || world.active_zone() != zone
                || count > units
                || !can_drop
                || self.mission.phase.finished()
                || self.mode != Mode::Move
            {
                return Ok(());
            }
            if let Some(load) = rest.bags.remove(&id) {
                self.together = !first;
                let put = self.put_down_bag(id, &load, key);
                self.together = false;
                if !put {
                    // Too much for one record, or the pack has changed since.
                    // One after the other they go in any case.
                    rest.items.push_front((id, count));
                    for part in load.contents.into_iter().chain(load.spilled).rev() {
                        rest.items.push_front(part);
                    }
                    continue;
                }
                first = false;
                if self.mission.world.passed_out()
                    || self.stops_drops(&rest)
                    || !self.heed_drops(&look, start, &rest, ignored)
                {
                    return Ok(());
                }
                continue;
            }
            self.mode = Mode::Carried;
            self.menu.id = Some(id);
            self.menu.count = Some(if count == units { it.count } else { count });
            self.menu.split_drop = count < units && it.count < units;
            self.menu.aiming = key != '.' || self.menu.split_drop;
            let action = self
                .menu
                .drop_action(world, it, key)
                .context("outside map")?;
            self.together = !std::mem::take(&mut first);
            self.request_item(key, action)?;
            self.together = false;
            if self.settle()?
                || self.stops_drops(&rest)
                || !self.heed_drops(&look, start, &rest, ignored)
            {
                return Ok(());
            }
        }
        Ok(())
    }

    fn stops_drops(&self, rest: &DropRest) -> bool {
        self.mode != Mode::Move
            || !matches!(self.mission.last, Some((Outcome::Dropped(_), _)))
            || rest.items.is_empty()
    }

    /// Whether the next drop follows at once.
    fn heed_drops(
        &mut self,
        look: &Look,
        start: u64,
        rest: &DropRest,
        ignored: &BTreeSet<Distraction>,
    ) -> bool {
        match self.heed(look, start, ignored) {
            Heed::Calm | Heed::Ignored => return true,
            Heed::Ask(kind, reason) => {
                let rest = Rest::Drops(rest.clone());
                self.ask_about_rest((kind, reason), Task::Drop, ignored.clone(), rest);
            }
            Heed::Stop if self.asks_about_transfers() => {
                self.observe_message(left_behind(rest.count(), None));
            }
            Heed::Stop => {}
        }
        false
    }

    /// Put down a worn bag with its things in one go. False if nothing moved.
    fn put_down_bag(&mut self, id: u64, load: &BagDrop, key: char) -> bool {
        let deed = self.bag_drop(load, key);
        let row = transfer::item_row(id);
        (transfer::PANEL.available)(self)
            && deed
                .zip(row)
                .is_some_and(|(deed, row)| self.perform(&transfer::PANEL, row, deed).is_ok())
    }

    /// BN `drop_in_direction` asks for the square before it lists anything.
    pub(in crate::controls) fn drop_at(&mut self, at: crt_core::Point) -> Result<()> {
        let world = &self.mission.world;
        if !world.can_drop_at(at) {
            self.cancel();
            self.observe_message(Message::new(
                Tone::Warn,
                "여기에 물품을 놓을 수 없습니다!",
                "You can't place items here!",
            ));
            return Ok(());
        }
        let here = world.player();
        let to = Direction::ALL
            .into_iter()
            .find(|&dir| here.neighbor(dir) == Some(at));
        ensure!(to.is_some() || at == here, "choose an adjacent square");
        self.begin_item_action(if to.is_some() { "drop_adj" } else { "drop" })?;
        self.menu.drop = Some(DropMenu::towards(to));
        Ok(())
    }

    pub(super) fn drop_choice(&mut self, id: u64, verb: &str) -> Result<()> {
        if verb != "mark" {
            bail!("unknown drop choice");
        }
        self.toggle_drop(id)
    }
}
