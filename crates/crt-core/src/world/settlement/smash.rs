//! Breaking terrain and furniture, whoever strikes it, and what comes down
//! afterwards. Every blow goes through [`World::smash`].
//!
//! Until rule wave 2 a tile without a result of its own could not break, and
//! nothing else moved. From that wave on such a tile leaves the roof of the
//! floor below or plain ground, and a tile that carried a roof takes its
//! surroundings along with the odds of BN `map::collapse_check`. The tiles
//! that changed are ordinary edits of their floor, so a save needs no more.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::{ensure, Context, Result};

use super::{index, point, World};
use crate::{
    overmap::{LevelCoord, Vertical},
    random::Random,
    world::{death::KillCredit, items::has_flag, senses::square, Monster},
    Bash, BodyPart, Cell, DamageType, DamageUnit, Definition, InjuryKind, Point, MOVES_PER_TURN,
};

/// The rule wave that lets a broken support bring down what it carried.
pub(super) const WAVE: u16 = 2;
/// BN `map::destroy` gives up when tiles keep turning into one another.
const LAYERS: usize = 26;

/// What hits a tile.
#[derive(Clone, Copy)]
enum Blow {
    /// Muscle or a body, against a resistance drawn for every blow.
    Force(u16),
    /// A blast, which only has to reach the lowest resistance.
    Pressure(u16),
}

/// One square of one visited floor.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Spot {
    zone: String,
    at: Point,
}

enum Victim {
    Survivor,
    Resident(u32),
    Monster(usize),
    Vehicle(Point),
}

/// Drawn while tiles fall and dealt when they have come to rest, because a
/// death can roll dice and break tiles of its own.
struct Hurt {
    zone: String,
    victim: Victim,
    damage: u16,
}

#[derive(Default)]
struct Wreck {
    broken: bool,
    hurts: Vec<Hurt>,
}

/// A square that no longer carries anything, while its neighbors are tested.
struct Gap {
    spot: Spot,
    above: Option<String>,
    squares: Vec<Point>,
    next: usize,
    /// One round of tests for each support lost here, the current one last.
    /// The value tells whether a wall above can follow.
    rounds: Vec<bool>,
}

/// Roll what remains of a broken tile before the tile itself changes.
fn debris<'b>(bash: &'b Bash, rolls: &mut Random) -> Vec<(&'b str, u16)> {
    bash.debris
        .iter()
        .filter_map(|d| {
            if rolls.below(100) >= u64::from(d.probability) {
                return None;
            }
            let count = d.min + rolls.below(1 + u64::from(d.max - d.min)) as u16;
            (count > 0).then_some((d.item.as_str(), count))
        })
        .collect()
}

fn supports(terrain: &Definition) -> bool {
    terrain.flags.contains("SUPPORTS_ROOF")
}

fn stairs(cell: Cell<'_>) -> bool {
    has_flag(cell, "GOES_UP") || has_flag(cell, "GOES_DOWN")
}

/// Tenths of the force with which a fall hits a creature of this size.
fn fall_scale(size_penalty: Option<i16>) -> u32 {
    match size_penalty {
        Some(30) => 2,
        Some(15) => 6,
        Some(-10) => 14,
        Some(-20) => 20,
        _ => 10,
    }
}

impl<'a> World<'a> {
    /// One strike spends time even when the strength roll fails. Debris
    /// placement and the permanent tile update commit together.
    pub fn bash_at(&mut self, p: Point) -> Result<bool> {
        self.work_square(p)?;
        let force = self.strength().saturating_add(
            self.weapon_instance()
                .and_then(|id| self.weapon_condition(id))
                .map_or(0, |w| w.bashing),
        );
        let success = self.bash_with_force(p, force)?;
        if self.hp == 0 {
            return Ok(success);
        }
        self.noise(p, 95, self.elapsed_moves);
        self.work(self.elapsed_cost(self.attack_cost()))?;
        Ok(success)
    }

