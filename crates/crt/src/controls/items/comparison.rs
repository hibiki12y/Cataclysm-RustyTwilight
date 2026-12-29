//! BN `inventory_compare_selector`: two marks open two item windows side by
//! side, and leaving them takes the second mark away.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{Beside, ItemInstance, World};
use serde::{Deserialize, Serialize};

use super::{selector, ItemMenu, Session};
use crate::{controls::Notice, messages::Message, view::marks::Tone};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct CompareMenu {
    /// Physical ids in the order of the choice.
    marks: Vec<u64>,
}

/// What the survivor carries, and what lies in reach.
pub(super) fn candidates(world: &World) -> Vec<ItemInstance> {
    world.comparable_items(&world.gaze(), Beside::Reach)
}

impl CompareMenu {
    pub(crate) fn marked(&self, id: u64) -> bool {
        self.marks.contains(&id)
    }

    pub(crate) fn marks(&self) -> &[u64] {
        &self.marks
    }

    pub(super) fn valid(&self, menu: &ItemMenu) -> bool {
        self.marks.len() <= 2
            && (self.marks.len() < 2 || self.marks[0] != self.marks[1])
            && menu.count.is_none()
            && !menu.aiming
            && !menu.typing_id
    }

    fn toggle(&mut self, id: u64) {
        match self.marks.iter().position(|&mark| mark == id) {
            Some(at) => drop(self.marks.remove(at)),
            None if self.marks.len() < 2 => self.marks.push(id),
            None => {}
        }
    }

    /// Leave the two windows. Without them there is nothing to leave.
    pub(super) fn back(&mut self) -> bool {
        self.marks.len() == 2 && self.marks.pop().is_some()
    }
}

impl Session<'_> {
    /// The two items of the open windows. Somebody else can take one away.
    pub(crate) fn compared_pair(&self) -> Option<[ItemInstance; 2]> {
        let marks = self.menu.compare.as_ref()?.marks();
        if marks.len() != 2 {
            return None;
        }
        let items = candidates(&self.mission.world);
        let find = |id| items.iter().find(|it| it.id == id).copied();
        Some([find(marks[0])?, find(marks[1])?])
    }

    /// Forget the marks of items that are gone.
    fn prune_comparison(&mut self) {
        let items = candidates(&self.mission.world);
        if let Some(compare) = &mut self.menu.compare {
            compare
                .marks
                .retain(|&id| items.iter().any(|it| it.id == id));
        }
    }

    /// A click or the letter of an item.
    pub(super) fn toggle_comparison(&mut self, id: u64) -> Result<()> {
        self.prune_comparison();
        let rows = self.menu.rows(&self.mission.world, self.mode);
        ensure!(
            rows.iter().any(|it| it.id == id),
            "item no longer in this list"
        );
        let compare = self.menu.compare.as_mut().context("nothing to compare")?;
        ensure!(compare.marks.len() < 2, "close the comparison first");
        compare.toggle(id);
        self.menu.id = Some(id);
        self.notice = None;
        Ok(())
    }

    pub(super) fn compare_key(&mut self, key: char) -> Result<()> {
        self.prune_comparison();
        // Both windows only scroll, which each client does by itself.
        let open = self.menu.compare.as_ref().map_or(0, |it| it.marks.len()) == 2;
        ensure!(!open, "close the comparison first");
        match key {
            '\t' | '[' | ']' | '{' | '}' | 'h' => self.navigate_items(key),
            'j' | 'k' if self.menu.by_category => self.navigate_items(key),
            'w' | 's' | 'k' | 'j' | 't' | '/' | '\'' | ';' => return self.item_list_key(key),
            '.' => {
                self.notice = Some(Notice::Kept(Message::new(
                    Tone::Plain,
                    "비교하려면 물품이 두 개 필요합니다.  오른쪽 화살표로 고르세요.",
                    "You need two items for comparison.  Use RIGHT to select them.",
                )));
            }
            'l' => {
                let world = &self.mission.world;
                let rows = self.menu.rows(world, self.mode);
                let index = self.menu.index(&rows);
                let it = rows[index.context("no matching item in this list")?];
                if !self.menu.by_category {
                    return self.toggle_comparison(it.id);
                }
                // The whole group is selected: take what is not marked yet.
                let group = selector::group(world, it);
                let chosen: Vec<_> = rows
                    .iter()
                    .filter(|&&other| selector::group(world, other) == group)
                    .map(|it| it.id)
                    .collect();
                if let [id] = chosen[..] {
                    return self.toggle_comparison(id);
                }
                self.menu.id = Some(it.id);
                let compare = self.menu.compare.as_mut().context("nothing to compare")?;
                for id in chosen {
                    if !compare.marked(id) {
                        compare.toggle(id);
                    }
                }
            }
            _ => {
                let world = &self.mission.world;
                let rows = self.menu.rows(world, self.mode);
                let Some(it) = rows.iter().find(|it| world.item_letter(it.id) == Some(key)) else {
                    bail!("mark two items");
                };
                return self.toggle_comparison(it.id);
            }
        }
        Ok(())
    }
}
