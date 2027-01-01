//! BN's map extras of nature, pits, portals and nests (`src/mapgen/map_extras.cpp`): craters,
//! burned and dead ground, ponds, clay, woods, nests, portals and graves.
//!
//! The map is not built yet, so a blow here is BN's `mapgen_constructor::bash`: it needs no
//! force, only a `bash` block. A portal is placed as a trap; what it does is not ruled here.

use anyhow::{Context, Result};
use serde_json::Value;

use super::Site;
use crate::annotations::{Note, Writing};
use crate::mapgen::firearms::Loot;
use crate::mapgen::item_groups::ItemSource;
use crate::mapgen::loot;
use crate::mapgen::spawn::SpawnRolls;
use crate::mapgen::spawn_rates::{roll_remainder, RateRule};
use crate::mapgen::{GeneratedMap, Spawn, SpawnKind};
use crate::random::Random;
use crate::vehicles::{MountRotation, FACINGS};
use crate::{Cell, Definition, FieldKind, FieldPlacement, Point, TrapPlacement};

const SIDE: i32 = 24;
const CENTER: Point = Point { x: 12, y: 12 };
/// The snippet category of a grave marker, until [`label_graves`] picks its text.
const GRAVE_TAG: &str = "<grave_label>";

type Cells = [[bool; SIDE as usize]; SIDE as usize];

fn pt(x: i32, y: i32) -> Option<Point> {
    ((0..SIDE).contains(&x) && (0..SIDE).contains(&y)).then_some(Point {
        x: x as u16,
        y: y as u16,
    })
}

fn xy(at: Point) -> (i32, i32) {
    (i32::from(at.x), i32::from(at.y))
}

/// The squares of the box around a centre that lie on the map.
fn square(x: i32, y: i32, radius: i32) -> impl Iterator<Item = Point> {
    (x - radius..=x + radius)
        .flat_map(move |i| (y - radius..=y + radius).filter_map(move |j| pt(i, j)))
}

fn tiles() -> impl Iterator<Item = Point> {
    (0..SIDE).flat_map(|x| (0..SIDE).filter_map(move |y| pt(x, y)))
}

fn distance(x: i32, y: i32, at: Point) -> f64 {
    let (i, j) = xy(at);
    f64::from((x - i).pow(2) + (y - j).pow(2)).sqrt()
}

/// Live neighbors of one cell of BN's cellular automaton.
fn neighbors(cells: &Cells, x: i32, y: i32) -> usize {
    square(x, y, 1)
        .filter(|&p| xy(p) != (x, y) && cells[usize::from(p.x)][usize::from(p.y)])
        .count()
}

/// BN `generate_cellular_automaton` with five rounds, birth above 4 and survival above 3.
fn automaton(rng: &mut Random, alive: u64) -> Cells {
    let mut current: Cells = [[false; SIDE as usize]; SIDE as usize];
    for column in &mut current {
        for cell in column.iter_mut() {
            *cell = rng.below(100) < alive;
        }
    }
    for _ in 0..5 {
        let mut next: Cells = [[false; SIDE as usize]; SIDE as usize];
        for x in 1..SIDE - 1 {
            for y in 1..SIDE - 1 {
                let around = neighbors(&current, x, y);
                next[x as usize][y as usize] = if current[x as usize][y as usize] {
                    around > 3
                } else {
                    around > 4
                };
            }
        }
        current = next;
    }
    current
}

struct Brush<'s, 'm, 'a> {
    site: &'s mut Site<'m, 'a>,
    spawns: SpawnRolls,
}

impl<'s, 'm, 'a> Brush<'s, 'm, 'a> {
    fn new(site: &'s mut Site<'m, 'a>) -> Self {
        Self {
            site,
            spawns: SpawnRolls::default(),
        }
    }

    fn finish(self) -> Result<bool> {
        self.site.generated.spawns.extend(self.spawns.spawns);
        Ok(true)
    }

    fn roll(&mut self, low: i32, high: i32) -> i32 {
        low + self.site.rng.below((high - low) as u64 + 1) as i32
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.site.rng.below(n) == 0
    }

