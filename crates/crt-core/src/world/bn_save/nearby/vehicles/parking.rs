//! BN saves a vehicle in its pivot submap. CRT needs all its mounts on one
//! loaded floor. Find room only while reading BN, before placing new spawns.
use super::super::{Abs, Inventory, Nearby, Point, SUB};
use super::Parked;
use crate::{
    map::conditions::TileState,
    world::vehicles::{road, MountRotation},
    Map,
};
use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

fn absolute([x, y, z]: Abs, p: Point) -> Abs {
    [x + i32::from(p.x), y + i32::from(p.y), z]
}

fn clear(map: &Map<'_>, p: Point) -> bool {
    road(map, p)
        && map.at(p).is_some_and(|c| {
            c.furniture.is_none()
                && c.terrain.trap.is_none()
                && !["SWIMMABLE", "LAVA", "SHARP", "GOES_UP", "GOES_DOWN"]
                    .iter()
                    .any(|flag| c.terrain.has_flag(flag))
        })
}

/// Whether the square, on any floor, is over or under this area.
fn within(area: &Nearby, [x, y, _]: Abs) -> bool {
    area.local([x, y, area.origin[2]]).is_some()
}

impl Parked {
    fn unattended(&self) -> bool {
        let m = &self.motion;
        self.parked()
            && !self.anchored
            && !m.skidding
            && !m.falling
            && !m.flying
            && !m.floating
            && m.vertical_velocity == 0
            && m.claims.is_empty()
            && self.tow_point.is_none()
            && self.links.autopilot.is_none()
            && self.links.summon.is_none()
            && self.links.crew.is_empty()
            && self.links.carried.is_empty()
            && self.links.zones.is_empty()
    }

    /// Work in signed squares until all mounts fit, including those north
    /// or west of the floor. Several parts can share a mount.
    fn footprint(&self, corner: Abs) -> HashSet<Abs> {
        let [x, y, z] = absolute(corner, self.origin);
        let rotation = MountRotation::of(Some(crate::Wave::CURRENT));
        (z..)
            .zip(self.all_decks())
            .flat_map(|(z, deck)| {
                deck.parts.iter().map(move |part| {
                    let (dx, dy) = rotation.to_world(part.offset, deck.facing);
                    [x + dx, y + dy, z]
                })
            })
            .collect()
    }
}

/// Protect both ends of a crossing, including references from other areas.
/// No parking decision is needed when reloading the resulting checkpoint.
#[derive(Default)]
pub(in crate::world::bn_save::nearby) struct Parking {
    fixed: HashSet<Abs>,
    occupied: HashSet<Abs>,
    /// Mounts beyond their vehicle's own floor. They must withdraw from
    /// the neighbor, even if that neighbor has a parked vehicle there.
    overhangs: HashSet<Abs>,
    /// Where no deck can hang on the floors over vehicles with decks.
    closed: HashSet<Abs>,
    remote: bool,
}

impl Parking {
    /// Reserve the original positions before resolving any passenger claims.
    pub(in crate::world::bn_save::nearby) fn new(
        start: &Nearby,
        floors: &[Nearby],
        player: Abs,
        raw: &Value,
    ) -> Self {
        let mut spots = Self {
            remote: raw["controlling_vehicle"] == true && raw["in_vehicle"] != true
                || raw["values"]["remote_controlling_vehicle"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty()),
            ..Self::default()
        };
        spots.fixed.insert(player);
        if let Ok([x, y, z]) = Abs::deserialize(&raw["grab_point"]) {
            spots.fixed.insert([
                player[0].saturating_add(x),
                player[1].saturating_add(y),
                player[2].saturating_add(z),
            ]);
        }
        for area in std::iter::once(start).chain(floors) {
            let at = |p| absolute(area.origin, p);
            spots
                .fixed
                .extend(area.actors.residents.iter().map(|n| at(n.position)));
            spots
                .fixed
                .extend(area.actors.monsters.iter().map(|m| at(m.0)));
            for tile in area.conditions.iter().flat_map(|c| &c.devices) {
                if let TileState::Connector { vehicles } = &tile.state {
                    spots.fixed.extend(vehicles);
                }
            }
            for car in &area.fleet {
                let mut old = car.footprint(area.origin);
                old.insert(at(car.origin));
                let attached = !car.unattended();
                for p in old {
                    let taken = if area.local([p[0], p[1], area.origin[2]]).is_some() {
                        &mut spots.occupied
                    } else {
                        &mut spots.overhangs
                    };
                    if !taken.insert(p) || attached {
                        spots.fixed.insert(p);
                    }
                }
            }
        }
        spots
    }