    /// Hit a tile with the survivor's bashing rolls. A blow that cannot be
    /// resolved leaves the world and the rolls alone.
    pub(in crate::world) fn bash_with_force(&mut self, p: Point, force: u16) -> Result<bool> {
        let mut next = self.clone();
        let mut rolls = next.settlement.as_ref().context("no settlement")?.rolls;
        let wreck = next.smash(p, Blow::Force(force), &mut rolls)?;
        next.settlement.as_mut().expect("settlement").rolls = rolls;
        next.deal(wreck.hurts);
        *self = next;
        Ok(wreck.broken)
    }

    /// Pressure tests only solid cover, once per wave. Apply the minimum
    /// breaking force and scatter the debris with the rolls of the blast,
    /// without spending the survivor's bashing rolls.
    pub(in crate::world) fn breach_cover(&mut self, p: Point, pressure: u16, rolls: &mut Random) {
        let solid = |c: Cell<'_>| c.move_cost().is_none();
        if !self.map.resident(p).is_some_and(solid) {
            return;
        }
        // Cover that cannot break simply stands.
        if let Ok(wreck) = self.smash(p, Blow::Pressure(pressure), rolls) {
            self.deal(wreck.hurts);
        }
    }

    /// Break one tile of the active floor. The dice come in the order
    /// resistance, debris, collapse.
    fn smash(&mut self, p: Point, blow: Blow, rolls: &mut Random) -> Result<Wreck> {
        let pressure = matches!(blow, Blow::Pressure(_));
        let (cell, bash) = self.bash_result(p, pressure)?;
        let [low, high] = self.resistance(p, bash);
        let broken = match blow {
            Blow::Force(n) => n >= low + rolls.below(1 + u64::from(high - low)) as u16,
            Blow::Pressure(n) => n >= low,
        };
        if !broken {
            return Ok(Wreck::default());
        }
        let carried = self.map.at(p).is_some_and(|c| supports(c.terrain));
        let drops = debris(bash, rolls);
        let i = index(&self.map, p);
        self.site_mut().crops.remove(&i);
        self.edit_site(p, cell);
        if cell.terrain.cost > 0 {
            for (name, count) in drops {
                if self.map.catalog().item_kind(name).is_some() {
                    let placed = self.place_item_by_id(p, name, u32::from(count));
                    // A full stack is lost in a blast.
                    if !pressure {
                        placed?;
                    }
                }
            }
        }
        let mut hurts = Vec::new();
        if self.in_wave(WAVE) && carried && !supports(cell.terrain) {
            let zone = self.active_zone().to_owned();
            self.collapse(Spot { zone, at: p }, rolls, &mut hurts);
            self.refresh_senses();
        }
        Ok(Wreck { broken, hurts })
    }

    /// Resolve a data-defined transition before changing the map or rolling
    /// any dice. Before wave 2 only pressure turns a wall into bare floor.
    pub(in crate::world) fn bash_result(
        &self,
        p: Point,
        collapse: bool,
    ) -> Result<(Cell<'a>, &'a Bash)> {
        let mut cell = self.map.at(p).context("outside the map")?;
        if self.in_wave(WAVE) {
            return self.wreckage(self.active_zone(), p, cell, false);
        }
        let target = cell.furniture.unwrap_or(cell.terrain);
        let bash = target.site.bash.as_ref().context("nothing to bash")?;
        if cell.furniture.is_some() {
            cell.furniture = self.broken_furniture(bash)?;
        } else {
            let id = match bash.terrain.as_deref() {
                Some("t_null") if collapse && cell.terrain.flags.contains("WALL") => {
                    "t_rock_floor_no_roof"
                }
                Some("t_null") | None => anyhow::bail!("unsupported terrain collapse"),
                Some(id) => id,
            };
            cell.terrain = self
                .map
                .catalog()
                .terrain(id)
                .context("unknown bash result")?;
        }
        Ok((cell, bash))
    }