    fn cell(&self, at: Point) -> Option<Cell<'a>> {
        self.site.generated.map.at(at)
    }

    fn is_ter(&self, at: Point, id: &str) -> bool {
        self.cell(at).is_some_and(|c| c.terrain.id == id)
    }

    fn ter_flag(&self, at: Point, flag: &str) -> bool {
        self.cell(at)
            .is_some_and(|c| c.terrain.flags.contains(flag))
    }

    fn passable(&self, at: Point) -> bool {
        self.site.generated.map.standing_cost(at).is_some()
    }

    fn set_ter(&mut self, at: Point, id: &str) -> Result<()> {
        let terrain = self
            .site
            .catalog
            .terrain(id)
            .with_context(|| format!("unknown terrain {id}"))?;
        if let Some(old) = self.cell(at) {
            let cell = Cell {
                terrain,
                furniture: old.furniture,
            };
            self.site.generated.map.rebuild_tile(at, cell);
        }
        Ok(())
    }

    fn furniture(&self, id: &str) -> Result<&'a Definition> {
        self.site
            .catalog
            .furniture(id)
            .with_context(|| format!("unknown furniture {id}"))
    }

    fn set_furn(&mut self, at: Point, id: Option<&str>) -> Result<()> {
        let furniture = id.map(|id| self.furniture(id)).transpose()?;
        if self.cell(at).is_some() {
            self.site.generated.map.rebuild_furniture(at, furniture);
        }
        Ok(())
    }

    fn field(&mut self, at: Point, kind: FieldKind, intensity: i32, age: u32) {
        if self.cell(at).is_none() || intensity <= 0 {
            return;
        }
        let intensity = intensity.min(3) as u8;
        let fields = &mut self.site.generated.map.initial_fields;
        match fields
            .iter_mut()
            .find(|f| f.position == at && f.kind == kind)
        {
            Some(old) => old.intensity = old.intensity.saturating_add(intensity).min(3),
            None => fields.push(FieldPlacement {
                position: at,
                kind,
                intensity,
                age,
            }),
        }
    }

    fn remove_field(&mut self, at: Point, kind: FieldKind) {
        let fields = &mut self.site.generated.map.initial_fields;
        fields.retain(|f| f.position != at || f.kind != kind);
    }

    /// A square of the map whose terrain has no trap of its own.
    fn takes_trap(&self, at: Point) -> bool {
        self.cell(at).is_some_and(|c| c.terrain.trap.is_none())
    }

    /// BN `trap_set`: a terrain with a trap of its own keeps it.
    fn trap(&mut self, at: Point, id: &'static str) {
        if !self.takes_trap(at) {
            return;
        }
        let traps = &mut self.site.generated.map.initial_traps;
        traps.retain(|t| t.position != at);
        traps.push(TrapPlacement { position: at, id });
    }

    fn clear_items(&mut self, at: Point) {
        let keep = |s: &Spawn| s.kind != SpawnKind::Item || s.position != at;
        self.site.generated.spawns.retain(keep);
        self.spawns.spawns.retain(keep);
    }

    fn clear_tile(&mut self, at: Point) -> Result<()> {
        self.set_furn(at, None)?;
        self.clear_items(at);
        let map = &mut self.site.generated.map;
        map.initial_traps.retain(|t| t.position != at);
        map.initial_fields.retain(|f| f.position != at);
        Ok(())
    }

    fn item(&mut self, at: Point, id: &str, count: u32) -> Result<()> {
        if self.cell(at).is_none() {
            return Ok(());
        }
        let loot = Loot {
            id: id.to_owned(),
            count,
            modifiers: Vec::new(),
            layers: Vec::new(),
        };
        self.place(at, vec![loot], RateRule::Loot(Some(100)))
    }

    fn place(&mut self, at: Point, items: Vec<Loot>, rule: RateRule) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let copy = self.spawns.spawns.len() as u16;
        loot::place(
            &mut self.spawns,
            at,
            items,
            self.site.catalog,
            &self.site.rng,
            copy,
            rule,
        )
    }

    fn group(&mut self, at: Point, name: &str, rule: RateRule) -> Result<()> {
        let items = self.site.catalog.item_groups.loot(
            name,
            &mut self.site.rng,
            &mut self.spawns.group_budget,
        )?;
        self.place(at, items, rule)
    }

    /// The `items` of a `bash` block: a group id, a list or a group written in place.
    fn drops(&mut self, at: Point, source: Option<&Value>) -> Result<()> {
        let Some(source) = source else {
            return Ok(());
        };
        let items = ItemSource::try_from(source.clone())?.loot(
            self.site.catalog,
            &mut self.site.rng,
            &mut self.spawns.group_budget,
        )?;
        self.place(at, items, RateRule::Loot(Some(100)))
    }

    fn bashable(&self, at: Point) -> bool {
        self.cell(at).is_some_and(|c| {
            c.furniture.is_some_and(|f| f.site.whole.bash.is_some())
                || c.terrain.site.whole.bash.is_some()
        })
    }

    /// BN `mapgen_constructor::bash` with `destroy`: the furniture first, else the terrain.
    /// A terrain that names no result becomes dirt.
    fn bash(&mut self, at: Point) -> Result<()> {
        let Some(cell) = self.cell(at) else {
            return Ok(());
        };
        self.remove_field(at, FieldKind::Web);
        if let Some(furniture) = cell.furniture {
            let rules = &furniture.site.whole;
            if let Some(bash) = &rules.bash {
                self.drops(at, rules.drops.as_ref())?;
                return self.set_furn(at, bash.furniture.as_deref());
            }
        }
        let rules = &cell.terrain.site.whole;
        if let Some(bash) = &rules.bash {
            self.drops(at, rules.drops.as_ref())?;
            let next = bash.terrain.as_deref().filter(|&id| id != "t_null");
            self.set_ter(at, next.unwrap_or("t_dirt"))?;
        }
        Ok(())
    }

    /// BN `mapgen_constructor::destroy`.
    fn destroy(&mut self, at: Point) -> Result<()> {
        for _ in 0..=25 {
            if self.passable(at) || !self.bashable(at) {
                break;
            }
            self.bash(at)?;
        }
        Ok(())
    }

    fn rubble(&mut self, at: Point) -> Result<()> {
        if self.cell(at).is_some_and(|c| c.furniture.is_some()) && self.bashable(at) {
            self.set_furn(at, None)?;
        }
        if !self.passable(at) && self.bashable(at) {
            self.destroy(at)?;
        }
        if !self.passable(at) {
            self.set_ter(at, "t_dirt")?;
        }
        self.set_furn(at, Some("f_rubble_rock"))
    }

    fn monster(&mut self, at: Point, id: &str, count: u32) {
        if self.cell(at).is_some() && self.site.catalog.monster_definition(id).is_some() {
            self.spawns
                .spawns
                .push(Spawn::new(SpawnKind::Monster, id, at, count));
        }
    }

    /// One result of a monster group, which costs what is returned.
    fn draw(&mut self, at: Point, group: &str) -> Result<u64> {
        if self.cell(at).is_none() || !self.site.catalog.groups.contains(group) {
            return Ok(0);
        }
        self.site
            .catalog
            .groups
            .draw_pack(group, at, &mut self.site.rng, &mut self.spawns)
    }

    /// BN `place_spawns` with `individual`: one result on a free square of the rectangle,
    /// after `one_in(chance)`.
    fn single(&mut self, group: &str, chance: u64, from: (i32, i32), to: (i32, i32)) -> Result<()> {
        if !self.one_in(chance) {
            return Ok(());
        }
        let at = self.free_square(from, to);
        if let Some(at) = at {
            self.draw(at, group)?;
        }
        Ok(())
    }

    /// Ten tries for a passable square; the last one stands. None outside the map.
    fn free_square(&mut self, from: (i32, i32), to: (i32, i32)) -> Option<Point> {
        let mut at = None;
        for _ in 0..10 {
            at = pt(self.roll(from.0, to.0), self.roll(from.1, to.1));
            if at.is_some_and(|p| self.passable(p)) {
                break;
            }
        }
        at
    }

    /// A passable square among those that `wanted` accepts.
    fn pick(&mut self, mut squares: Vec<Point>) -> Option<Point> {
        squares.retain(|&p| self.cell(p).is_some());
        if squares.is_empty() {
            return None;
        }
        Some(squares[self.site.rng.below(squares.len() as u64) as usize])
    }

    fn sign(&mut self, at: Point, text: &str) -> Result<()> {
        self.set_furn(at, Some("f_sign"))?;
        if self.cell(at).is_some() {
            let note = Note::Sign(Writing::new(text, self.site.rng.next()));
            self.site.generated.map.add_annotation(at, note);
        }
        Ok(())
    }

    /// BN `dead_vegetation_parser`.
    fn wither(&mut self, at: Point) -> Result<()> {
        let Some(cell) = self.cell(at) else {
            return Ok(());
        };
        if cell.furniture.is_some_and(|f| {
            ["PLANT", "FLOWER", "ORGANIC"]
                .iter()
                .any(|flag| f.flags.contains(*flag))
        }) {
            self.clear_items(at);
            self.set_furn(at, None)?;
            self.item(at, "withered", 1)?;
        }
        let dead = match cell.terrain.id.as_str() {
            "t_grass" | "t_grass_long" | "t_grass_tall" | "t_moss" | "t_grass_golf"
            | "t_grass_white" => Some("t_grass_dead"),
            "t_tree_pine" => Some("t_tree_deadpine"),
            "t_tree_birch" => Some("t_tree_birch_harvested"),
            "t_tree_willow" => Some("t_tree_dead"),
            "t_tree_hickory" | "t_tree_hickory_harvested" => Some("t_tree_hickory_dead"),
            _ => None,
        };
        if let Some(dead) = dead {
            self.set_ter(at, dead)?;
        }
        // The flags are those of the terrain before this change.
        let flags = &cell.terrain.flags;
        if flags.contains("SHRUB") {
            self.set_ter(at, "t_dirt")?;
            if self.one_in(2) {
                self.item(at, "stick", 1)?;
            }
        } else if flags.contains("TREE") {
            let next = if self.one_in(4) {
                "t_trunk"
            } else if self.one_in(4) {
                "t_stump"
            } else {
                "t_tree_dead"
            };
            self.set_ter(at, next)?;
        } else if flags.contains("YOUNG") {
            self.set_ter(at, "t_dirt")?;
            if self.one_in(2) {
                self.item(at, "stick_long", 1)?;
            }
        }
        Ok(())
    }

    /// BN `burned_ground_parser`.
    fn burn(&mut self, at: Point) -> Result<()> {
        let Some(cell) = self.cell(at) else {
            return Ok(());
        };
        let (terrain, furniture) = (cell.terrain, cell.furniture);
        let grass = match terrain.id.as_str() {
            "t_grass" | "t_grass_long" | "t_grass_tall" | "t_moss" | "t_grass_golf"
            | "t_grass_white" => Some("t_grass_dead"),
            "t_fungus" => Some("t_dirt"),
            _ => None,
        };
        if let Some(next) = grass {
            if self.one_in(6) {
                self.set_ter(at, "t_dirt")?;
                let charges = self.roll(1, 5) as u32;
                self.item(at, "ash", charges)?;
            } else if !self.one_in(10) {
                self.set_ter(at, next)?;
            }
        }
        let furn_flag = |flag: &str| furniture.is_some_and(|f| f.flags.contains(flag));
        let ter_flag = |flag: &str| terrain.flags.contains(flag);
        if furn_flag("FUNGUS") && self.one_in(5) {
            self.set_furn(at, Some("f_ash"))?;
        }
        if ter_flag("FUNGUS") {
            self.set_ter(at, "t_dirt")?;
            if self.one_in(5) {
                let charges = self.roll(1, 5) as u32;
                self.item(at, "ash", charges)?;
            }
        }
        if ter_flag("TREE") {
            if self.one_in(4) {
                self.set_ter(at, "t_trunk")?;
            } else if self.one_in(4) {
                self.set_ter(at, "t_stump")?;
            } else if self.one_in(4) {
                self.set_ter(at, "t_tree_dead")?;
            } else {
                self.set_ter(at, "t_dirt")?;
                self.set_furn(at, Some("f_ash"))?;
            }
            return Ok(());
        }
        let has = |flag: &str| ter_flag(flag) || furn_flag(flag);
        let burns = has("FLAMMABLE") || has("FLAMMABLE_HARD");
        if burns || has("FLAMMABLE_ASH") {
            self.destroy(at)?;
            if self.is_ter(at, "t_pit") {
                self.set_ter(at, "t_pit_shallow")?;
            }
            if !burns {
                self.set_furn(at, Some("f_ash"))?;
            }
        }
        self.burn_items(at)
    }

    /// BN `burned_ground_parser`: replace every vehicle placed on the map
    /// (honoring `chance` and resolving vehicle groups) with `f_wreckage` on
    /// the tiles its hull covers.
    fn burn_vehicles(&mut self) -> Result<()> {
        const NOTE_STREAM: u64 = 0x7665_685f_6e6f_7465;
        let taken = self.site.generated.map.take_vehicles();
        if taken.is_empty() {
            return Ok(());
        }
        let vehicles = self.site.vehicles()?;
        let rotation = MountRotation::of(Some(self.site.wave));
        for entry in taken {
            if let Note::Vehicle(note) = entry.note {
                let mut rolls = Random(note.seed ^ NOTE_STREAM);
                if rolls.below(100) >= u64::from(note.chance.min(100)) {
                    continue;
                }
                let Some(model) = vehicles.choose(&note.vehicle, &mut rolls) else {
                    continue;
                };
                let angle = note.rotation.rem_euclid(360);
                let heading = match rotation {
                    MountRotation::SquareRing => (angle + 45) / 90 * 2,
                    MountRotation::Shear => (angle + 22) / 45,
                };
                let facing = FACINGS[heading as usize % 8];
                for at in
                    super::wrecks::hull_squares(vehicles, model, entry.position, facing, rotation)
                {
                    self.set_furn(at, Some("f_wreckage"))?;
                }
            }
        }
        Ok(())
    }

    /// BN `burned_ground_parser`: replace flammable items at `at` with their
    /// `burn_products`, preserving the order of surviving spawns.
    fn burn_items(&mut self, at: Point) -> Result<()> {
        let mut burned = Vec::new();
        for list in [&mut self.site.generated.spawns, &mut self.spawns.spawns] {
            let mut kept = Vec::with_capacity(list.len());
            for s in list.drain(..) {
                let matches = s.kind == SpawnKind::Item && s.position == at;
                let flammable = matches
                    && self
                        .site
                        .catalog
                        .item_definition(&s.id)
                        .is_some_and(|def| self.site.catalog.flammable(def, 0));
                if flammable {
                    burned.push(s);
                } else {
                    kept.push(s);
                }
            }
            *list = kept;
        }
        let mut products = Vec::new();
        for spawn in burned {
            if let Some(def) = self.site.catalog.item_definition(&spawn.id) {
                let lost_mg = (def.weight_mg.max(0) as u64).saturating_mul(u64::from(spawn.count));
                for (item, n) in self.site.catalog.burn_products(def, lost_mg) {
                    if n > 0 {
                        products.push((
                            self.site.catalog.item_id(item).to_owned(),
                            u32::try_from(n).unwrap_or(u32::MAX),
                        ));
                    }
                }
            }
        }
        for (id, count) in products {
            self.item(at, &id, count)?;
        }
        Ok(())
    }

    /// BN `marlossify_mapgen`.
    fn marlossify(&mut self, at: Point) -> Result<()> {
        let Some(cell) = self.cell(at) else {
            return Ok(());
        };
        let flags = &cell.terrain.flags;
        if self.one_in(25)
            && cell.terrain.cost != 0
            && cell.furniture.is_none()
            && !flags.contains("DEEP_WATER")
        {
            return self.set_ter(at, "t_marloss");
        }
        let next = if cell.terrain.diggable {
            "t_fungus"
        } else if flags.contains("SHRUB") {
            "t_shrub_fungal"
        } else if flags.contains("TREE") {
            "t_tree_fungal"
        } else if flags.contains("YOUNG") {
            "t_tree_fungal_young"
        } else {
            return Ok(());
        };
        self.set_ter(at, next)
    }
}

