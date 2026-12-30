//! The floor below, seen through the air of this one, for every client: the
//! map data of `Scene`, the letters of the terminal and the look list.
use std::collections::BTreeMap;

use crt_core::{Opening, Point};

use super::{
    flames::on_fire,
    scene::{Below, Body, Creature, Resident, Sprite},
    sight::Seen,
    Language,
};
use super::{View, DANGER, DIM};
use crate::mission::Mission;

/// The squares below by row and column, which is the order of the map.
pub(super) fn by_square<'a>(found: Vec<Opening<'a>>) -> BTreeMap<(u16, u16), Opening<'a>> {
    found.into_iter().map(|o| ((o.at.y, o.at.x), o)).collect()
}

impl View {
    /// One dim letter for the top thing on a square of the floor below.
    pub(super) fn lower_tile(&self, game: &Mission, below: &Opening) -> String {
        let (color, symbol) = if let Some(monster) = &below.monster {
            (DIM, self.enemy(game, monster.kind).0)
        } else if let Some(resident) = &below.resident {
            if resident.hostile {
                (DANGER, 'X')
            } else {
                (DIM, 'N')
            }
        } else if below.vehicle.is_some() {
            (DIM, 'V')
        } else if !below.corpses.is_empty() {
            (DIM, '%')
        } else if let [(item, _), rest @ ..] = below.items.as_slice() {
            let symbol = if rest.is_empty() {
                self.item(game, *item).0
            } else {
                '&'
            };
            (DIM, symbol)
        } else {
            let cell = below.cell;
            (
                DIM,
                cell.furniture.map_or(cell.terrain.symbol, |f| f.symbol),
            )
        };
        self.paint(color, symbol)
    }

    /// What lies below a square, in words.
    pub(super) fn lower_words(&self, game: &Mission, below: &Opening) -> String {
        let cell = below.cell;
        let mut words = vec![self
            .ground_name(cell.furniture.unwrap_or(cell.terrain))
            .to_owned()];
        if let Some(monster) = &below.monster {
            words.push(self.enemy(game, monster.kind).2.to_owned());
        }
        if let Some(resident) = &below.resident {
            let name = self.language.resident_name(&game.world, &resident.name);
            words.push(name.to_owned());
        }
        if let Some(vehicle) = below.vehicle.and_then(|id| game.world.vehicle(id)) {
            words.push(
                self.language
                    .vehicle_name(&game.world, vehicle)
                    .into_owned(),
            );
        }
        if !below.corpses.is_empty() {
            words.push(self.language.text("시체", "corpse").to_owned());
        }
        words.extend(
            below
                .items
                .iter()
                .map(|&(item, _)| self.item(game, item).1.to_owned()),
        );
        words.join(", ")
    }
}

impl Seen<'_, '_> {
    /// The floor below as data, row by row.
    pub(super) fn below(&self, ids: &mut super::scene::Ids) -> Vec<Below> {
        let squares = by_square(self.gaze().openings());
        let view = View {
            language: Language::default(),
            color: false,
        };
        let same = |at: Option<Point>, id: &str| {
            at.and_then(|p| squares.get(&(p.y, p.x)))
                .is_some_and(|o| o.cell.terrain.id == id)
        };
        squares
            .values()
            .map(|o| {
                let links = super::sight::SIDES
                    .into_iter()
                    .enumerate()
                    .filter(|&(_, dir)| same(o.at.neighbor(dir), &o.cell.terrain.id))
                    .fold(0, |mask, (bit, _)| mask | 1 << bit);
                Below {
                    at: o.at,
                    depth: o.depth,
                    terrain: Sprite {
                        id: ids.id(&o.cell.terrain.id),
                        glyph: o.cell.terrain.symbol,
                        links,
                    },
                    furniture: o.cell.furniture.map(|f| Sprite {
                        id: ids.id(&f.id),
                        glyph: f.symbol,
                        links: 0,
                    }),
                    vehicle: o
                        .vehicle
                        .and_then(|id| self.world().vehicle(id))
                        .and_then(|v| {
                            // BN shows who sits below, else the roof.
                            let above = o.resident.is_none() && o.monster.is_none();
                            self.vehicle_tile(v, o.at, above, ids)
                        }),
                    item: o
                        .items
                        .first()
                        .map(|&(item, _)| ids.id(self.world().item_id(item))),
                    more_items: o.items.len() > 1,
                    body: o.corpses.first().map(|(monster, rises)| Body {
                        at: o.at,
                        id: ids.id(monster),
                        rises: *rises,
                    }),
                    npc: o.resident.as_ref().map(|n| Resident {
                        at: o.at,
                        seed: n.id,
                        hostile: n.hostile,
                        figure: self.resident_figure(n.id, ids),
                    }),
                    monster: o.monster.as_ref().map(|m| Creature {
                        at: o.at,
                        id: ids.id(m.kind.id()),
                        glyph: view.enemy(self.mission(), m.kind).0,
                        burning: on_fire(self.world(), m),
                    }),
                }
            })
            .collect()
    }
}
