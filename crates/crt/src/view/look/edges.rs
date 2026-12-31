//! Objects in the margin are observations, not local instances. Only expose
//! the visible top item, corpse and nearest visible part of each vehicle.
use std::collections::BTreeMap;

use super::{Described, EdgeCreature, EdgeSquare, Key, Look, MapWindow, PanelRow, Point};

/// A web frame can share its existing sight pass with every language and filter.
#[derive(Clone, Copy, Default)]
pub(crate) struct VisibleEdges<'v, 'w, 'a> {
    pub(crate) creatures: &'v [EdgeCreature<'w, 'a>],
    pub(crate) squares: &'v [EdgeSquare<'a>],
}

type VehicleOrder<'w> = (u16, &'w str, u32);
type ItemOrder = (i32, i32, usize);

#[derive(Default)]
pub(super) struct ObjectRows<'w> {
    pub(super) vehicles: Vec<(VehicleOrder<'w>, PanelRow)>,
    pub(super) things: Vec<(&'w str, ItemOrder, PanelRow)>,
}

/// Extend the local survey's closest_points_first spiral across signed map
/// coordinates. Keep the original source order for several objects on one tile.
fn order(from: Point, [x, y]: [i16; 2], sequence: usize) -> ItemOrder {
    let dx = i32::from(x) - i32::from(from.x);
    let dy = i32::from(y) - i32::from(from.y);
    let r = dx.abs().max(dy.abs());
    let index = if r == 0 {
        0
    } else if dx == r && dy > -r {
        dy + r - 1
    } else if dy == r {
        3 * r - 1 - dx
    } else if dx == -r {
        5 * r - 1 - dy
    } else {
        7 * r + dx - 1
    };
    (r, index, sequence)
}

impl<'w> Look<'w, '_> {
    pub(super) fn local_order(&self, at: Point, sequence: usize) -> ItemOrder {
        order(self.gaze.from(), [at.x as i16, at.y as i16], sequence)
    }

    pub(super) fn edge_objects(&self, squares: &[EdgeSquare], by_category: bool) -> ObjectRows<'w> {
        let mut result = ObjectRows::default();
        if squares.is_empty() {
            return result;
        }
        let Some(window) = MapWindow::for_mission(self.mission) else {
            return result;
        };
        let world = self.world();
        let lang = self.view.language;
        let from = self.gaze.from();
        let mut eyes = from;
        window.translate(&mut eyes);
        let mut nearest = BTreeMap::new();
        for &square in squares {
            let EdgeSquare::Shown { at, objects, .. } = square else {
                continue;
            };
            if objects.item.is_none() && objects.body.is_none() && objects.vehicle.is_none() {
                continue;
            }
            let Some(pos) = window.margin(at, self.mission) else {
                continue;
            };
            let distance = crt_core::look_distance(eyes, pos);
            let place = || self.whereabouts(distance, crt_core::look_bearing(eyes, pos));
            if let Some(kind) = objects.item {
                let id = world.item_id(kind);
                let (category, label) =
                    self.item_group_label(by_category, || world.inventory_group_for_kind(kind));
                let more = if objects.more_items {
                    self.tr("외 다른 물품", "and more")
                } else {
                    ""
                };
                let mut row = PanelRow::new(
                    Key::EdgeItem(at).id(),
                    [
                        label.to_owned(),
                        lang.item_name_of(world, kind).to_owned(),
                        more.to_owned(),
                        place(),
                    ],
                );
                row.detail = self.description(Described::Item, id);
                row.terms.push(id.to_owned());
                result.things.push((category, order(from, at, 0), row));
            }
            if let Some((id, rises)) = objects.body {
                let status = if rises {
                    self.tr("되살아날 수 있음", "May revive")
                } else {
                    ""
                };
                let mut row = PanelRow::new(
                    Key::EdgeBody(at).id(),
                    [
                        self.tr("시체", "Corpse").to_owned(),
                        lang.monster_name_by_id(world.map().catalog(), id)
                            .to_owned(),
                        status.to_owned(),
                        place(),
                    ],
                );
                row.detail = self.description(Described::Monster, id);
                row.terms.push(id.to_owned());
                result.things.push(("corpses", order(from, at, 1), row));
            }
            if let Some((id, _)) = objects.vehicle.filter(|_| distance <= 60) {
                let mount = (distance, at[1], at[0]);
                let best = nearest.entry(id).or_insert(mount);
                *best = mount.min(*best);
            }
        }
        for (id, (distance, y, x)) in nearest {
            let Some(vehicle) = world.vehicle(id) else {
                continue;
            };
            let at = [x, y];
            let Some(pos) = window.margin(at, self.mission) else {
                continue;
            };
            let mut row = PanelRow::new(
                Key::EdgeVehicle(at).id(),
                [
                    self.tr("차량", "Vehicle").to_owned(),
                    lang.vehicle_name(world, vehicle).into_owned(),
                    String::new(),
                    self.whereabouts(distance, crt_core::look_bearing(eyes, pos)),
                ],
            );
            row.terms.push(vehicle.prototype.clone());
            result
                .vehicles
                .push(((distance, vehicle.prototype.as_str(), id), row));
        }
        result
    }

    /// Rebuild from the current filtered sight records. A saved menu cannot
    /// recover a former occupant from memory or inspect a parked vehicle's hold.
    pub(super) fn edge_object_detail(
        &self,
        key: Key,
        squares: &[EdgeSquare],
    ) -> Option<(String, Vec<PanelRow>)> {
        let visible = self.edge_objects(squares, false);
        let row = visible
            .things
            .into_iter()
            .map(|(_, _, row)| row)
            .chain(visible.vehicles.into_iter().map(|(_, row)| row))
            .find(|row| row.id == key.id())?;
        let title = if matches!(key, Key::EdgeBody(_)) {
            format!("{} {}", row.cells[0], row.cells[1])
        } else {
            row.cells[1].clone()
        };
        let rows = self.text_rows(&[row.detail, row.cells[2].clone(), row.cells[3].clone()]);
        Some((title, rows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{Language, View};
    use std::collections::BTreeSet;

    /// A corpse can lie under an item on the same square. Distinct row ids
    /// keep their details separate, and memory reveals neither description.
    #[test]
    fn edge_nearby_distinguishes_a_corpse_from_an_item_on_the_same_square() {
        let game = crate::client::tests::shelter();
        let mission = &game.mission;
        let at = [-1, 1];
        let mut objects = crt_core::EdgeObjects::default();
        objects.item = Some(crt_core::Item::Bandage);
        objects.more_items = true;
        objects.body = Some(("mon_zombie", true));
        let shown = EdgeSquare::Shown {
            at,
            cell: crt_core::Cell {
                terrain: mission.world.map().catalog().terrain("t_dirt").unwrap(),
                furniture: None,
            },
            objects,
            dim: false,
        };
        let hidden = EdgeSquare::Memory {
            at,
            glyph: '.',
            kind: 0,
        };
        let keys = [
            Key::EdgeSquare(at),
            Key::EdgeMonster(at),
            Key::EdgeNpc(at),
            Key::EdgeItem(at),
            Key::EdgeBody(at),
            Key::EdgeVehicle(at),
        ];
        let ids = keys.map(Key::id);
        assert_eq!(ids.into_iter().collect::<BTreeSet<_>>().len(), keys.len());
        assert_eq!(ids.map(Key::read), keys.map(Some));
        assert_eq!(Key::read(ids[0] | (4 << 36)), None);
        for language in [Language::En, Language::Ko] {
            let look = Look {
                view: View {
                    language,
                    color: false,
                },
                mission,
                gaze: mission.world.gaze(),
            };
            let rows = look.edge_objects(&[shown], false).things;
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0].2.id, Key::EdgeItem(at).id());
            assert_eq!(rows[0].2.cells[1], language.text("붕대", "Bandages"));
            assert_eq!(
                rows[0].2.cells[2],
                language.text("외 다른 물품", "and more")
            );
            assert_eq!(rows[1].2.id, Key::EdgeBody(at).id());
            assert_eq!(rows[1].2.cells[0], language.text("시체", "Corpse"));
            assert_eq!(
                rows[1].2.cells[2],
                language.text("되살아날 수 있음", "May revive")
            );
            assert!(look.edge_objects(&[hidden], false).things.is_empty());
            for (_, _, row) in rows {
                let key = Key::read(row.id).unwrap();
                let (title, lines) = look.edge_object_detail(key, &[shown]).unwrap();
                assert!(title.contains(&row.cells[1]));
                assert!(lines.iter().any(|line| line.cells[0] == row.cells[2]));
                assert!(look.edge_object_detail(key, &[hidden]).is_none());
                assert!(look.edge_object_detail(key, &[]).is_none());
            }
        }
    }
}