pub(super) fn crater(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    let size = out.roll(5, 8);
    let center = out.roll(1, 3);
    let (x, y) = (
        out.roll(size, SIDE - 1 - size),
        out.roll(size, SIDE - 1 - size),
    );
    for radius in [size, center] {
        for at in square(x, y, radius) {
            if distance(x, y, at) <= f64::from(radius) {
                out.bash(at)?;
            }
        }
    }
    out.finish()
}

pub(super) fn portal(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    let inner: Vec<Point> = tiles()
        .filter(|p| (1..SIDE - 1).contains(&xy(*p).0) && (1..SIDE - 1).contains(&xy(*p).1))
        .collect();
    let free = inner
        .iter()
        .copied()
        .filter(|&p| {
            !out.ter_flag(p, "NO_FLOOR")
                && out.takes_trap(p)
                && !out
                    .site
                    .generated
                    .map
                    .initial_traps
                    .iter()
                    .any(|t| t.position == p)
        })
        .collect();
    let Some(gate) = out.pick(free) else {
        return Ok(false);
    };
    let (x, y) = xy(gate);
    for at in square(x, y, 1) {
        if !out.ter_flag(at, "NO_FLOOR") {
            out.rubble(at)?;
        }
    }
    out.trap(gate, "tr_portal");
    for _ in 0..out.roll(0, 4) {
        let free = inner
            .iter()
            .copied()
            .filter(|&p| p != gate && !out.ter_flag(p, "NO_FLOOR"))
            .collect();
        let Some(at) = out.pick(free) else {
            break;
        };
        out.rubble(at)?;
        out.draw(at, "GROUP_NETHER_PORTAL")?;
    }
    out.finish()
}

