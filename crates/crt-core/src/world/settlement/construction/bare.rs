//! A floor that no map describes, made when stairs or a ramp first reach it,
//! as BN generates the ground over and under every place. Over the ground
//! each square holds the roof of the square below or open air; under it the
//! floor is solid rock, BN `mapgen_rock`.
//!
//! The save keeps only the size of such a floor in its record; the tiles that
//! differ from open air or rock are ordinary edits.

use anyhow::{ensure, Context, Result};

use super::super::{index, overhead::Overhead, Site};
use super::World;
use crate::world::{gates, zones::Zone};
use crate::{overmap::Vertical, Cell, Map, Point, WorldSnapshot, MOVES_PER_TURN};

impl<'a> World<'a> {
    /// The id of the floor in `dir` that can be made, or why not. A floor
    /// that a map describes is not made: this floor has a stair to it.
    /// `site` ignores the square whose `post_terrain` was just placed.
    pub(super) fn floor_to_raise(&self, dir: Vertical, site: Option<Point>) -> Result<String> {
        let visit = match dir {
            Vertical::Up => "visit the floor above first",
            Vertical::Down => "visit the floor below first",
        };
        let map = self.map();
        let id = self
            .level_coord()
            .and_then(|c| c.neighbor(dir))
            .filter(|c| c.z != 0)
            .context(visit)?
            .zone_id();
        let described = (0..map.height())
            .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
            .any(|p| Some(p) != site && map.at(p).is_some_and(|c| dir.available(c)));
        ensure!(
            map.native.is_none()
                && map.floor_sections.is_empty()
                && !described
                && self.zone_map(&id).is_none()
                && self.settlement.is_some(),
            "{visit}"
        );
        ensure!(
            self.visited_zones().count() < WorldSnapshot::MAX_ZONES,
            "visited region limit reached"
        );
        Ok(id)
    }

