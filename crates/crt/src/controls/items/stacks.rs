//! BN `inventory_entry`: equal items stand on one line of an item list. Each
//! command still names one physical item, so saves and replays do not know
//! about lines.
use anyhow::{Context, Result};
use crt_core::{ItemInstance, World};

use super::{ItemMenu, Mode, Session};

#[cfg(test)]
mod tests;

/// Physical items that only their ids and an item letter tell apart.
#[derive(Clone, Debug)]
pub(crate) struct ItemStack {
    /// The copy with a letter comes last. The line keeps its letter while
    /// the others are used up.
    items: Vec<ItemInstance>,
    /// The copy that stands for the line.
    shown: usize,
}

impl ItemStack {
    fn single(it: ItemInstance) -> Self {
        Self {
            items: vec![it],
            shown: 0,
        }
    }

    pub(crate) fn item(&self) -> ItemInstance {
        self.items[self.shown]
    }

    pub(crate) fn items(&self) -> &[ItemInstance] {
        &self.items
    }

    pub(crate) fn has(&self, id: u64) -> bool {
        self.items.iter().any(|it| it.id == id)
    }

    pub(crate) fn copies(&self) -> usize {
        self.items.len()
    }

    /// Pieces of all copies. A bundle of bandages is one item with several.
    pub(crate) fn count(&self) -> u32 {
        self.items.iter().map(|it| u32::from(it.count)).sum()
    }

    /// The drop selector can also divide counted packs such as loose nails.
    pub(crate) fn drop_units(&self, world: &World) -> u32 {
        self.items
            .iter()
            .map(|&it| u32::from(world.drop_units(it)))
            .sum()
    }

    pub(crate) fn dimensions(&self, world: &World) -> (u64, u64) {
        self.items.iter().fold((0, 0), |(mg, ml), &it| {
            let (weight, volume) = match world.instance(it.id) {
                Some(_) => world.dimensions(it),
                // The world knows what is in a vessel of the cargo.
                None => world.transfer_dimensions(it.id, world.item_units(it.id)),
            };
            (mg + weight, ml + volume)
        })
    }

    pub(crate) fn letter(&self, world: &World) -> Option<char> {
        self.items.iter().find_map(|it| world.item_letter(it.id))
    }
}

/// Put equal items on one line. What is worn or wielded stays alone, and a
/// line never joins two squares.
pub(crate) fn fold(world: &World, items: Vec<ItemInstance>) -> Vec<ItemStack> {
    let mut stacks: Vec<ItemStack> = Vec::with_capacity(items.len());
    for it in items {
        // A hold is a place of its own, although its items have no square.
        let place = |it: ItemInstance| match world.instance(it.id) {
            Some(_) => (false, it.position),
            None => (true, world.reach_square(it.id)),
        };
        let equal = |stack: &&mut ItemStack| {
            let other = stack.items[0];
            other.kind == it.kind
                && place(other) == place(it)
                && !other.equipped
                && !it.equipped
                && world.same_inventory_line(other.id, it.id)
        };
        match stacks.iter_mut().find(equal) {
            Some(stack) => stack.items.push(it),
            None => stacks.push(ItemStack::single(it)),
        }
    }
    for stack in &mut stacks {
        stack
            .items
            .sort_by_key(|it| (world.item_letter(it.id).is_some(), it.id));
    }
    stacks
}

impl ItemMenu {
    /// The lines of the list. A copy that the cursor names stands for its
    /// line, which keeps older checkpoints and direct commands valid.
    pub(crate) fn stacks(&self, world: &World, mode: Mode) -> Vec<ItemStack> {
        let items = self.copies(world, mode);
        // One item with a typed count is what the older drop command names.
        let folds = self
            .selector
            .is_some_and(|selector| self.drop.is_some() || !selector.drops());
        if !folds {
            return items.into_iter().map(ItemStack::single).collect();
        }
        let mut stacks = fold(world, items);
        for stack in &mut stacks {
            let named = |it: &ItemInstance| Some(it.id) == self.id;
            stack.shown = stack.items.iter().position(named).unwrap_or(0);
        }
        stacks
    }

    /// The items of the list, one for each line.
    pub fn rows(&self, world: &World, mode: Mode) -> Vec<ItemInstance> {
        self.stacks(world, mode)
            .iter()
            .map(ItemStack::item)
            .collect()
    }
}

impl Session<'_> {
    /// The line with this physical item in the open list.
    pub(in crate::controls) fn line_of(&self, id: u64) -> Result<ItemStack> {
        self.menu
            .stacks(&self.mission.world, self.mode)
            .into_iter()
            .find(|stack| stack.has(id))
            .context("item no longer in this list")
    }

    /// The line that a letter of an item chooses.
    pub(super) fn line_with(&self, letter: char) -> Option<ItemStack> {
        let world = &self.mission.world;
        self.menu
            .stacks(world, self.mode)
            .into_iter()
            .find(|stack| stack.letter(world) == Some(letter))
    }

    /// BN `inventory_column::set_stack_favorite`: the whole line changes. The
    /// history gets the command of each item, and the list stays open.
    pub(super) fn favor_line(&mut self, id: u64) -> Result<()> {
        let menu = self.menu.clone();
        for it in self.line_of(id)?.items() {
            self.mode = Mode::Carried;
            self.menu = menu.clone();
            self.menu.id = Some(it.id);
            self.item_list_key('o')?;
        }
        self.mode = Mode::Carried;
        self.menu = menu;
        Ok(())
    }
}