pub(super) fn portal_in(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    let (x, y) = (out.roll(5, SIDE - 6), out.roll(5, SIDE - 6));
    let Some(pos) = pt(x, y) else {
        return Ok(false);
    };
    let kind = out.roll(1, 7);
    // The lava seams put the tear beside their own start.
    if kind != 5 {
        out.field(pos, FieldKind::Fatigue, 3, 0);
    }
    match kind {
        1 => {
            for at in square(x, y, 5) {
                if out.one_in(3) {
                    out.marlossify(at)?;
                }
            }
            out.single("GROUP_FUNGI_FUNGALOID", 2, (x - 1, y - 1), (x + 1, y + 1))?;
        }
        2 | 6 => {
            let (group, chance) = if kind == 2 {
                ("GROUP_NETHER_PORTAL", 15)
            } else {
                ("GROUP_MI-GO_CAMP_OM", 30)
            };
            for at in square(x, y, 5) {
                let (i, j) = xy(at);
                out.single(group, chance, (i - 5, j - 5), (i + 5, j + 5))?;
            }
            if kind == 6 {
                let (i, j) = (x + out.roll(-5, 5), y + out.roll(-5, 5));
                for at in square(i, j, 6) {
                    if distance(i, j, at) <= 6.0 {
                        out.set_ter(at, "t_wall_resin")?;
                    }
                }
                for at in square(i, j, 5) {
                    if distance(i, j, at) + f64::from(out.roll(0, 3)) <= 5.0 {
                        out.set_ter(at, "t_floor_resin")?;
                    }
                }
            }
        }
        3 => {
            let mut i = 0;
            // BN rolls the bound anew on each test.
            while i < out.roll(1, 10) {
                let (a, b) = (out.roll(0, SIDE - 1), out.roll(0, SIDE - 1));
                if let Some(end) = pt(a, b) {
                    for at in pos.line_to(end) {
                        out.set_ter(at, "t_pit")?;
                    }
                }
                i += 1;
            }
        }
        4 => {
            for at in square(x, y, 10) {
                if distance(x, y, at) + f64::from(out.roll(0, 3)) <= 10.0 {
                    out.wither(at)?;
                    let dose = out.roll(20, 40) as u32;
                    let map = &mut out.site.generated.map;
                    let old = map.initial_radiation(at).unwrap_or(0);
                    map.radiation.set(at, old + dose);
                }
            }
        }
        5 => lava_seams(&mut out)?,
        // BN makes an anomaly with a natural artifact here. Neither exists yet.
        _ => {}
    }
    out.finish()
}

