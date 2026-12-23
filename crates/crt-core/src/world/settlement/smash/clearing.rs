//! BN `mapgen_constructor::destroy`: break what stands on a square until something can be
//! there. Roofs do not fall and floors do not open.

use crate::{
    character::StartingItem,
    mapgen::ItemSource,
    random::Random,
    world::{items::has_flag, World},
    Cell, Point,
};

/// BN gives up on a square after this many blows.
const BLOWS: usize = 26;

impl World<'_> {
    /// Without settlement rules nothing breaks.
    pub(in crate::world) fn clear_for_vehicle(&mut self, p: Point, rolls: &mut Random) {
        let zone = self.active_zone().to_owned();
        let settled = self
            .settlement
            .as_ref()
            .is_some_and(|s| s.zones.contains_key(&zone));
        for _ in 0..BLOWS {
            let Some(cell) = self.map.at(p).filter(|c| c.move_cost().is_none()) else {
                break;
            };
            if !settled {
                break;
            }
            self.remove_web(p);
            if !has_flag(cell, "SEALED") {
                self.shatter_at(p, rolls);
            }
            if !self.break_for_vehicle(&zone, p, cell, rolls) {
                break;
            }
        }
    }

    /// BN `bash_items`: glass breaks in half of the cases. What it held is lost.
    fn shatter_at(&mut self, p: Point, rolls: &mut Random) {
        let ids: Vec<u64> = self
            .instances()
            .filter(|it| it.position == Some(p) && !it.equipped)
            .map(|it| it.id)
            .collect();
        for id in ids {
            let shatters = self
                .instance(id)
                .and_then(|it| self.item_definition(it.kind))
                .is_some_and(|d| {
                    d.flags.contains("SHATTERS")
                        || d.materials.len() == 1 && d.materials.contains("glass")
                });
            if shatters && rolls.below(2) == 0 {
                self.dismiss_item(id);
            }
        }
    }

    /// One blow on the furniture, else on the terrain. The drops fall before the tile changes.
    fn break_for_vehicle(
        &mut self,
        zone: &str,
        p: Point,
        cell: Cell<'_>,
        rolls: &mut Random,
    ) -> bool {
        let data = self.map.catalog();
        let Some(mut next) = self.map.at(p) else {
            return false;
        };
        let bash = if let Some(bash) = cell.furniture.and_then(|f| f.site.bash.as_ref()) {
            next.furniture = bash.furniture.as_deref().and_then(|id| data.furniture(id));
            bash
        } else if let Some(bash) = cell.terrain.site.bash.as_ref() {
            let id = bash.terrain.as_deref().filter(|&id| id != "t_null");
            let Some(terrain) = data.terrain(id.unwrap_or("t_dirt")) else {
                return false;
            };
            next.terrain = terrain;
            bash
        } else {
            return false;
        };
        let drops = bash
            .items
            .clone()
            .and_then(|items| ItemSource::try_from(items).ok())
            .and_then(|source| source.generate(data, rolls.next()).ok())
            .unwrap_or_default();
        for (id, count) in drops {
            let stack = data
                .item_definition(&id)
                .is_some_and(|d| d.count_by_charges);
            let (copies, count) = if stack { (1, count) } else { (count, 1) };
            for _ in 0..copies {
                let item = StartingItem {
                    id: id.clone(),
                    count,
                    ..StartingItem::default()
                };
                if let Ok(ids) = self.place_bn_stack(p, &[item]) {
                    self.settle_rubble(p, &ids, next.terrain.cost > 0);
                }
            }
        }
        let valley = zone == "valley";
        if let Some(site) = self.settlement.as_mut().and_then(|s| s.zones.get_mut(zone)) {
            let i = super::super::index(&self.map, p);
            site.crops.remove(&i);
            site.tanks.remove(&i);
            site.devices.remove(&i);
        }
        // The start valley is made anew with its vehicles, so the broken wall is part of it.
        let changed = if valley {
            self.settlement
                .as_mut()
                .expect("settled")
                .replace_base_tile(zone, &mut self.map, p, next)
        } else {
            self.edit_floor(zone, p, next)
        };
        self.invalidate_visibility();
        changed.is_ok()
    }
}

#[cfg(test)]
mod tests;