    /// The untouched floor of `width` by `height` squares at height `z`.
    fn bare_map(&self, z: i8, width: u16, height: u16) -> Result<Map<'a>> {
        let id = if z > 0 { "t_open_air" } else { "t_rock" };
        let terrain = self
            .map
            .catalog()
            .terrain(id)
            .with_context(|| format!("unknown terrain {id}"))?;
        let cell = Cell {
            terrain,
            furniture: None,
        };
        let cells = vec![cell; usize::from(width) * usize::from(height)];
        let mut map = Map::from_cells(self.map.catalog(), width, height, cells);
        map.set_elevation(z);
        Ok(map)
    }

    /// The square of a floor to raise, before it exists.
    pub(super) fn raised_cell(&self, dir: Vertical, p: Point) -> Result<Cell<'a>> {
        let z = self.map.elevation() + if dir == Vertical::Up { 1 } else { -1 };
        let roof = (dir == Vertical::Up).then(|| self.roof_below(p)).flatten();
        match roof {
            Some(cell) => Ok(cell),
            None => self
                .bare_map(z, 1, 1)?
                .at(Point { x: 0, y: 0 })
                .context("bare square"),
        }
    }

    /// What the square of this floor carries, unless its roof fell.
    fn roof_below(&self, p: Point) -> Option<Cell<'a>> {
        let i = index(&self.map, p);
        let site = self
            .settlement
            .as_ref()
            .and_then(|s| s.zones.get(self.active_zone()));
        let id = match site.and_then(|s| s.overhead_at(i)) {
            Some(Overhead::Open) => return None,
            Some(Overhead::Roof(id)) => Some(id.as_str()),
            None => self.map.at(p)?.terrain.roof.as_deref(),
        }?;
        let terrain = self
            .map
            .catalog()
            .terrain(id)
            .filter(|t| t.id != "t_null")?;
        Some(Cell {
            terrain,
            furniture: None,
        })
    }

    /// Put the floor in `dir` among the visited ones, without a visit.
    /// `arrival` is the passable square where the stair or ramp lands.
    pub(in crate::world) fn raise_floor(
        &mut self,
        dir: Vertical,
        site: Option<Point>,
        arrival: Point,
    ) -> Result<String> {
        let id = self.floor_to_raise(dir, site)?;
        let z = self.map.elevation() + if dir == Vertical::Up { 1 } else { -1 };
        let (width, height) = (self.map.width(), self.map.height());
        let map = self.bare_map(z, width, height)?;
        let mut site = Site::scan(&map);
        site.set_bare(width, height);
        let limit = self.quantity_limit();
        let ground = self.items.register_ground(Default::default(), limit)?;
        let zone = Zone {
            map,
            player: arrival,
            ground,
            monsters: Vec::new(),
            unplaced: 0,
            charger: None,
            paused_at: self.elapsed_moves,
        };
        self.register_bare_lifecycle(&id);
        self.register_bare_traps(&id, &zone.map);
        self.register_bare_senses(&id);
        self.register_bare_environment(&id, &zone.map);
        self.register_bare_community(&id);
        self.register_bare_vehicles(&id);
        self.zones
            .parked
            .insert(id.clone(), std::sync::Arc::new(zone));
        self.settlement
            .as_mut()
            .context("no settlement")?
            .zones
            .insert(id.clone(), site);
        if dir == Vertical::Up {
            for y in 0..height {
                for x in 0..width {
                    let p = Point { x, y };
                    if let Some(roof) = self.roof_below(p) {
                        self.edit_floor(&id, p, roof)?;
                    }
                }
            }
        }
        Ok(id)
    }

    /// Whether the work made this floor, so that no map describes it.
    pub fn is_bare_floor(&self, zone: &str) -> bool {
        self.bare_size(zone).is_some()
    }

    /// The visited floor that the stair under the survivor leads to, on the
    /// very square where its counterpart stands.
    pub fn joined_stairs(&self, dir: Vertical) -> Option<String> {
        if !self.in_wave(gates::ITEMS_CONSTRUCTION_LEVELS_STAIRS) || self.map.native.is_some() {
            return None;
        }
        let p = self.player();
        if !dir.available(self.map.at(p)?) {
            return None;
        }
        let zone = self.floor_beside(self.active_zone(), dir)?;
        let there = self.zone_map(&zone)?.at(p)?;
        dir.opposite().available(there).then_some(zone)
    }

    /// Take a stair that [`World::joined_stairs`] found, at the BN cost of a
    /// flight. A refusal changes nothing.
    pub fn climb_joined_stairs(&mut self, dir: Vertical) -> Result<()> {
        let zone = self.joined_stairs(dir).context("no matching stairs")?;
        let cost = self.elapsed_cost(MOVES_PER_TURN);
        self.enter_zone_at(&zone, None, self.player())?;
        self.advance_travel(cost)
    }

    fn bare_size(&self, zone: &str) -> Option<(u16, u16)> {
        self.settlement.as_ref()?.zones.get(zone)?.bare()
    }

    /// The world that a restore starts a made floor from.
    pub(in crate::world) fn bare_floor_world(&self, zone: &str) -> Result<Option<World<'a>>> {
        let Some((width, height)) = self.bare_size(zone) else {
            return Ok(None);
        };
        ensure!(
            self.map.native.is_none()
                && (self.in_wave(gates::ITEMS_CONSTRUCTION_LEVELS_STAIRS)
                    || self.in_wave(gates::ITEMS_CONSTRUCTION_LEVELS_RAMPS)),
            "bare floor requires stair or ramp construction rules"
        );
        let z = crate::overmap::LevelCoord::from_zone_id(zone)
            .context("invalid made floor")?
            .z;
        ensure!(
            z != 0 && width > 0 && height > 0 && u32::from(width) * u32::from(height) <= 1 << 20,
            "invalid made floor"
        );
        let floor = self
            .map
            .catalog()
            .terrain("t_floor")
            .context("unknown terrain t_floor")?;
        let stand = Map::from_cells(
            self.map.catalog(),
            1,
            1,
            vec![Cell {
                terrain: floor,
                furniture: None,
            }],
        );
        let mut world = World::new(stand, Point { x: 0, y: 0 })?;
        world.map = self.bare_map(z, width, height)?;
        Ok(Some(world))
    }
}
