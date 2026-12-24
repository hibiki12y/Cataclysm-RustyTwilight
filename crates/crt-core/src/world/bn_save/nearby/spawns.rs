//! Before visiting a map, BN keeps concrete monster placements in each
//! submap. Once actors exist, only the ordinary native actor list is saved.
use super::super::monsters::{NativeMonster, RawMonster};
use super::limits::MAX_MONSTERS;
use super::{offset, valid_id, Abs, Budget, ImportLimit, Inventory, Nearby, Point, SIDE, SUB};
use crate::{random::Random, SpawnKind};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::collections::HashSet;

/// savegame_json.cpp writes an eight-element sequence in this order.
/// The legacy faction number is read but ignored by spawn_monsters_submap.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Marker {
    kind: String,
    count: u16,
    x: u16,
    y: u16,
    _faction: i32,
    mission: i32,
    friendly: bool,
    name: String,
}

/// A creature of BN's `stair_monsters`. It stands where the survivor
/// arrived and takes the nearest free square when the map is known.
#[derive(Debug, Clone)]
pub(super) struct Arrival {
    pub(super) kind: String,
    pub(super) hp: i32,
    pub(super) state: NativeMonster,
}

/// BN's `place_critter_around` for a creature of the stair queue.
const STAIR_REACH: u16 = 10;

/// The nearest square to `center` that is open, ring after ring and in
/// reading order, so that a save always loads the same way.
fn nearest(center: Point, open: impl Fn(Point) -> bool) -> Option<Point> {
    (0..=STAIR_REACH).find_map(|r| {
        let (x0, y0) = (center.x.saturating_sub(r), center.y.saturating_sub(r));
        (y0..=(center.y + r).min(SIDE - 1))
            .flat_map(|y| (x0..=(center.x + r).min(SIDE - 1)).map(move |x| Point { x, y }))
            .filter(|p| p.x.abs_diff(center.x).max(p.y.abs_diff(center.y)) == r)
            .find(|p| open(*p))
    })
}

impl Nearby {
    /// Squares that a new creature may not take: residents, creatures,
    /// the player and every vehicle part.
    pub(super) fn occupied_squares(&self, player: Abs) -> Result<HashSet<Point>> {
        let mut occupied: HashSet<Point> = self
            .actors
            .residents
            .iter()
            .map(|n| n.position)
            .chain(self.actors.monsters.iter().map(|m| m.0))
            .chain(self.local(player))
            .collect();
        for car in &self.fleet {
            let chassis = car.chassis(0);
            for part in &chassis.parts {
                occupied.insert(
                    chassis
                        .position(part.offset)
                        .context("invalid BN spawn vehicle")?,
                );
            }
        }
        Ok(occupied)
    }
}

impl Nearby {
    pub(super) fn queue_spawns(&mut self, at: Point, rows: Vec<Marker>) -> Result<()> {
        if self.actors.pending.len() + rows.len() > MAX_MONSTERS {
            return Err(Budget::new(ImportLimit::Monsters).exceeded().into());
        }
        for mut row in rows {
            let p = offset(at, row.x, row.y)?;
            ensure!(
                valid_id(&row.kind)
                    && (1..=4096).contains(&row.count)
                    && (row.mission == -1 || row.mission > 0)
                    && (row.name.is_empty() || valid_id(&row.name)),
                "invalid BN spawn point"
            );
            row.x = p.x;
            row.y = p.y;
            self.actors.pending.push(row);
        }
        Ok(())
    }