fn lava_seams(out: &mut Brush<'_, '_, '_>) -> Result<()> {
    let first = (out.roll(0, 9), out.roll(0, 9));
    let last = (out.roll(12, SIDE - 3), out.roll(12, SIDE - 3));
    let extra = [(1, 0), (-1, 0), (0, -1), (0, 1)][out.site.rng.below(4) as usize];
    let shifted = |(x, y): (i32, i32)| pt(x + extra.0, y + extra.1);
    if let Some(tear) = shifted(first) {
        out.field(tear, FieldKind::Fatigue, 3, 0);
    }
    let seams = [
        (pt(first.0, first.1), pt(last.0, last.1)),
        (shifted(first), shifted(last)),
    ];
    let mut ignited = std::collections::BTreeSet::new();
    for seam in seams {
        let (Some(from), Some(to)) = seam else {
            continue;
        };
        for at in from.line_to(to) {
            out.set_ter(at, "t_lava")?;
            let (x, y) = xy(at);
            ignited.extend(square(x, y, 1).filter(|&p| p != at).map(|p| (p.x, p.y)));
            if out.one_in(6) {
                if let Some(corner) = pt(x - 1, y - 1) {
                    out.item(corner, "chunk_sulfur", 1)?;
                }
            }
        }
    }
    for (x, y) in ignited {
        let at = Point { x, y };
        if !out.is_ter(at, "t_lava") {
            // Already a minute old, so it burns out soon.
            out.field(at, FieldKind::Fire, 3, 60);
        }
    }
    Ok(())
}

pub(super) fn house_wasp(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    for at in tiles() {
        if out.is_ter(at, "t_door_c") || out.is_ter(at, "t_door_locked") {
            out.clear_tile(at)?;
            out.set_ter(at, "t_door_frame")?;
        }
        if out.is_ter(at, "t_window_domestic") && !out.one_in(3) {
            out.clear_tile(at)?;
            out.set_ter(at, "t_window_frame")?;
        }
        if out.is_ter(at, "t_wall") && out.one_in(8) {
            out.clear_tile(at)?;
            out.set_ter(at, "t_paper")?;
        }
    }
    for _ in 0..out.roll(8, 12) {
        let (x, y) = (out.roll(1, SIDE - 2), out.roll(1, SIDE - 2));
        let mut open = (0, 0);
        while open == (0, 0) {
            open = (out.roll(-1, 1), out.roll(-1, 1));
        }
        for at in square(x, y, 1) {
            let offset = (xy(at).0 - x, xy(at).1 - y);
            if offset != open && offset != (0, 0) {
                out.clear_tile(at)?;
                out.set_ter(at, "t_paper")?;
            }
        }
        out.single("GROUP_WASP_GUARD", 1, (x, y), (x, y))?;
    }
    out.single("GROUP_WASP_QUEEN", 1, (0, 0), (12, 12))?;
    if out.one_in(5) {
        let count = out.roll(1, 3) as u32;
        out.monster(
            Point {
                x: SIDE as u16 - 1,
                y: SIDE as u16 - 1,
            },
            "mon_dermatik",
            count,
        );
    }
    out.finish()
}

