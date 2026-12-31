pub(crate) mod conditions;
pub(crate) mod radiation;
mod route;
pub(crate) mod sites;
mod snapshot;

pub(crate) use snapshot::MapDelta;

pub(crate) use route::Deck;
pub use route::Route;

use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

use crate::{annotations::Annotations, Catalog, Definition, Direction, FieldKind, Point};

/// One BN mapgen field before weather, elapsed time and overlapping clouds are applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct FieldPlacement {
    pub position: Point,
    pub kind: FieldKind,
    pub intensity: u8,
    /// Time already elapsed when the map was generated, in BN turns (seconds).
    pub age: u32,
}

impl FieldPlacement {
    pub(crate) fn offset(mut self, origin: Point) -> Self {
        self.position.x += origin.x;
        self.position.y += origin.y;
        self
    }
}

/// A removable mapgen or BN submap trap. Terrain traps come from the live cell.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct TrapPlacement<'a> {
    pub position: Point,
    pub id: &'a str,
}

impl TrapPlacement<'_> {
    pub(crate) fn offset(mut self, origin: Point) -> Self {
        self.position.x += origin.x;
        self.position.y += origin.y;
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Cell<'a> {
    pub terrain: &'a Definition,
    pub furniture: Option<&'a Definition>,
}

impl Cell<'_> {
    /// Equivalent to map::move_cost_ter_furn. None means impassable.
    pub fn move_cost(self) -> Option<u16> {
        let base = u16::try_from(self.terrain.cost).ok()?;
        let extra = u16::try_from(self.furniture.map_or(0, |f| f.cost)).ok()?;
        (base != 0).then_some(base + extra)
    }

    /// avatar_action::move exempts closed safes from opening on a bump.
    /// An unlocked safe can still be opened explicitly with the open command.
    pub(crate) fn can_bump_open(self) -> bool {
        !self.furniture.is_some_and(|f| f.id == "f_safe_c")
    }

    /// An opaque fixture can give a view of the next area without a walkable exit.
    pub(crate) fn has_peek_opening(self) -> bool {
        matches!(
            self.furniture
                .unwrap_or(self.terrain)
                .site
                .examine
                .as_deref(),
            Some("door_peephole" | "curtains")
        )
    }

    pub fn transparent(self) -> bool {
        use crate::catalog::flags::TileFlags;
        self.terrain.flag_bits.has(TileFlags::TRANSPARENT)
            && self
                .furniture
                .map_or(true, |f| f.flag_bits.has(TileFlags::TRANSPARENT))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Distance {
    /// BN's default CIRCLEDIST option.
    #[default]
    Circular,
    Square,
}

impl Distance {
    /// BN `rl_dist`. Circular distances round, so a circle has no steps
    /// where the root is cut to a whole square.
    pub(crate) fn between(self, a: Point, b: Point) -> u16 {
        self.length(a.x.abs_diff(b.x), a.y.abs_diff(b.y))
    }

    /// The same for the two sides of an offset.
    pub(crate) fn length(self, dx: u16, dy: u16) -> u16 {
        match self {
            Self::Square => dx.max(dy),
            Self::Circular => {
                let (x, y) = (f64::from(dx), f64::from(dy));
                ((x * x + y * y).sqrt() + 0.5) as u16
            }
        }
    }

    pub(crate) fn cost(self, start: u16, end: u16, diagonal: bool) -> u32 {
        // map::combined_movecost multiplies before dividing, including on odd sums.
        let factor = if diagonal && self == Self::Circular {
            71
        } else {
            50
        };
        (u32::from(start) + u32::from(end)) * factor / 2
    }
}

/// The original stair pair and local temperature offset are regenerated,
/// including on a floor whose furnishings or doors have since changed.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(crate) struct LabFloor {
    pub(crate) up: Option<Point>,
    pub(crate) down: Option<Point>,
    pub(crate) offset_f: i8,
}