    /// Resolve saved actors, passengers and vehicle parts before trying a
    /// spawn point. A duplicate rolls a free square in the three-tile box.
    pub(super) fn place_queued_spawns(
        &mut self,
        player: Abs,
        inventory: &mut Inventory<'_>,
        monsters: &mut Budget,
    ) -> Result<()> {
        let mut rows = std::mem::take(&mut self.actors.pending);
        monsters.take(self.actors.monsters.len())?;
        if rows.is_empty() && self.actors.stairs.is_empty() {
            return Ok(());
        }
        // BN traverses submaps west to east, then north to south. Within
        // each 12×12 square keep the original order, including ties.
        rows.sort_by_key(|r| (r.y / SUB, r.x / SUB));
        let data = inventory.data;
        let map = self.map(data, true)?;
        let mut occupied = self.occupied_squares(player)?;
        let [ox, oy, z] = self.origin;
        let mut rng = Random(
            (u64::from(ox as u32) << 32 | u64::from(oy as u32))
                ^ u64::from(z as u32).rotate_left(17)
                ^ u64::from(inventory.turn),
        );
        for row in rows {
            let def = data
                .monster_definition(&row.kind)
                .with_context(|| format!("unknown BN spawn monster {}", row.kind))?;
            ensure!(
                def.hp > 0
                    && def.attack_cost > 0
                    && data.spawn_enabled(SpawnKind::Monster, &row.kind),
                "invalid BN spawn monster {}",
                row.kind
            );
            let center = Point { x: row.x, y: row.y };
            for _ in 0..row.count {
                let open = |p| {
                    !occupied.contains(&p)
                        && map.standing_cost(p).is_some()
                        && map.at(p).is_some_and(|c| def.allows_water_depth(c))
                };
                let Some(at) = choose(center, open, &mut rng) else {
                    inventory.warnings.insert(
                        "Some BN spawn points had no free tile within three squares.".into(),
                    );
                    break;
                };
                // Only a monster that gets a square counts.
                monsters.take(1)?;
                let mut state = RawMonster::default().read(
                    &row.kind,
                    at,
                    if row.friendly { -1 } else { 0 },
                    false,
                    inventory,
                )?;
                if row.name != "NONE" && !row.name.is_empty() {
                    state.name = Some(row.name.clone());
                }
                if row.mission > 0 {
                    state.mission =
                        Some((row.mission, [ox + i32::from(at.x), oy + i32::from(at.y), z]));
                }
                state.spawn_center = Some(center);
                occupied.insert(at);
                self.actors.monsters.push((at, row.kind.clone(), def.hp));
                self.actors.states.push(state);
            }
        }
        for arrival in std::mem::take(&mut self.actors.stairs) {
            let def = data
                .monster_definition(&arrival.kind)
                .context("unknown BN stair monster")?;
            let center = arrival.state.position;
            let open = |p: Point| {
                !occupied.contains(&p)
                    && map.standing_cost(p).is_some()
                    && map.at(p).is_some_and(|c| def.allows_water_depth(c))
                    && self
                        .saved_actor_position([ox + i32::from(p.x), oy + i32::from(p.y), z])
                        .is_some()
            };
            let Some(at) = nearest(center, open) else {
                inventory
                    .warnings
                    .insert("A monster on the stairs had no free tile within ten squares.".into());
                continue;
            };
            monsters.take(1)?;
            let mut state = arrival.state;
            state.position = at;
            occupied.insert(at);
            self.actors
                .monsters
                .push((at, arrival.kind, arrival.hp.try_into()?));
            self.actors.states.push(state);
        }
        Ok(())
    }
}

pub(in crate::world) fn choose(
    center: Point,
    open: impl Fn(Point) -> bool,
    rng: &mut Random,
) -> Option<Point> {
    if open(center) {
        return Some(center);
    }
    let mut chosen = None;
    let mut available = 0;
    for y in center.y.saturating_sub(3)..=(center.y + 3).min(SIDE - 1) {
        for x in center.x.saturating_sub(3)..=(center.x + 3).min(SIDE - 1) {
            let p = Point { x, y };
            if open(p) {
                available += 1;
                if rng.below(available) == 0 {
                    chosen = Some(p);
                }
            }
        }
    }
    chosen
}

impl super::BnSave {
    /// Physical BN actors have already rolled their own deadlines. Only
    /// an unmaterialized submap entry starts from the world clock here.
    pub(super) fn age_queued_spawns(&mut self, data: &crate::Catalog) -> Result<()> {
        let Some(clock) = self.native_evolution() else {
            return Ok(());
        };
        let named = self.in_wave(crate::world::gates::COMBAT_ATTACK_REGISTRY);
        for area in self
            .nearby
            .iter_mut()
            .chain(self.floors.iter_mut().flatten())
        {
            let [x, y, z] = area.origin;
            for ((at, kind, hp), actor) in
                area.actors.monsters.iter_mut().zip(&mut area.actors.states)
            {
                if actor.spawn_center.is_none() {
                    continue;
                }
                let def = data.monster_definition(kind).context("unknown BN spawn")?;
                let origin = [x + i32::from(at.x), y + i32::from(at.y), z];
                let state = actor.evolution.as_mut().context("missing BN spawn clock")?;
                let forms = clock.grow(data, def, state, 0, origin, false);
                if let Some(new) = forms.last() {
                    *hp = new.hp;
                    kind.clone_from(&new.id);
                    actor.apply_spawn_form(new, data, named);
                }
            }
        }
        Ok(())
    }
}