pub(super) fn house_spider(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    let (spider, egg) = if out.one_in(2) {
        ("mon_spider_cellar_giant", "f_egg_sackcs")
    } else {
        ("mon_spider_widow_giant", "f_egg_sackbw")
    };
    for at in tiles() {
        if !out.is_ter(at, "t_floor") {
            continue;
        }
        if out.one_in(15) {
            let count = out.roll(1, 2) as u32;
            out.monster(at, spider, count);
            let (x, y) = xy(at);
            for near in square(x, y, 1) {
                if !out.is_ter(near, "t_floor") {
                    continue;
                }
                let web = out.roll(2, 3);
                out.field(near, FieldKind::Web, web, 0);
                if out.one_in(4) {
                    // BN puts the sack on the spider's square.
                    out.set_furn(at, Some(egg))?;
                    out.remove_field(at, FieldKind::Web);
                }
            }
        } else if out.passable(at) && out.one_in(5) {
            out.field(at, FieldKind::Web, 1, 0);
        }
    }
    let free = tiles().filter(|&p| out.passable(p)).collect();
    if let Some(at) = out.pick(free) {
        out.group(at, "rare", RateRule::Loot(Some(60)))?;
    }
    out.finish()
}

pub(super) fn spider(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    for at in tiles() {
        let flat = out.ter_flag(at, "FLAT") && !out.one_in(3);
        let shrub = out.ter_flag(at, "SHRUB") && !out.one_in(4);
        let tree = out.ter_flag(at, "TREE") && !out.one_in(4);
        if flat || shrub || tree {
            let web = out.roll(1, 3);
            out.field(at, FieldKind::Web, web, 0);
        }
    }
    out.set_ter(CENTER, "t_dirt")?;
    out.set_furn(CENTER, Some("f_egg_sackws"))?;
    out.remove_field(CENTER, FieldKind::Web);
    let count = out.roll(1, 2) as u32;
    out.monster(CENTER, "mon_spider_web", count);
    out.finish()
}

pub(super) fn shia(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    if !out.one_in(5000) {
        return Ok(false);
    }
    out.monster(CENTER, "mon_shia", 1);
    out.finish()
}

pub(super) fn jabberwock(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    out.monster(CENTER, "mon_fleshy_shambler", 1);
    out.finish()
}

/// Every tree, young tree and shrub becomes the last square found with `flag`.
fn overgrow(site: &mut Site<'_, '_>, flag: &str) -> Result<bool> {
    let mut out = Brush::new(site);
    let Some(kind) = tiles()
        .filter_map(|p| out.cell(p))
        .filter(|c| c.terrain.flags.contains(flag))
        .last()
        .map(|c| c.terrain.id.clone())
    else {
        return Ok(false);
    };
    for at in tiles() {
        if ["SHRUB", "TREE", "YOUNG"]
            .iter()
            .any(|f| out.ter_flag(at, f))
        {
            out.set_ter(at, &kind)?;
        }
    }
    out.finish()
}

pub(super) fn grove(site: &mut Site<'_, '_>) -> Result<bool> {
    overgrow(site, "TREE")
}

pub(super) fn shrubbery(site: &mut Site<'_, '_>) -> Result<bool> {
    overgrow(site, "SHRUB")
}

pub(super) fn clearcut(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    let mut felled = false;
    for at in tiles() {
        if out.ter_flag(at, "TREE") || out.ter_flag(at, "YOUNG") {
            out.set_ter(at, "t_stump")?;
            felled = true;
        }
    }
    Ok(felled && out.finish()?)
}

pub(super) fn pond(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    let cells = automaton(&mut out.site.rng, 55);
    let kind = out.roll(1, 3);
    for at in tiles() {
        if !cells[usize::from(at.x)][usize::from(at.y)] {
            continue;
        }
        let (x, y) = xy(at);
        let deep = kind == 2 || (kind == 3 && neighbors(&cells, x, y) == 8);
        out.set_furn(at, None)?;
        out.set_ter(at, if deep { "t_water_dp" } else { "t_water_sh" })?;
    }
    // BN's animal density is 1 and the group's share 0.15 of 10 to 50.
    let weight = 10.0 + 40.0 * (out.site.rng.below(1 << 20) as f64 / f64::from(1 << 20));
    let mut left = u64::from(roll_remainder(0.15 * weight, &mut out.site.rng));
    while left > 0 {
        let Some(at) = out.free_square((0, 0), (SIDE - 1, SIDE - 1)) else {
            break;
        };
        left = left.saturating_sub(out.draw(at, "GROUP_FISH")?.max(1));
    }
    out.finish()
}

pub(super) fn clay_deposit(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    for _ in 0..5 {
        let cells = automaton(&mut out.site.rng, 35);
        if cells.iter().flatten().filter(|&&alive| alive).count() < 4 {
            continue;
        }
        for at in tiles() {
            if cells[usize::from(at.x)][usize::from(at.y)] {
                out.set_furn(at, None)?;
                out.set_ter(at, "t_clay")?;
            }
        }
        return out.finish();
    }
    Ok(false)
}

pub(super) fn dead_vegetation(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    for at in tiles() {
        out.wither(at)?;
    }
    out.finish()
}

pub(super) fn point_dead_vegetation(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    let cells = automaton(&mut out.site.rng, 55);
    for at in tiles() {
        if cells[usize::from(at.x)][usize::from(at.y)] {
            out.wither(at)?;
        }
    }
    out.finish()
}

pub(super) fn burned_ground(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    out.burn_vehicles()?;
    for at in tiles() {
        out.burn(at)?;
    }
    out.finish()
}