/// Native map-square origin and sparse 12×12 submap Fahrenheit offsets.
#[derive(Clone, Debug)]
pub(crate) struct NativeFloor {
    pub(crate) origin: [i32; 3],
    /// Presence of each of the 10×10 original submaps, independent of later digging.
    pub(crate) saved: u128,
    /// Original paired stair and edge masks, in the order used by the importer.
    pub(crate) connections: [u128; 6],
    pub(crate) offsets: std::collections::BTreeMap<(u16, u16), i16>,
    /// Saved ceiling exposure, one 12-bit row per submap row.
    pub(crate) sky: std::collections::BTreeMap<(u16, u16), [u16; 12]>,
    /// The squares with nothing above them, where [`Self::sky`] cannot tell
    /// it: that mask closes over a roof of two squares. Older imports have none.
    pub(crate) bare: std::collections::BTreeMap<(u16, u16), [u16; 12]>,
    /// Constructions that BN had begun, by rows and then columns. Behind an
    /// own `Arc`, because each roof change copies the floor.
    pub(crate) sites: std::sync::Arc<Vec<(Point, sites::SavedSite)>>,
}

/// Regenerated from an update_mapgen id. Only the resulting terrain
/// changes and spent pressure pads are written to a save.
#[derive(Clone, Debug)]
pub(crate) struct LabShift<'a> {
    pub trap: String,
    pub changes: Vec<(Point, Cell<'a>)>,
}

#[derive(Clone, Debug)]
pub struct Map<'a> {
    catalog: &'a Catalog,
    width: u16,
    height: u16,
    pub(crate) radiation: radiation::Radiation,
    pub(crate) initial_fields: Vec<FieldPlacement>,
    /// Cosmetic BN fd_blood marks carried by the seeded encounter layout.
    blood: std::collections::BTreeMap<(u16, u16), u8>,
    pub(crate) initial_traps: Vec<TrapPlacement<'a>>,
    /// Text, terminals and fuel from mapgen. Neither saved nor part of the map's checksum.
    pub(crate) annotations: Annotations,
    pub(crate) conditions: Option<std::sync::Arc<conditions::Conditions>>,
    // A standalone map or a scenario projected onto the valley. Connected
    // buildings keep all sections on the corresponding Building floor.
    pub(crate) section: Option<crate::overmap::SiteSection>,
    pub(crate) section_seed: Option<u64>,
    pub(crate) supply_drop: bool,
    pub(crate) territory: Option<(String, Point, Point)>,
    /// Ground that finished missions gave to a faction. The saved missions
    /// are its only record, see `world/community/land.rs`.
    pub(crate) claims: Vec<(String, Point, Point)>,
    pub(crate) shift: Option<std::sync::Arc<LabShift<'a>>>,
    pub(crate) assignment: Option<std::sync::Arc<crate::community::FieldSite>>,
    // Regenerated with each building floor. Quest evidence is checked against
    // this layout rather than trusting the destination written in a save.
    pub(crate) floor_sections: std::sync::Arc<[crate::overmap::SiteSection]>,
    cells: Arc<Vec<Cell<'a>>>,
    passages: route::PassageCache,
    /// Non-walkable structures placed above a playable floor in open air.
    pub(crate) overhead: std::collections::BTreeMap<(u16, u16), Cell<'a>>,
    elevation: i8,
    pub(crate) native: Option<std::sync::Arc<NativeFloor>>,
    pub(crate) lab: Option<LabFloor>,
    // Only changed cells need their initial value for the map fingerprint.
    originals: std::collections::BTreeMap<usize, Cell<'a>>,
    /// Squares of a generated map whose ceiling was broken or taken away.
    daylit: std::collections::BTreeSet<(u16, u16)>,
    /// Tiles as they were before the first terrain spell still in force.
    altered: std::collections::BTreeMap<usize, Cell<'a>>,
    /// Monotonic counter bumped whenever cells or passages mutate. Transient (not serialized).
    topology_epoch: u64,
    /// See [`Map::stamp`]. Transient too.
    stamp: u64,
}

