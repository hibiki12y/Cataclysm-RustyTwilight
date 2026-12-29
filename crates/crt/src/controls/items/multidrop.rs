//! BN `inventory_drop_selector`: mark items and amounts, see the load that
//! remains, then drop everything at once. Marks are free. The history gets
//! one ordinary drop for each item that leaves the survivor.
use std::collections::BTreeMap;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Action, Direction, DropPlan, ItemInstance, Outcome, World};
use serde::{Deserialize, Serialize};

use super::{selector, step_key, ItemMenu, Mode, Session};
use crate::{controls::Notice, messages::Message, view::marks::Tone};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct DropMenu {
    /// Chosen amounts by physical id, whatever the filter hides.
    marks: BTreeMap<u64, u16>,
    /// The amount typed before the next choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) quantity: Option<u16>,
    /// The neighboring square. Without it everything lands underfoot.
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<Direction>,
}

impl DropMenu {
    pub(super) fn towards(to: Option<Direction>) -> Self {
        Self {
            to,
            ..Default::default()
        }
    }

    pub(crate) fn marked(&self, id: u64) -> u16 {
        self.marks.get(&id).copied().unwrap_or(0)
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
            world.can_plan_drop(id) && world.instance(id).is_some_and(|it| n <= it.count)
        })
    }

    fn set(&mut self, it: ItemInstance, count: u16) {
        match count.min(it.count) {
            0 => self.marks.remove(&it.id),
            n => self.marks.insert(it.id, n),
        };
    }
}

/// The bag and the equipment are separate columns.
fn column(it: &ItemInstance) -> bool {
    it.equipped
}

impl Session<'_> {
    /// A click or the letter of an item: mark it, or take the mark away.
    pub(super) fn toggle_drop(&mut self, id: u64) -> Result<()> {
        let rows = self.menu.rows(&self.mission.world, self.mode);
        let it = *rows
            .iter()
            .find(|it| it.id == id)
            .context("item no longer in this list")?;
        let drop = self.menu.drop.as_mut().context("no items to drop")?;
        let count = match drop.quantity.take() {
            Some(n) => n,
            None if drop.marked(id) == 0 => it.count,
            None => 0,
        };
        drop.set(it, count);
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
        let rows = self.menu.rows(world, self.mode);
        let current = self.menu.index(&rows).map(|i| rows[i]);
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
                let it = current.context("no matching item in this list")?;
                let chosen: Vec<_> = if self.menu.by_category && key == 'l' {
                    let group = selector::group(world, it);
                    rows.iter()
                        .copied()
                        .filter(|&other| selector::group(world, other) == group)
                        .collect()
                } else {
                    vec![it]
                };
                self.menu.id = Some(it.id);
                if let Some(count) = drop.quantity.take() {
                    chosen.iter().for_each(|&it| drop.set(it, count));
                    return Ok(());
                }
                // First whatever is no favourite, then the favourites. A
                // group where everything is marked loses all its marks.
                let open = |favorite: bool| {
                    chosen
                        .iter()
                        .filter(|it| drop.marked(it.id) == 0)
                        .any(|it| world.item_favorite(it.id) == favorite)
                };
                let favorite = if open(false) {
                    Some(false)
                } else {
                    open(true).then_some(true)
                };
                for it in chosen {
                    match favorite {
                        None => drop.set(it, 0),
                        Some(kind) if world.item_favorite(it.id) == kind => {
                            drop.set(it, it.count);
                        }
                        Some(_) => {}
                    }
                }
            }
            ',' => {
                let side = current.as_ref().map(column);
                let loose: Vec<_> = rows
                    .iter()
                    .copied()
                    .filter(|it| Some(column(it)) == side)
                    .filter(|it| !world.item_favorite(it.id))
                    .filter(|it| !it.equipped || world.weapon_instance() == Some(it.id))
                    .collect();
                let count = drop.quantity.take().unwrap_or_else(|| {
                    if loose.iter().any(|it| drop.marked(it.id) > 0) {
                        0
                    } else {
                        u16::MAX
                    }
                });
                loose.into_iter().for_each(|it| drop.set(it, count));
            }
            '+' | '-' => {
                let it = current.context("no matching item in this list")?;
                let n = drop.marked(it.id);
                drop.set(
                    it,
                    if key == '+' {
                        n.saturating_add(1)
                    } else {
                        n.saturating_sub(1)
                    },
                );
                self.menu.id = Some(it.id);
            }
            '*' => {
                let id = current.context("no matching item in this list")?.id;
                self.menu.id = Some(id);
                // Marking a favourite closes the ordinary list.
                let menu = self.menu.clone();
                self.item_list_key('o')?;
                self.mode = Mode::Carried;
                self.menu = menu;
            }
            _ => {
                let id = rows
                    .iter()
                    .find(|it| world.item_letter(it.id) == Some(key))
                    .context("mark items and confirm")?
                    .id;
                return self.toggle_drop(id);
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
        let world = &self.mission.world;
        let plan = drop.plan(world);
        let to = drop.to;
        let here = world.player();
        let zone = world.active_zone().to_owned();
        let position = match to {
            Some(dir) => here.neighbor(dir).context("outside map")?,
            None => here,
        };
        let start = world.elapsed_moves();
        self.cancel();
        let last = plan.drops.len().saturating_sub(1);
        for (index, entry) in plan.drops.into_iter().enumerate() {
            let world = &self.mission.world;
            // An earlier drop can hurt, move or stop the survivor.
            if world.hp() == 0
                || world.player() != here
                || world.active_zone() != zone
                || world.drop_cost(entry.id, entry.count).is_err()
                || self.mission.phase.finished()
                || self.mode != Mode::Move
                || !self.lessons.is_empty()
            {
                return Ok(());
            }
            self.mode = Mode::Carried;
            self.menu.id = Some(entry.id);
            self.menu.count = Some(entry.count);
            self.menu.aiming = to.is_some();
            self.request_item(
                to.map_or('.', step_key),
                Action::Drop {
                    id: entry.id,
                    count: entry.count,
                    position,
                },
            )?;
            if self.settle()?
                || self.mode != Mode::Move
                || !matches!(self.mission.last, Some((Outcome::Dropped(_), _)))
                || index < last && self.mission.world.pickup_interrupted(start)
            {
                return Ok(());
            }
        }
        Ok(())
    }

    /// BN `drop_in_direction` asks for the square before it lists anything.
    pub(in crate::controls) fn drop_at(&mut self, at: crt_core::Point) -> Result<()> {
        let world = &self.mission.world;
        if !world.can_drop_at(at) {
            self.cancel();
            self.observe_message(Message::new(
                Tone::Warn,
                "이곳에는 물품을 놓을 수 없습니다!",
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
