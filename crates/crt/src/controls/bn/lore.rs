//! The texts on items that the survivor has read, BN `avatar::snippets_read`.
use crate::controls::{
    look::{Key, LIST_ITEMS},
    transfer, Mode, Session,
};

impl Session<'_> {
    /// Keep the texts that the screen shows now. BN does it in `item::info`,
    /// so a look at the item is enough.
    pub(crate) fn remember_lore(&mut self) {
        if !self.mission.scenario_world() || self.mission.phase.finished() {
            return;
        }
        let Some(id) = self.shown_item() else {
            return;
        };
        let world = &self.mission.world;
        let seed = self.mission.seed().unwrap_or(0);
        // The window of a container also shows the texts of what is in it.
        let inside = world.nested(id).filter(|it| it.depth == 1).map(|it| it.id);
        for id in std::iter::once(id).chain(inside) {
            if let Some(text) = world.item_snippet(id, seed) {
                if !self.scenario_controls.lore.contains(text) {
                    self.scenario_controls.lore.insert(text.to_owned());
                }
            }
        }
    }

    /// The item whose description is on the screen.
    fn shown_item(&self) -> Option<u64> {
        let world = &self.mission.world;
        let menu = &self.menu;
        match self.mode {
            Mode::Nearby if menu.pickup.is_some() => {
                let (rows, ..) = menu.pickup_sheet_rows(world);
                let mut ids = rows.iter().map(|row| row.item.id);
                ids.find(|id| menu.id.map_or(true, |chosen| chosen == *id))
            }
            Mode::Carried if self.show_inventory_sheet() => {
                let lines = menu.stacks(world, self.mode);
                let items: Vec<_> = lines.iter().map(|line| line.item()).collect();
                Some(items[menu.index(&items)?].id)
            }
            Mode::Panel if self.panel.id == transfer::PANEL.id => {
                Some(self.panel.pages.last()?.row / 2)
            }
            Mode::Panel if self.panel.id == "look" || self.panel.id == LIST_ITEMS.id => {
                let page = self.panel.pages.last().map(|page| page.key);
                let Key::Item(id) = Key::read(page.or(self.panel.row)?)? else {
                    return None;
                };
                let it = world.instance(id)?;
                it.position
                    .map_or(true, |at| world.can_see(at))
                    .then_some(id)
            }
            _ => None,
        }
    }
}