fn next_stamp() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl<'a> Map<'a> {
    #[cfg(feature = "lua")]
    pub(crate) fn replace_generated(&mut self, point: Point, cell: Cell<'a>) {
        if let Some(index) = self.index(point) {
            Arc::make_mut(&mut self.cells)[index] = cell;
            self.sync_passage(index);
        }
    }

    pub(crate) fn from_cells(
        catalog: &'a Catalog,
        width: u16,
        height: u16,
        cells: Vec<Cell<'a>>,
    ) -> Self {
        assert_eq!(cells.len(), usize::from(width) * usize::from(height));
        let passages = route::PassageCache::new(catalog, &cells, 0);
        Self {
            catalog,
            radiation: Default::default(),
            initial_fields: Vec::new(),
            blood: Default::default(),
            initial_traps: Vec::new(),
            annotations: Default::default(),
            conditions: None,
            section: None,
            section_seed: None,
            supply_drop: false,
            territory: None,
            claims: Vec::new(),
            shift: None,
            assignment: None,
            floor_sections: Vec::new().into(),
            overhead: Default::default(),
            width,
            height,
            cells: Arc::new(cells),
            passages,
            elevation: 0,
            native: None,
            lab: None,
            originals: Default::default(),
            daylit: Default::default(),
            altered: Default::default(),
            topology_epoch: 0,
            stamp: next_stamp(),
        }
    }

    pub(crate) fn topology_epoch(&self) -> u64 {
        self.topology_epoch
    }

    /// Two maps with the same stamp have the same tiles, ceilings and level. Clones
    /// keep it until one of them changes. It only names what is cached, so it
    /// must not reach a rule or a save.
    pub(crate) fn stamp(&self) -> u64 {
        self.stamp
    }

    /// Tiles, ceilings or the level changed.
    pub(crate) fn touch(&mut self) {
        self.topology_epoch = self.topology_epoch.wrapping_add(1);
        self.stamp = next_stamp();
    }

    /// Put a hand-drawn floor one level under the ground, where it is dark.
    pub fn bury(&mut self) {
        self.set_elevation(-1);
    }

    /// A single-floor preview uses raw BN movement costs. On an actual
    /// upper level, air is transparent but cannot support a standing actor.
    pub(crate) fn set_elevation(&mut self, z: i8) {
        let before = std::mem::replace(&mut self.elevation, z);
        if (before == 0) != (z == 0) {
            self.rebuild_passages();
        } else if before != z {
            self.touch();
        }
    }

    /// Native imports retain signed map-square coordinates across zone swaps.
    pub fn absolute_position(&self, point: Point) -> Option<[i32; 3]> {
        self.at(point)?;
        let [x, y, z] = self.native.as_ref()?.origin;
        Some([
            x.checked_add(i32::from(point.x))?,
            y.checked_add(i32::from(point.y))?,
            z,
        ])
    }

    /// The ground that belongs to a faction from the start.
    pub(crate) fn territory(&self) -> Option<(String, Point, Point)> {
        self.territory.clone()
    }

    /// The faction that holds a square. A finished mission replaces the
    /// owner from the update that prepared the destination.
    pub fn faction_owner(&self, at: Point) -> Option<&str> {
        self.claims
            .iter()
            .rev()
            .chain(&self.territory)
            .find(|(_, a, b)| {
                (a.x.min(b.x)..=a.x.max(b.x)).contains(&at.x)
                    && (a.y.min(b.y)..=a.y.max(b.y)).contains(&at.y)
            })
            .map(|(id, _, _)| id.as_str())
    }

    pub fn elevation(&self) -> i8 {
        self.elevation
    }

    /// Monotonic counter incremented whenever cached tile passability changes.
    pub fn passages_revision(&self) -> u64 {
        self.passages.revision()
    }

    /// The original z+1 tile, including a canopy that cannot support an actor.
    pub fn overhead_at(&self, p: Point) -> Option<Cell<'a>> {
        self.overhead.get(&(p.x, p.y)).copied()
    }

    /// Imported ceilings already include BN's 3×3 check on the floor above.
    /// A submap without a saved ceiling still uses the terrain around the actor.
    pub(crate) fn saved_outside(&self, p: Point) -> Option<bool> {
        let rows = self.native.as_ref()?.sky.get(&(p.x / 12, p.y / 12))?;
        Some(rows[usize::from(p.y % 12)] & (1 << (p.x % 12)) != 0)
    }

    pub(crate) fn admits_daylight(&self, p: Point) -> bool {
        if let Some(outside) = self.saved_outside(p) {
            return outside;
        }
        self.daylit.contains(&(p.x, p.y)) || self.at(p).is_some_and(|c| c.terrain.roof.is_none())
    }

    /// Whether nothing covers the square itself. The mask of an imported area
    /// counts a square beside open sky as outside too (`outside_cache`), so
    /// there every square around `p` has to be outside.
    pub(crate) fn uncovered(&self, p: Point) -> bool {
        let bare = self.native.as_ref().map(|n| &n.bare);
        if let Some(rows) = bare.and_then(|b| b.get(&(p.x / 12, p.y / 12))) {
            return rows[usize::from(p.y % 12)] & (1 << (p.x % 12)) != 0;
        }
        let masked = self
            .native
            .as_ref()
            .is_some_and(|n| n.sky.contains_key(&(p.x / 12, p.y / 12)));
        self.admits_daylight(p)
            && (!masked
                || Direction::ALL
                    .into_iter()
                    .filter_map(|d| p.neighbor(d))
                    .all(|q| self.at(q).is_none() || self.admits_daylight(q)))
    }

    pub(crate) fn open_sky(&mut self, p: Point, open: bool) {
        let changed = if open {
            self.daylit.insert((p.x, p.y))
        } else {
            self.daylit.remove(&(p.x, p.y))
        };
        if changed {
            self.touch();
        }
    }

    /// Marks every tile on a synthetic indoor floor (such as the Z0 tutorial
    /// house) as receiving ambient daylight without altering terrain IDs.
    pub fn light_interior(&mut self) {
        let mut changed = false;
        for y in 0..self.height {
            for x in 0..self.width {
                if self.daylit.insert((x, y)) {
                    changed = true;
                }
            }
        }
        if changed {
            self.touch();
        }
    }

    pub(crate) fn outdoors(&self, p: Point) -> bool {
        self.elevation >= 0 && self.admits_daylight(p) && self.overhead_at(p).is_none()
    }

    /// BN `!is_outside` reads the actor's square. Only expand an uncached roof edge.
    pub fn inside(&self, p: Point) -> bool {
        if let Some(outside) = self.saved_outside(p) {
            return !outside;
        }
        let near = Direction::ALL.into_iter().filter_map(|d| p.neighbor(d));
        !std::iter::once(p)
            .chain(near)
            .any(|q| self.outdoors(q) && self.at(q).is_some())
    }

    /// Whether somebody at `from` can open or close `door`, as far as its
    /// latch is concerned (BN `OPENCLOSE_INSIDE`).
    pub(crate) fn latch_yields(&self, door: Point, from: Point) -> bool {
        let latched = self.at(door).is_some_and(|cell| {
            cell.terrain.flags.contains("OPENCLOSE_INSIDE")
                || cell
                    .furniture
                    .is_some_and(|f| f.flags.contains("OPENCLOSE_INSIDE"))
        });
        !latched || self.inside(from)
    }

    pub(crate) fn supported(&self, cell: Cell<'_>) -> bool {
        self.elevation == 0
            || !cell
                .terrain
                .flag_bits
                .has(crate::catalog::flags::TileFlags::NO_FLOOR)
    }

    /// Whether a survivor on foot can plainly step on this terrain or
    /// furniture anywhere. A fact of the game data, not of any square.
    pub fn plain_footing(catalog: &Catalog, id: &str) -> bool {
        use crate::catalog::flags::TileFlags;
        catalog.terrain(id).map_or_else(
            || {
                catalog
                    .furniture(id)
                    .is_some_and(|f| u16::try_from(f.cost).is_ok())
            },
            |t| {
                t.cost > 0
                    && !t.flag_bits.has(TileFlags::NO_FLOOR)
                    && !t.flags.contains("DEEP_WATER")
                    && !t.flags.contains("DESTROY_ITEM")
            },
        )
    }

    fn walk_cost(&self, cell: Cell<'_>) -> Option<u16> {
        self.supported(cell).then(|| cell.move_cost()).flatten()
    }

    pub fn standing_cost(&self, point: Point) -> Option<u16> {
        self.resident(point).and_then(|cell| self.walk_cost(cell))
    }

    /// A square of BN's reality bubble. A native map leaves out the
    /// submaps that BN never saved.
    pub(crate) fn resident(&self, point: Point) -> Option<Cell<'a>> {
        let cell = self.at(point)?;
        let unsaved = self
            .native
            .as_ref()
            .is_some_and(|f| f.saved & (1 << (point.y / 12 * 10 + point.x / 12)) == 0);
        (!unsaved).then_some(cell)
    }

    /// Static blood marks from the original mission map.
    pub fn blood_stains(&self) -> impl Iterator<Item = (Point, u8)> + '_ {
        self.blood
            .iter()
            .map(|(&(y, x), &level)| (Point { x, y }, level))
    }

    pub fn blood_at(&self, p: Point) -> Option<u8> {
        self.blood.get(&(p.y, p.x)).copied()
    }

    pub(crate) fn mark_blood(&mut self, p: Point, level: u8) {
        let intensity = self.blood.entry((p.y, p.x)).or_default();
        *intensity = (*intensity).max(level);
    }

    /// Sparse mapgen metadata. Current intensity and age belong to each active world.
    pub fn initial_fields(&self) -> &[FieldPlacement] {
        &self.initial_fields
    }

    pub fn initial_traps(&self) -> &[TrapPlacement<'a>] {
        &self.initial_traps
    }

    pub(crate) fn resolve_region(&mut self, rng: &mut crate::random::Random) {
        let cells: &mut Vec<Cell<'a>> = Arc::make_mut(&mut self.cells);
        self.catalog.region.apply(self.catalog, cells, rng);
        self.rebuild_passages();
    }

    /// Bake a scenario site into the initial terrain. A subsequent save
    /// verifies the composed map before applying any player-made changes.
    pub(crate) fn install_site(&mut self, origin: Point, site: &Self) {
        self.section_seed = site.section_seed;
        self.section = site.section.clone().map(|mut section| {
            section.origin = origin;
            section
        });
        self.radiation.stamp(origin, site);
        let outside = |p: Point| {
            p.x < origin.x
                || p.y < origin.y
                || p.x - origin.x >= site.width
                || p.y - origin.y >= site.height
        };
        self.initial_fields.retain(|f| outside(f.position));
        self.initial_traps.retain(|f| outside(f.position));
        self.initial_traps
            .extend(site.initial_traps.iter().map(|t| t.offset(origin)));
        self.initial_fields
            .extend(site.initial_fields.iter().map(|f| f.offset(origin)));
        let cells = Arc::make_mut(&mut self.cells);
        for y in 0..site.height {
            let row = usize::from(origin.y + y) * usize::from(self.width) + usize::from(origin.x);
            let first = usize::from(y) * usize::from(site.width);
            let length = usize::from(site.width);
            cells[row..row + length].copy_from_slice(&site.cells[first..first + length]);
        }
        self.rebuild_passages();
        self.install_annotations(origin, site);
    }

    /// Lay the squares of a section that BN never saved under a native map. `keep` takes
    /// a square of this map and refuses those that the saved ground holds.
    pub(crate) fn paste_unsaved(
        &mut self,
        origin: Point,
        section: &Self,
        keep: impl Fn(Point) -> bool,
    ) {
        let at = |p: Point| Point {
            x: p.x + origin.x,
            y: p.y + origin.y,
        };
        let squares = (0..section.height)
            .flat_map(|y| (0..section.width).map(move |x| Point { x, y }))
            .filter(|&p| keep(at(p)));
        let width = self.width;
        // Each section changes only its own cells. Rebuilding the whole
        // 120×120 passage cache after each of the 25 pastes repeats all work.
        for p in squares {
            let target = at(p);
            let i = usize::from(target.y) * usize::from(width) + usize::from(target.x);
            Arc::make_mut(&mut self.cells)[i] =
                section.cells[section.index(p).expect("section square")];
            self.sync_passage(i);
            if let Some(&level) = section.blood.get(&(p.y, p.x)) {
                self.mark_blood(target, level);
            }
        }
        for (p, strength) in section.irradiated_squares() {
            if keep(at(p)) {
                self.radiation.set(at(p), strength);
            }
        }
        self.initial_traps.extend(
            section
                .initial_traps
                .iter()
                .filter(|t| keep(at(t.position)))
                .map(|t| t.offset(origin)),
        );
        self.initial_fields.extend(
            section
                .initial_fields
                .iter()
                .filter(|f| keep(at(f.position)))
                .map(|f| f.offset(origin)),
        );
        let notes = section.annotations.clone();
        self.annotate(origin, notes.relocate(|p| keep(at(p)).then_some(p)));
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    #[cfg(test)]
    pub(crate) fn cells_ptr(&self) -> *const Cell<'a> {
        self.cells.as_ptr()
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn catalog(&self) -> &'a Catalog {
        self.catalog
    }

    fn index(&self, point: Point) -> Option<usize> {
        if point.x >= self.width || point.y >= self.height {
            return None;
        }
        Some(usize::from(point.y) * usize::from(self.width) + usize::from(point.x))
    }

    pub fn at(&self, point: Point) -> Option<Cell<'a>> {
        self.index(point).map(|i| self.cells[i])
    }

    /// True for adjacent terrain in the same nonempty connection group.
    pub fn connects(&self, at: Point, direction: Direction) -> bool {
        let Some(group) = self.at(at).and_then(|c| c.terrain.connect_group.as_deref()) else {
            return false;
        };
        at.neighbor(direction)
            .and_then(|pos| self.at(pos))
            .is_some_and(|c| c.terrain.connect_group.as_deref() == Some(group))
    }

    /// BN's determine_wall_corner for a fully known map, including windows and doors.
    pub fn terrain_symbol(&self, at: Point) -> Option<char> {
        let terrain = self.at(at)?.terrain;
        if !terrain.flags.contains("AUTO_WALL_SYMBOL") {
            return Some(terrain.symbol);
        }
        use Direction::*;
        // The four bits represent south, east, west and north, from low to high.
        let mask = [South, East, West, North]
            .into_iter()
            .enumerate()
            .fold(0, |mask, (bit, dir)| {
                mask | (usize::from(self.connects(at, dir)) << bit)
            });
        let glyphs = [
            terrain.symbol,
            '│',
            '─',
            '┌',
            '─',
            '┐',
            '─',
            '┬',
            '│',
            '│',
            '└',
            '├',
            '┘',
            '┤',
            '┴',
            '┼',
        ];
        Some(glyphs[mask])
    }

    /// The opaque endpoint itself is visible. Only intervening cells can obscure it.
    pub fn sees(&self, from: Point, to: Point) -> bool {
        self.index(from).is_some()
            && self.index(to).is_some()
            && from
                .line_to(to)
                .all(|p| p == to || self.at(p).is_some_and(Cell::transparent))
    }

    /// Base moves for one legal step before character-specific adjustments.
    pub fn step_cost(&self, from: Point, to: Point, distance: Distance) -> Option<u32> {
        let (dx, dy) = (to.x.abs_diff(from.x), to.y.abs_diff(from.y));
        if dx.max(dy) != 1 {
            return None;
        }
        Some(distance.cost(
            self.standing_cost(from)?,
            self.standing_cost(to)?,
            dx == 1 && dy == 1,
        ))
    }

    /// A permanent edit becomes the new starting cell for door changes.
    /// The settlement snapshot records what was here before the edit. It
    /// is replayed before any spell, so an edit also absorbs the spells
    /// already cast on this tile and starts from the tile they changed.
    pub(crate) fn rebuild_tile(&mut self, point: Point, tile: Cell<'a>) -> Cell<'a> {
        let i = self.index(point).expect("validated building site");
        let prior = std::mem::replace(&mut Arc::make_mut(&mut self.cells)[i], tile);
        self.sync_passage(i);
        let door = self.originals.remove(&i);
        self.altered.remove(&i).or(door).unwrap_or(prior)
    }

    /// Replacing only furniture must not turn an opened terrain door into
    /// a permanent floor. Drop a furniture transition on the replaced layer.
    pub(crate) fn rebuild_furniture(&mut self, point: Point, furniture: Option<&'a Definition>) {
        let i = self.index(point).expect("validated work site");
        let terrain_id = {
            let cells = Arc::make_mut(&mut self.cells);
            cells[i].furniture = furniture;
            &cells[i].terrain.id
        };
        self.sync_passage(i);
        if let Some(base) = self.originals.get_mut(&i) {
            if base.terrain.id == *terrain_id {
                self.originals.remove(&i);
            } else {
                base.furniture = furniture;
            }
        }
        if let Some(base) = self.altered.get_mut(&i) {
            base.furniture = furniture;
        }
    }

    /// Spell changes are replayed before the ordinary sparse door delta. A
    /// changed door cannot also serve as the source of a terrain transition.
    pub(crate) fn spell_cell(&self, p: Point) -> Option<Cell<'a>> {
        let i = self.index(p)?;
        (!self.originals.contains_key(&i)).then_some(self.cells[i])
    }

    pub(crate) fn apply_spell_cell(&mut self, p: Point, cell: Cell<'a>) {
        let i = self.index(p).expect("validated spell tile");
        let before = std::mem::replace(&mut Arc::make_mut(&mut self.cells)[i], cell);
        self.sync_passage(i);
        self.altered.entry(i).or_insert(before);
    }

    /// False once a permanent edit has replaced the result of a spell.
    pub(crate) fn spell_changed(&self, p: Point) -> bool {
        self.index(p).is_some_and(|i| self.altered.contains_key(&i))
    }

    /// Regular door transitions on the current floor. Terrain has priority over furniture.
    pub(crate) fn change_door(&mut self, point: Point, open: bool) -> bool {
        let Some(index) = self.index(point) else {
            return false;
        };
        let Some(changed) = self.door_transition(self.cells[index], open) else {
            return false;
        };
        let before = *self.originals.entry(index).or_insert(self.cells[index]);
        if before.terrain.id == changed.terrain.id
            && before.furniture.map(|f| &f.id) == changed.furniture.map(|f| &f.id)
        {
            self.originals.remove(&index);
        }
        Arc::make_mut(&mut self.cells)[index] = changed;
        self.sync_passage(index);
        true
    }

    pub(crate) fn door_transition(&self, mut cell: Cell<'a>, open: bool) -> Option<Cell<'a>> {
        let target = if open {
            cell.terrain.open.as_deref()
        } else if cell.furniture.is_none() {
            cell.terrain.close.as_deref()
        } else {
            None
        };
        if let Some(def) = target.and_then(|id| self.catalog.terrain(id)) {
            cell.terrain = def;
            return Some(cell);
        }
        let target = cell.furniture.and_then(|f| {
            if open {
                f.open.as_deref()
            } else {
                f.close.as_deref()
            }
        });
        cell.furniture = Some(self.catalog.furniture(target?)?);
        Some(cell)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The browser draws a step at once where the data promises that it works.
    /// Floors, stairs and a chair do. Walls, closed doors, air, deep water,
    /// lava and solid furniture do not, and neither do unknown ids.
    #[test]
    fn plain_footing_leaves_out_whatever_needs_the_rules() {
        let data = crate::catalog::checkout::data();
        for (id, plain) in [
            ("t_floor", true),
            ("t_grass", true),
            ("t_stairs_down", true),
            ("f_chair", true),
            ("t_wall", false),
            ("t_door_c", false),
            ("t_open_air", false),
            ("t_water_dp", false),
            ("t_lava", false),
            ("f_bookcase", false),
            ("no_such_tile", false),
        ] {
            assert_eq!(Map::plain_footing(data, id), plain, "{id}");
        }
    }

    /// BN `trigdist` rounds the straight distance, `square_dist` takes the
    /// longer axis. 42 squares on both axes are still inside a view of 60.
    #[test]
    fn distances_follow_the_circledist_option() {
        for (dx, dy, circle, square) in [(60, 0, 60, 60), (42, 42, 59, 42), (43, 43, 61, 43)] {
            assert_eq!(Distance::Circular.length(dx, dy), circle);
            assert_eq!(Distance::Square.length(dx, dy), square);
        }
        assert_eq!(Distance::Circular.length(1, 1), 1);
    }
}