    /// Note the walls and floors that BN saved over vehicles with decks.
    pub(in crate::world::bn_save::nearby) fn look_up<'a>(
        &mut self,
        areas: impl Iterator<Item = &'a Nearby> + Clone,
        data: &crate::Catalog,
    ) -> Result<()> {
        for area in areas.clone() {
            let [x, y, z] = area.origin;
            let over = areas.clone().any(|low| {
                let [lx, ly, lz] = low.origin;
                (lx, ly) == (x, y)
                    && lz < z
                    && usize::try_from(z - lz).is_ok_and(|n| n <= low.deck_floors())
            });
            if !over {
                continue;
            }
            let map = area.map(data, true)?;
            let shut = super::super::floors::squares().filter(|&p| {
                map.resident(p).is_some_and(|cell| {
                    !cell.terrain.has_flag("NO_FLOOR") && map.standing_cost(p).is_none()
                })
            });
            self.closed.extend(shut.map(|p| absolute(area.origin, p)));
        }
        Ok(())
    }

    /// Resolve in fleet order. Reserve each new footprint before choosing
    /// the next, and let the usual validator reject any unresolved mount.
    pub(in crate::world::bn_save::nearby) fn place(
        &mut self,
        area: &mut Nearby,
        player: Abs,
        inv: &mut Inventory<'_>,
    ) -> Result<()> {
        if self.remote || !area.fleet.iter().any(Parked::unattended) {
            return Ok(());
        }
        let map = area.map(inv.data, true)?;
        let at = |p| absolute(area.origin, p);
        self.fixed.insert(player);
        self.fixed
            .extend(area.actors.residents.iter().map(|n| at(n.position)));
        self.fixed
            .extend(map.initial_traps().iter().map(|t| at(t.position)));
        if let Some(c) = &area.conditions {
            self.fixed.extend(c.harmful(inv.data).map(at));
        }
        let mut moves = Vec::new();
        for (i, car) in area.fleet.iter().enumerate() {
            if !car.unattended()
                || !road(&map, car.origin)
                || area
                    .boarding
                    .as_ref()
                    .is_some_and(|b| b.vehicle as usize == i + 1)
            {
                continue;
            }
            if let Some(to) = self.nearest(area, &map, car) {
                moves.push((i, to));
            }
        }
        if !moves.is_empty() {
            inv.warnings.insert(
                "Parked vehicles that did not fit were moved to nearby clear ground.".into(),
            );
        }
        for (i, to) in moves {
            area.fleet[i].put(to);
        }
        Ok(())
    }

    fn nearest(&mut self, area: &Nearby, map: &Map<'_>, car: &Parked) -> Option<Point> {
        let mut old = car.footprint(area.origin);
        let mut supported = false;
        let mut blocked = false;
        for &pos in &old {
            if pos[2] != area.origin[2] {
                blocked |= self.closed.contains(&pos) || !within(area, pos);
                continue;
            }
            let Some((p, cell)) = area.local(pos).and_then(|p| Some((p, map.resident(p)?))) else {
                // Outside this floor or in a submap BN never saved.
                blocked = true;
                continue;
            };
            let t = cell.terrain;
            if t.has_flag("SWIMMABLE") || t.has_flag("DEEP_WATER") || t.id == "t_rock" {
                return None;
            }
            if road(map, p) {
                supported = true;
            } else if cell.furniture.is_none()
                && (t.has_flag("WALL") || t.has_flag("THIN_OBSTACLE"))
            {
                blocked = true;
            } else {
                return None;
            }
        }
        old.insert(absolute(area.origin, car.origin));
        // Only the vehicle that projects across the border can withdraw.
        // Never move a neighbor out from under somebody else's mount.
        if !supported
            || !blocked
            || !old.is_disjoint(&self.fixed)
            || old
                .intersection(&self.overhangs)
                .any(|&p| area.local(p).is_some())
        {
            return None;
        }
        let from = car.origin;
        let axis = |v| v / SUB * SUB..v / SUB * SUB + SUB;
        let mut pivots: Vec<_> = axis(from.y)
            .flat_map(|y| axis(from.x).map(move |x| Point { x, y }))
            .collect();
        pivots.sort_unstable_by_key(|&Point { x, y }| {
            let (dx, dy) = (from.x.abs_diff(x), from.y.abs_diff(y));
            (dx.max(dy), dx + dy, y, x)
        });
        let shift = |to: Point| {
            let dx = i32::from(to.x) - i32::from(from.x);
            let dy = i32::from(to.y) - i32::from(from.y);
            old.iter().map(move |&[x, y, z]| [x + dx, y + dy, z])
        };
        let to = pivots.into_iter().find(|&to| {
            shift(to).all(|pos| {
                !self.fixed.contains(&pos)
                    && !self.overhangs.contains(&pos)
                    && (!self.occupied.contains(&pos) || old.contains(&pos))
                    && if pos[2] == area.origin[2] {
                        area.local(pos).is_some_and(|p| clear(map, p))
                    } else {
                        within(area, pos) && !self.closed.contains(&pos)
                    }
            })
        })?;
        self.occupied.extend(shift(to));
        Some(to)
    }
}