    fn broken_furniture(&self, bash: &Bash) -> Result<Option<&'a Definition>> {
        let data = self.map.catalog();
        bash.furniture
            .as_deref()
            .map(|id| data.furniture(id).context("missing debris furniture"))
            .transpose()
    }

    /// The next state of a tile that breaks. Furniture that cannot break does
    /// not shield the terrain. Only a collapse, not a blow, digs up a floor.
    fn wreckage(
        &self,
        zone: &str,
        p: Point,
        mut cell: Cell<'a>,
        collapse: bool,
    ) -> Result<(Cell<'a>, &'a Bash)> {
        if let Some(bash) = cell.furniture.and_then(|f| f.site.bash.as_ref()) {
            cell.furniture = self.broken_furniture(bash)?;
            return Ok((cell, bash));
        }
        let rule = cell.terrain.site.bash.as_ref();
        let bash = rule.context("nothing to bash")?;
        ensure!(collapse || !bash.below, "nothing to bash");
        cell.terrain = match bash.terrain.as_deref().filter(|&id| id != "t_null") {
            Some(id) => self
                .map
                .catalog()
                .terrain(id)
                .context("unknown bash result")?,
            None => {
                ensure!(!stairs(cell), "stairs hold");
                self.floor_over(zone, p)?
            }
        };
        Ok((cell, bash))
    }

    /// BN `map::get_roof` for the floor below. Solid ground is assumed below
    /// a floor nobody has visited, and another storey below an upper one.
    fn floor_over(&self, zone: &str, p: Point) -> Result<&'a Definition> {
        let z = self.level_of(zone);
        let below = self
            .floor_beside(zone, Vertical::Down)
            .and_then(|id| self.zone_map(&id)?.resident(p));
        let id = match below {
            _ if z <= -10 => "t_rock_floor",
            None if z > 0 => "t_flat_roof",
            None => "t_rock_floor_no_roof",
            Some(c) => match c.terrain.roof.as_deref() {
                None if z <= 0 => "t_rock_floor_no_roof",
                None | Some("t_null") => "t_dirt",
                Some("t_rock_floor") if z == 0 => "t_dirt",
                Some(id) => id,
            },
        };
        let data = self.map.catalog();
        data.terrain(id)
            .or_else(|| data.terrain("t_dirt"))
            .context("unknown bash result")
    }

    /// Lowest and highest force that can break this tile here. From wave 2 a
    /// door blocked by furniture and a floor on firm ground have their own.
    fn resistance(&self, p: Point, bash: &Bash) -> [u16; 2] {
        let mut range = [bash.min, bash.max];
        if self.in_wave(WAVE) {
            let blocked = crate::Direction::ALL.into_iter().any(|dir| {
                p.neighbor(dir)
                    .filter(|q| q.x == p.x || q.y == p.y)
                    .and_then(|q| self.map.at(q)?.furniture)
                    .is_some_and(|f| f.flags.contains("BLOCKSDOOR"))
            });
            let zone = self.active_zone();
            let firm = || {
                self.floor_beside(zone, Vertical::Down)
                    .and_then(|id| self.zone_map(&id)?.resident(p))
                    .map_or(true, |c| supports(c.terrain))
            };
            for (applies, rule) in [
                (blocked, bash.blocked),
                (bash.supported != [None; 2] && firm(), bash.supported),
            ] {
                if applies {
                    range = [0, 1].map(|i| rule[i].unwrap_or(range[i]));
                }
            }
            range.sort_unstable();
        }
        range
    }

    fn level_of(&self, zone: &str) -> i8 {
        let Some(map) = self.zone_map(zone) else {
            return 0;
        };
        LevelCoord::on_map(zone, map).map_or(map.elevation(), |c| c.z)
    }

    /// The visited floor whose squares lie exactly above or below this one.
    /// Joined buildings and the valley place their floors differently.
    fn floor_beside(&self, zone: &str, dir: Vertical) -> Option<String> {
        let map = self.zone_map(zone)?;
        let up = dir == Vertical::Up;
        let other = if let Some(native) = &map.native {
            let [x, y, z] = native.origin;
            let origin = [x, y, if up { z + 1 } else { z - 1 }];
            self.visited_zones()
                .find(|id| {
                    self.zone_map(id)
                        .and_then(|m| m.native.as_ref())
                        .is_some_and(|n| n.origin == origin)
                })?
                .to_owned()
        } else {
            LevelCoord::from_zone_id(zone)?.neighbor(dir)?.zone_id()
        };
        let next = self.zone_map(&other)?;
        let aligned = next.width() == map.width()
            && next.height() == map.height()
            && next.native.is_some() == map.native.is_some()
            && next.floor_sections.is_empty()
            && map.floor_sections.is_empty()
            && self
                .settlement
                .as_ref()
                .is_some_and(|s| s.zones.contains_key(&other));
        aligned.then_some(other)
    }

    fn cell_at(&self, spot: &Spot) -> Option<Cell<'a>> {
        self.zone_map(&spot.zone)?.resident(spot.at)
    }

    /// The tile over a square. The roof of the square itself stands for a
    /// floor that has not been visited.
    fn tile_over(&self, zone: &str, above: Option<&str>, p: Point) -> Option<&'a Definition> {
        if let Some(cell) = above.and_then(|id| self.zone_map(id)?.resident(p)) {
            return Some(cell.terrain);
        }
        let map = self.zone_map(zone)?;
        let roof = map.at(p)?.terrain.roof.as_deref();
        map.overhead_at(p)
            .map(|c| c.terrain)
            .or_else(|| self.map.catalog().terrain(roof?))
    }

    /// BN `map::collapse_check` for the tile above a square: it stays with
    /// one chance less than one in this number, and always falls up to one.
    fn hold(&self, zone: &str, above: Option<&str>, p: Point) -> i64 {
        let Some(map) = self.zone_map(zone) else {
            return 0;
        };
        let mut hold = -5;
        if let Some(under) = map.at(p).map(|c| c.terrain).filter(|t| supports(t)) {
            hold += if under.flags.contains("WALL") { 29 } else { 11 };
        }
        let Some(tile) = self.tile_over(zone, above, p) else {
            return hold * 17 / 10;
        };
        let (falls, carries) = (tile.flags.contains("COLLAPSES"), supports(tile));
        for q in square(map, p, 1).filter(|&q| q != p) {
            let Some(side) = self.tile_over(zone, above, q) else {
                continue;
            };
            let loose = side.flags.contains("COLLAPSES");
            hold += match (falls, carries) {
                (true, _) if loose => 1,
                (true, _) if supports(side) => 2,
                (false, true) if supports(side) && side.flags.contains("WALL") => 4,
                (false, true) if supports(side) && !loose => 3,
                _ => 0,
            };
        }
        hold * 17 / 10
    }

    /// BN `map::collapse_at` for a support that has just been broken. A list
    /// of open squares replaces its recursion, which could get very deep.
    fn collapse(&mut self, first: Spot, rolls: &mut Random, hurts: &mut Vec<Hurt>) {
        let mut fallen = HashSet::from([first.clone()]);
        let mut gaps = vec![self.gap(first, vec![true])];
        while let Some(gap) = gaps.last_mut() {
            let Some(&t) = gap.squares.get(gap.next) else {
                gap.next = 0;
                gap.rounds.pop();
                let spot = gap.spot.clone();
                if gap.rounds.is_empty() {
                    gaps.pop();
                }
                self.open_above(&spot, rolls, hurts);
                continue;
            };
            gap.next += 1;
            let Gap { spot, above, .. } = &*gap;
            let odds = self.hold(&spot.zone, above.as_deref(), t);
            if odds > 1 && rolls.below(odds as u64) != 0 {
                continue;
            }
            let next = if t == spot.at {
                // A wall that stood on the broken one follows it down.
                let wall = gap.rounds.last() == Some(&true);
                above.clone().filter(|_| wall).map(|zone| (zone, "WALL"))
            } else {
                Some((spot.zone.clone(), "COLLAPSES"))
            };
            let Some((zone, flag)) = next else { continue };
            let next = Spot { zone, at: t };
            let falls = self.cell_at(&next).is_some_and(|c| {
                c.terrain.flags.contains(flag) && (t == spot.at || supports(c.terrain))
            });
            if falls && fallen.insert(next.clone()) {
                gaps.extend(self.cave_in(next, rolls, hurts));
            }
        }
    }

    fn gap(&self, spot: Spot, rounds: Vec<bool>) -> Gap {
        let map = self.zone_map(&spot.zone).expect("visited floor");
        Gap {
            above: self.floor_beside(&spot.zone, Vertical::Up),
            squares: square(map, spot.at, 1).collect(),
            next: 0,
            rounds,
            spot,
        }
    }

    /// Break a tile down to rubble. It opens a gap if it carried something.
    /// BN tests the neighbors once for the tile that breaks and once for the
    /// place, so both rounds count.
    fn cave_in(&mut self, spot: Spot, rolls: &mut Random, hurts: &mut Vec<Hurt>) -> Option<Gap> {
        let before = self.cell_at(&spot)?.terrain;
        let lost = self.raze(&spot, rolls);
        self.crush(&spot, rolls, hurts);
        self.cover_with_rubble(&spot);
        let after = self.cell_at(&spot)?.terrain;
        let mut rounds = Vec::new();
        if supports(before) && !supports(after) {
            rounds.push(before.flags.contains("WALL"));
        }
        rounds.extend(vec![true; lost]);
        (!rounds.is_empty()).then(|| self.gap(spot, rounds))
    }

    /// BN `map::destroy`. Return how often the tile stopped carrying a roof.
    fn raze(&mut self, spot: &Spot, rolls: &mut Random) -> usize {
        let solid = self.cell_at(spot).is_some_and(|c| c.move_cost().is_none());
        let mut lost = 0;
        for _ in 0..LAYERS {
            let Some(cell) = self.cell_at(spot) else {
                break;
            };
            let Ok((next, bash)) = self.wreckage(&spot.zone, spot.at, cell, true) else {
                break;
            };
            let id = |c: Cell<'_>| (c.terrain.id.clone(), c.furniture.map(|f| f.id.clone()));
            if id(next) == id(cell) {
                break;
            }
            lost += usize::from(supports(cell.terrain) && !supports(next.terrain));
            let drops = debris(bash, rolls);
            self.clear_away(spot, next);
            if next.terrain.cost > 0 {
                for (name, count) in drops {
                    self.scatter(spot, name, count);
                }
            }
            if solid && next.move_cost().is_some() {
                break;
            }
        }
        lost
    }

    fn cover_with_rubble(&mut self, spot: &Spot) {
        let Some(mut cell) = self.cell_at(spot) else {
            return;
        };
        cell.furniture = None;
        if cell.move_cost().is_none() {
            let Ok(floor) = self.floor_over(&spot.zone, spot.at) else {
                return;
            };
            cell.terrain = floor;
        }
        cell.furniture = self.map.catalog().furniture("f_rubble");
        self.clear_away(spot, cell);
    }

    /// Debris that finds no room is lost under the rubble.
    fn scatter(&mut self, spot: &Spot, name: &str, count: u16) {
        let Some(kind) = self.map.catalog().item_kind(name) else {
            return;
        };
        if spot.zone == self.active_zone() && spot.at != self.player {
            let _ = self.place_item(spot.at, kind, count);
        } else {
            self.place_remains(&spot.zone, spot.at, kind, count, 0);
        }
    }

    fn clear_away(&mut self, spot: &Spot, cell: Cell<'a>) {
        self.edit_floor(&spot.zone, spot.at, cell)
            .expect("visited floor");
        let i = index(&self.map, spot.at);
        let sites = &mut self.settlement.as_mut().expect("settlement").zones;
        let site = sites.get_mut(&spot.zone).expect("visited floor");
        site.crops.remove(&i);
    }

    /// BN `map::crush`. Draw only for those who are there.
    fn crush(&mut self, spot: &Spot, rolls: &mut Random, hurts: &mut Vec<Hurt>) {
        let active = spot.zone == self.active_zone();
        let mut hurt = |victim, damage| {
            hurts.push(Hurt {
                zone: spot.zone.clone(),
                victim,
                damage,
            });
        };
        if active && spot.at == self.player {
            if !self.inside_vehicle() {
                hurt(Victim::Survivor, rolls.below(41) as u16);
            }
        } else if let Some(n) = self.npc_in_zone(&spot.zone, spot.at) {
            hurt(Victim::Resident(n.id), rolls.below(41) as u16);
        }
        if let Some(m) = self
            .actors(&spot.zone)
            .iter()
            .find(|m| m.position == spot.at)
        {
            let armor = self
                .monster_defenses(m)
                .map_or(0, |d| d.resistance(DamageType::Bash));
            let damage = (rolls.below(26) as u32).saturating_sub(armor);
            hurt(Victim::Monster(m.spawn_index), damage as u16);
        }
        if active && self.vehicle_at(spot.at).is_some() {
            hurt(Victim::Vehicle(spot.at), 100 + rolls.below(901) as u16);
        }
    }

    fn actors(&self, zone: &str) -> &[Monster<'a>] {
        if zone == self.active_zone() {
            &self.zombies
        } else {
            self.zones.parked.get(zone).map_or(&[], |z| &z.monsters)
        }
    }

    /// Nothing is left to carry the tile above, so what lay on it falls.
    /// The surface itself stays: the floor under a street is not modelled as
    /// a ledge.
    fn open_above(&mut self, lower: &Spot, rolls: &mut Random, hurts: &mut Vec<Hurt>) {
        let Some(zone) = self.floor_beside(&lower.zone, Vertical::Up) else {
            return;
        };
        let upper = Spot { zone, at: lower.at };
        let air = self.map.catalog().terrain("t_open_air");
        let (Some(cell), Some(air)) = (self.cell_at(&upper), air) else {
            return;
        };
        let open = cell.terrain.flags.contains("NO_FLOOR") && cell.furniture.is_none();
        if open || self.level_of(&upper.zone) == 0 || self.held(&upper, lower) {
            return;
        }
        let falling = self
            .actors(&upper.zone)
            .iter()
            .position(|m| m.position == upper.at);
        if let Some(i) = falling {
            hurts.extend(self.drop_monster(i, &upper, lower, rolls));
        }
        self.clear_away(
            &upper,
            Cell {
                terrain: air,
                furniture: None,
            },
        );
        self.drop_ground((&upper.zone, upper.at), (&lower.zone, lower.at));
    }

    /// Whether something keeps its floor: a stairway, the survivor or the
    /// place where the survivor left, people, their camp and vehicles, and
    /// creatures that cannot land below. The tile opens once they are gone.
    fn held(&self, upper: &Spot, lower: &Spot) -> bool {
        let (zone, at) = (upper.zone.as_str(), upper.at);
        let parked = self.zones.parked.get(zone);
        self.cell_at(upper).is_some_and(stairs)
            || parked.map_or(self.player, |z| z.player) == at
            || self.npc_in_zone(zone, at).is_some()
            || self.vehicle_in_zone(zone, at).is_some()
            || self.camps().any(|c| c.zone == zone && c.position == at)
            || self
                .actors(zone)
                .iter()
                .any(|m| m.position == at && !(parked.is_some() && self.can_drop(m, zone, lower)))
    }

    /// A creature that falls moves to the other map like one on the stairs.
    /// Mission creatures and those about to follow the survivor stay.
    fn can_drop(&self, m: &Monster<'_>, zone: &str, lower: &Spot) -> bool {
        self.advanced_tactics_enabled()
            && self.lifecycle.is_some()
            && !self.has_pursuits()
            && m.summon.is_none()
            && m.mission_pet.is_none()
            && !["FLIES", "IMMOBILE", "STATIONARY"]
                .into_iter()
                .any(|flag| m.has_monster_flag(flag))
            && self.zone_map(zone).is_some_and(|z| z.assignment.is_none())
            && self.can_enter_passage(&lower.zone, lower.at, m)
    }

    /// BN `monster::impact` after one storey.
    fn drop_monster(
        &mut self,
        i: usize,
        upper: &Spot,
        lower: &Spot,
        rolls: &mut Random,
    ) -> Option<Hurt> {
        let parked = self.zones.parked.get_mut(&upper.zone)?;
        let mut actor = Arc::make_mut(parked).monsters.remove(i);
        let defense = self.monster_defenses(&actor);
        let armor = defense
            .as_ref()
            .map_or(0, |d| d.resistance(DamageType::Bash));
        let scale = fall_scale(defense.as_ref().map(|d| d.size_penalty));
        let turns = rolls.below(u64::from(3 * scale / 10 + 2));
        self.lifecycle
            .as_mut()?
            .migrate(&upper.zone, &lower.zone, &mut actor);
        actor.position = lower.at;
        actor.credit = 0;
        let down = &mut actor.timers.down_until;
        *down = (*down).max(self.elapsed_moves + turns * u64::from(MOVES_PER_TURN));
        let slot = actor.spawn_index;
        let floor = if lower.zone == self.active_zone() {
            &mut self.zombies
        } else {
            &mut Arc::make_mut(self.zones.parked.get_mut(&lower.zone)?).monsters
        };
        floor.insert(floor.partition_point(|m| m.spawn_index < slot), actor);
        Some(Hurt {
            zone: lower.zone.clone(),
            victim: Victim::Monster(slot),
            damage: (6 * scale).saturating_sub(armor / 2) as u16,
        })
    }

    fn deal(&mut self, hurts: Vec<Hurt>) {
        for Hurt {
            zone,
            victim,
            damage,
        } in hurts
        {
            if damage == 0 {
                continue;
            }
            match victim {
                Victim::Survivor => self.bury_survivor(damage),
                Victim::Resident(id) => {
                    if self.npcs().any(|n| n.id == id && n.alive()) {
                        self.hurt_npc(id, damage);
                    }
                }
                Victim::Vehicle(at) => {
                    self.gate_impact(at, damage);
                }
                Victim::Monster(slot) if zone == self.active_zone() => {
                    if let Some(i) = self.monster_index(slot) {
                        self.apply_monster_hit(i, u32::from(damage), KillCredit::Other);
                    }
                }
                // Deaths need the floor the survivor is on. Elsewhere the
                // creature keeps its last point of health.
                Victim::Monster(slot) => {
                    let parked = self.zones.parked.get_mut(&zone);
                    let actors = parked.map(|z| &mut Arc::make_mut(z).monsters);
                    if let Some(m) = actors.into_iter().flatten().find(|m| m.spawn_index == slot) {
                        m.hp = m.hp.saturating_sub(damage).max(1);
                    }
                }
            }
        }
    }

    /// Head and torso take most of a falling roof.
    fn bury_survivor(&mut self, damage: u16) {
        use BodyPart::*;
        for (part, percent) in [
            (Head, 25),
            (Torso, 45),
            (LegL, 10),
            (LegR, 10),
            (ArmL, 5),
            (ArmR, 5),
        ] {
            let mut unit = DamageUnit {
                kind: DamageType::Bash,
                amount: damage * percent / 100,
                penetration: 0,
            };
            if self.hp == 0 || unit.amount == 0 {
                continue;
            }
            if self.combat_enabled() {
                self.protect(part, &mut unit, None, 100);
            }
            self.receive_damage(part, unit.amount, InjuryKind::Bash);
        }
    }

    /// A floor that is visited later, or that somebody has left since, still
    /// has the tiles over broken supports. Open those nobody worked on, and
    /// tell whether there were any.
    pub(super) fn settle_floor(&mut self) -> bool {
        if !self.in_wave(WAVE) {
            return false;
        }
        let upper = self.active_zone().to_owned();
        if self.level_of(&upper) == 0 {
            return false;
        }
        let Some(zone) = self.floor_beside(&upper, Vertical::Down) else {
            return false;
        };
        let sites = &self.settlement.as_ref().expect("settlement").zones;
        let (Some(below), Some(here)) = (sites.get(&zone), sites.get(&upper)) else {
            return false;
        };
        let data = self.map.catalog();
        let gone: Vec<_> = below
            .changes
            .iter()
            .filter(|(i, edit)| !here.changes.contains_key(i) && edit.lost_support(data))
            .map(|(&i, _)| point(&self.map, i))
            .collect();
        let known = here.changes.len();
        // Creatures on the survivor's own floor hold their tiles, so nothing
        // here is hurt or rolls dice.
        let mut rolls = self.settlement.as_ref().expect("settlement").rolls;
        for at in gone {
            let zone = zone.clone();
            self.open_above(&Spot { zone, at }, &mut rolls, &mut Vec::new());
        }
        self.site_mut().changes.len() != known
    }
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::OnceLock};

    use super::*;
    use crate::{map::NativeFloor, Calendar, Catalog, Map, Wave};

    const TARGET: Point = Point { x: 2, y: 1 };

    fn checkout() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    fn yard(target: &str, wave: Wave) -> World<'static> {
        let data = checkout();
        let tile = |id: &str| Cell {
            terrain: data.terrain(id).unwrap(),
            furniture: None,
        };
        let mut cells = vec![tile("t_dirt"); 12 * 12];
        cells[12 + 2] = tile(target);
        let map = Map::from_cells(data, 12, 12, cells);
        let mut w = World::new(map, Point { x: 5, y: 5 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w
    }

    fn found(w: &World<'_>) -> String {
        w.map.at(TARGET).unwrap().terrain.id.clone()
    }

    /// Every wall of BN whose result is `t_null` leaves ground under a body
    /// as well as under a blast, and both ways end on the same tile. Before
    /// wave 2 only the blast could do it, and it still can.
    #[test]
    fn walls_without_a_result_leave_ground_for_every_caller() {
        let old = Wave::of_release("0.208.0").unwrap();
        let mut walls = 0;
        for terrain in checkout().terrains() {
            let Some(bash) = &terrain.site.bash else {
                continue;
            };
            let wall = terrain.flags.contains("WALL") && terrain.cost == 0;
            if !wall || bash.terrain.as_deref() != Some("t_null") {
                continue;
            }
            walls += 1;
            for wave in [old, Wave::CURRENT] {
                let mut hit = yard(&terrain.id, wave);
                let result = hit.bash_with_force(TARGET, u16::MAX);
                assert_eq!(result.is_ok(), wave == Wave::CURRENT, "{}", terrain.id);
                let mut blast = yard(&terrain.id, wave);
                blast.breach_cover(TARGET, u16::MAX, &mut Random(7));
                assert_eq!(found(&blast), "t_rock_floor_no_roof", "{}", terrain.id);
                if wave == Wave::CURRENT {
                    assert_eq!(found(&hit), found(&blast));
                }
            }
        }
        assert!(walls > 20, "{walls}");
    }

    /// The ground left by a wall depends on the floor below: nothing under
    /// the deepest one, the roof the lower tile brings along, or dirt.
    #[test]
    fn a_broken_wall_shows_the_roof_of_the_floor_below() {
        for (z, below, expected) in [
            (-10, None, "t_rock_floor"),
            (0, None, "t_rock_floor_no_roof"),
            (3, None, "t_flat_roof"),
            (1, Some("t_wall"), "t_flat_roof"),
            (1, Some("t_dirt"), "t_dirt"),
            (-3, Some("t_dirt"), "t_rock_floor_no_roof"),
        ] {
            let mut w = yard("t_brick_wall", Wave::CURRENT);
            let origin = [0, 0, z];
            w.map.native = Some(Arc::new(native(origin)));
            w.map.set_elevation(z as i8);
            if let Some(id) = below {
                let mut lower = yard(id, Wave::CURRENT).map;
                lower.native = Some(Arc::new(native([0, 0, z - 1])));
                lower.set_elevation(z as i8 - 1);
                let home = World::new(lower, Point { x: 5, y: 5 }).unwrap();
                w.enter_zone("cellar", Some(home)).unwrap();
                w.enter_zone("valley", None).unwrap();
            }
            assert!(w.bash_with_force(TARGET, u16::MAX).unwrap());
            assert_eq!(found(&w), expected, "{z} {below:?}");
        }
    }

    fn native(origin: [i32; 3]) -> NativeFloor {
        NativeFloor {
            origin,
            saved: 1,
            connections: [0; 6],
            offsets: Default::default(),
            sky: [((0, 0), [0; 12])].into(),
        }
    }

    /// An imported map remembers which squares had a ceiling. Breaking a
    /// support opens its square, loading the change opens it again, and
    /// building a wall there restores what the import said.
    #[test]
    fn an_imported_ceiling_opens_with_its_support() {
        let mut w = yard("t_wall", Wave::CURRENT);
        w.map.native = Some(Arc::new(native([0, 0, 0])));
        let mut fresh = w.map.clone();
        let wall = w.map.at(TARGET).unwrap();
        assert!(!w.map.admits_daylight(TARGET));
        assert!(w.bash_with_force(TARGET, u16::MAX).unwrap());
        assert!(w.map.admits_daylight(TARGET));
        w.restore_site("valley", &mut fresh, 0).unwrap();
        assert!(fresh.admits_daylight(TARGET));
        assert!(!fresh.admits_daylight(Point { x: 3, y: 1 }));
        w.edit_site(TARGET, wall);
        assert!(!w.map.admits_daylight(TARGET));
    }
}