pub(super) fn point_burned_ground(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    let cells = automaton(&mut out.site.rng, 55);
    let mut any = false;
    for at in tiles() {
        if cells[usize::from(at.x)][usize::from(at.y)] {
            if !any {
                out.burn_vehicles()?;
                any = true;
            }
            out.burn(at)?;
        }
    }
    out.finish()
}

type Grave = (&'static [&'static str], &'static str);

/// The graves of BN's easter eggs: what lies in each, and what its marker says.
const FAMOUS: [&[Grave]; 7] = [
    &[(&["sw_619"], "R."), (&["katana"], "M.")],
    &[(
        &["glasses_eye", "anbc_suit", "crowbar"],
        "- Man of few words, aren't you?\n- …",
    )],
    &[(
        &["fedora", "jacket_leather", "bullwhip"],
        "Fortune and glory, kid.  Fortune and glory.",
    )],
    &[(&["indoor_volleyball"], "Wilson")],
    &[(
        &[
            "machete",
            "usp_45",
            "remington_870_breacher",
            "holybook_bible1",
            "sunglasses",
        ],
        "I walk by faith, not by sight.",
    )],
    &[(
        &[
            "glasses_eye",
            "katana",
            "acoustic_guitar",
            "umbrella",
            "tux",
        ],
        "Float away, little butterfly.  Just flutter away.  I got a gig in Vegas.  And the \
         wastelands ain't no place for kids.",
    )],
    &[(&["touring_suit", "katana"], "Wiggle your big toe.")],
];

pub(super) fn grave(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Brush::new(site);
    if out.one_in(20) {
        let graves = FAMOUS[out.site.rng.below(7) as usize];
        for (i, (items, text)) in graves.iter().enumerate() {
            let at = Point {
                x: CENTER.x + i as u16,
                y: CENTER.y,
            };
            out.set_ter(at, "t_grave_new")?;
            for item in *items {
                out.item(at, item, 1)?;
            }
            out.sign(Point { y: at.y - 1, ..at }, text)?;
        }
        return out.finish();
    }
    let (x, y) = (out.roll(1, SIDE - 1), out.roll(1, SIDE - 2));
    let (Some(at), Some(marker)) = (pt(x, y), pt(x, y - 1)) else {
        return Ok(false);
    };
    out.set_ter(at, "t_grave_new")?;
    out.sign(marker, GRAVE_TAG)?;
    if out.one_in(2) {
        out.group(at, "everyday_corpse", RateRule::Loot(Some(100)))?;
    } else {
        // BN buries the corpse of a pet; CRT's corpse item keeps no species.
        out.item(at, "corpse", 1)?;
    }
    out.finish()
}

/// Give each marker of a grave one of the labels. BN's snippets are not known to a builder.
pub(super) fn label_graves(generated: &mut GeneratedMap<'_>, labels: &[String], seed: u64) {
    let markers: Vec<Point> = generated
        .map
        .annotations()
        .filter(|entry| matches!(&entry.note, Note::Sign(text) if text.source == GRAVE_TAG))
        .map(|entry| entry.position)
        .collect();
    let mut rng = Random(seed ^ 0x6772_6176_6573_0001);
    for at in markers {
        let text = match labels.len() {
            0 => "",
            n => &labels[rng.below(n as u64) as usize],
        };
        let note = Note::Sign(Writing::new(text, rng.next()));
        generated.map.add_annotation(at, note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotations::{VehicleNote, VehicleSource};
    use crate::{MapSpec, Surroundings};

    /// What: `burned_ground` turns vehicle annotations into `f_wreckage` and
    /// replaces flammable ground items with their burn products while keeping
    /// non-flammable items. Why: BN `burned_ground_parser` wrecks vehicles and
    /// burns flammable items on scorched tiles. How: place a `car` note, a
    /// `2x4` plank, and a `rock` on grass, run `burned_ground`, and inspect.
    #[test]
    fn burned_ground_wrecks_vehicles_and_burns_flammable_items() {
        let data = crate::catalog::checkout::data();
        let rows = vec![".".repeat(24); 24];
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows": rows, "fill_ter": "t_grass"}))
                .unwrap();
        let mut generated = spec.build_populated(data, 1).unwrap();
        let at = Point { x: 10, y: 10 };
        let veh_at = Point { x: 12, y: 12 };
        let rock_at = Point { x: 11, y: 10 };
        generated.map.add_annotation(
            veh_at,
            Note::Vehicle(VehicleNote {
                vehicle: "car".into(),
                source: VehicleSource::Nested,
                chance: 100,
                rotation: 0,
                fuel: -1,
                status: -1,
                locked: None,
                beyond_bounds: false,
                round: 0,
                nested: true,
                extra: false,
                seed: 1,
                crash: None,
            }),
        );
        generated
            .spawns
            .push(Spawn::new(SpawnKind::Item, "2x4", at, 1));
        generated
            .spawns
            .push(Spawn::new(SpawnKind::Item, "rock", rock_at, 1));
        let mut site = Site {
            catalog: data,
            generated: &mut generated,
            rng: Random(5),
            around: Surroundings::default(),
            wave: crate::Wave::CURRENT,
        };
        assert!(burned_ground(&mut site).unwrap());
        assert!(generated
            .map
            .annotations()
            .all(|a| !matches!(a.note, Note::Vehicle(_))));
        assert_eq!(
            generated
                .map
                .at(veh_at)
                .and_then(|c| c.furniture)
                .map(|f| f.id.as_str()),
            Some("f_wreckage")
        );
        assert!(generated
            .spawns
            .iter()
            .all(|s| !(s.position == at && s.id == "2x4")));
        assert!(generated
            .spawns
            .iter()
            .any(|s| s.position == at && s.id == "ash"));
        assert!(generated
            .spawns
            .iter()
            .any(|s| s.position == rock_at && s.id == "rock"));
    }

    /// Scorch a diagonal RV on grass. The wreck must keep the angled front
    /// corner, while a game that used quarter-turn wrecks still faces south.
    #[test]
    fn burned_rv_keeps_its_footprint() {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": vec![".".repeat(24); 24], "fill_ter": "t_grass"
        }))
        .unwrap();
        let old = crate::Wave::of_release("0.277.0").unwrap();
        for wave in [old, crate::Wave::CURRENT] {
            let mut generated = spec.build_populated(data, 1).unwrap();
            generated.map.add_annotation(
                CENTER,
                Note::Vehicle(VehicleNote {
                    vehicle: "rv".into(),
                    source: VehicleSource::Nested,
                    chance: 100,
                    rotation: 45,
                    fuel: -1,
                    status: -1,
                    locked: None,
                    beyond_bounds: false,
                    round: 0,
                    nested: true,
                    extra: false,
                    seed: 42,
                    crash: None,
                }),
            );
            let mut site = Site {
                catalog: data,
                generated: &mut generated,
                rng: Random(42),
                around: Surroundings::default(),
                wave,
            };
            Brush::new(&mut site).burn_vehicles().unwrap();
            let wreck = |x, y| {
                generated
                    .map
                    .at(Point { x, y })
                    .unwrap()
                    .furniture
                    .is_some_and(|f| f.id == "f_wreckage")
            };
            assert_eq!(wreck(15, 14), wave != old);
            assert_eq!(wreck(12, 6), wave == old);
        }
    }

    /// What: `burned_ground` preserves remaining annotation/spawn order, skips
    /// `chance: 0` vehicles, and resolves vehicle-group notes;
    /// `point_burned_ground` also wrecks placed vehicles. Why: BN
    /// `burned_ground_parser` runs on placed vehicles without scrambling
    /// unrelated entries. How: attach signs, a `chance: 0` car, and a real
    /// vehicle group note, plus ordered spawns, and inspect outputs.
    #[test]
    fn burned_ground_preserves_order_and_resolves_vehicle_groups() {
        let data = crate::catalog::checkout::data();
        let rows = vec![".".repeat(24); 24];
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows": rows, "fill_ter": "t_grass"}))
                .unwrap();
        let mut generated = spec.build_populated(data, 1).unwrap();
        let s1 = Point { x: 2, y: 2 };
        let s2 = Point { x: 4, y: 4 };
        let veh_zero = Point { x: 10, y: 10 };
        let veh_grp = Point { x: 14, y: 14 };
        let vehicles = data.vehicle_catalog().unwrap();
        let group_name = vehicles
            .groups()
            .iter()
            .find(|(_, g)| !g.is_empty())
            .map(|(name, _)| name.clone())
            .unwrap();
        generated
            .map
            .add_annotation(s1, Note::Sign(Writing::new("first", 1)));
        generated.map.add_annotation(
            veh_zero,
            Note::Vehicle(VehicleNote {
                vehicle: "car".into(),
                source: VehicleSource::Nested,
                chance: 0,
                rotation: 0,
                fuel: -1,
                status: -1,
                locked: None,
                beyond_bounds: false,
                round: 0,
                nested: true,
                extra: false,
                seed: 2,
                crash: None,
            }),
        );
        generated.map.add_annotation(
            veh_grp,
            Note::Vehicle(VehicleNote {
                vehicle: group_name,
                source: VehicleSource::Nested,
                chance: 100,
                rotation: 0,
                fuel: -1,
                status: -1,
                locked: None,
                beyond_bounds: false,
                round: 0,
                nested: true,
                extra: false,
                seed: 3,
                crash: None,
            }),
        );
        generated
            .map
            .add_annotation(s2, Note::Sign(Writing::new("second", 2)));
        generated
            .spawns
            .push(Spawn::new(SpawnKind::Item, "rock", s1, 1));
        generated
            .spawns
            .push(Spawn::new(SpawnKind::Item, "2x4", Point { x: 5, y: 5 }, 1));
        generated
            .spawns
            .push(Spawn::new(SpawnKind::Item, "rock", s2, 1));
        // Ensure `s1` and `s2` carry signs so `annotations()` retains them.
        generated
            .map
            .rebuild_furniture(s1, data.furniture("f_sign"));
        generated
            .map
            .rebuild_furniture(s2, data.furniture("f_sign"));
        let mut site = Site {
            catalog: data,
            generated: &mut generated,
            rng: Random(7),
            around: Surroundings::default(),
            wave: crate::Wave::CURRENT,
        };
        assert!(point_burned_ground(&mut site).unwrap());
        let signs: Vec<_> = generated
            .map
            .annotations()
            .filter_map(|a| match &a.note {
                Note::Sign(w) => Some(w.source.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(signs, ["first", "second"]);
        let rocks: Vec<_> = generated
            .spawns
            .iter()
            .filter(|s| s.id == "rock")
            .map(|s| s.position)
            .collect();
        assert_eq!(rocks, [s1, s2]);
        assert!(generated
            .map
            .at(veh_zero)
            .and_then(|c| c.furniture)
            .is_none());
        let wrecked = (0..24)
            .flat_map(|y| (0..24).map(move |x| Point { x, y }))
            .filter(|&p| {
                generated
                    .map
                    .at(p)
                    .and_then(|c| c.furniture)
                    .is_some_and(|f| f.id == "f_wreckage")
            })
            .count();
        assert!(wrecked > 0);
    }
}
