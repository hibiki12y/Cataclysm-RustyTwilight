//! BN overlay maps. Only admit a chunk after every weighted variant and every
//! used palette key can be resolved. Cyclic or context-dependent chunks never
//! enter the table and therefore cannot be selected by a lucky seed.

mod rooms;

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

use super::paint::{index, points, rotate, Canvas, Paint, Size, Tile};
use super::spawn::{defaulted, Range, SpawnRolls};
use super::start::{self, Fixture};
use super::weights::{weighted_ids, Weighted};
use super::{annotations, palette, GeneratedMap, MapSpec, Palette, Streams};
use crate::{overmap::SECTOR_SIZE, random::Random, Catalog, Map, Point};

const MAX_DEPTH: usize = 16;
type Chunks = BTreeMap<String, Arc<Weighted<Template>>>;
type Pending = BTreeMap<String, Option<Vec<(Template, u32)>>>;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Nest {
    #[serde(deserialize_with = "weighted_ids")]
    chunks: Weighted<String>,
    x: Option<Range>,
    y: Option<Range>,
    rotation: Option<Range>,
    #[serde(default, deserialize_with = "defaulted::<_, 1>")]
    repeat: Option<Range>,
    #[serde(rename = "//")]
    _comment: Option<String>,
}

impl Nest {
    fn position(&self, at: Option<Point>) -> Option<(Range, Range)> {
        match (at, self.x, self.y) {
            (Some(p), None, None) => Some((Range::Fixed(p.x), Range::Fixed(p.y))),
            (None, Some(x), Some(y)) => Some((x, y)),
            _ => None,
        }
    }

    fn fits(&self, at: Option<Point>, size: Size, chunks: &Chunks, clip: bool) -> bool {
        let Some((x, y)) = self.position(at) else {
            return false;
        };
        if x.check_axis("x", size.0).is_err() || y.check_axis("y", size.1).is_err() {
            return false;
        }
        let valid = |axis: Range, length, limit| {
            let end = axis.bounds().1;
            end.checked_add(length)
                .is_some_and(|v| clip || (v <= limit && end % SECTOR_SIZE + length <= SECTOR_SIZE))
        };
        let (min, max) = self.rotation.unwrap_or(Range::Fixed(0)).bounds();
        max <= 4
            && self.chunks.values().all(|id| {
                id == "null"
                    || chunks.get(id).is_some_and(|variants| {
                        variants.values().all(|v| {
                            (min..=max).all(|rotation| {
                                let (w, h) = v.size;
                                let (w, h) = if rotation % 2 == 0 { (w, h) } else { (h, w) };
                                valid(x, w, size.0) && valid(y, h, size.1)
                            })
                        })
                    })
            })
    }
}

#[derive(Debug, Deserialize)]
struct Operations {
    rotation: Option<Range>,
    #[serde(default)]
    place_nested: Vec<Nest>,
    #[serde(flatten)]
    paint: Paint,
}

#[derive(Debug)]
pub(super) struct Template {
    size: Size,
    spec: MapSpec,
    ops: Operations,
    fixtures: Vec<Fixture>,
    placed: Vec<annotations::Placed>,
    radiation: Vec<super::radiation::Stroke>,
    pub(super) clip: bool,
    damage: Vec<rooms::Damage>,
}

impl Template {
    /// Extract the extra layers before decoding the ordinary MapSpec. Keeping
    /// them separate preserves the strict standalone format used in missions.
    pub(super) fn read(mut value: Value, root_size: Option<Size>, projected: bool) -> Option<Self> {
        let radiation = if projected {
            super::radiation::take(&mut value)?
        } else {
            Vec::new()
        };
        let fixtures = if projected {
            start::project(&mut value)?
        } else {
            Default::default()
        };
        let object = value.as_object_mut()?;
        object.remove("//");
        let declared = object.remove("mapgensize");
        if root_size.is_some() != declared.is_none()
            || root_size.is_none() && object.contains_key("fill_ter")
        {
            return None;
        }
        let mut extras = BTreeMap::new();
        if let Some(symbols) = object.remove("nested") {
            if !symbols.is_object() {
                return None;
            }
            extras.insert("nested".to_owned(), symbols);
        }
        let mut ops = serde_json::Map::new();
        for name in [
            "rotation",
            "set",
            "place_terrain",
            "place_furniture",
            "place_nested",
        ] {
            if let Some(layer) = object.remove(name) {
                ops.insert(name.to_owned(), layer);
            }
        }
        let ops: Operations = serde_json::from_value(Value::Object(ops)).ok()?;
        if !projected && ops.paint.has_traps() {
            return None;
        }
        if ops.rotation.is_some_and(|r| r.bounds().1 > 4) {
            return None;
        }
        let has_rows = object.contains_key("rows");
        object
            .entry("rows")
            .or_insert_with(|| Value::Array(Vec::new()));
        let mut spec: MapSpec = serde_json::from_value(value).ok()?;
        spec.palette.overlays(extras);
        let size = if let Some(dimensions) = declared {
            let size: Size = serde_json::from_value(dimensions).ok()?;
            if size.0 == 0 || size.1 == 0 || size.0 > SECTOR_SIZE || size.1 > SECTOR_SIZE {
                return None;
            }
            size
        } else if has_rows {
            spec.dimensions().ok()?
        } else {
            spec.fill_ter.as_ref()?;
            root_size?
        };
        if has_rows
            && (usize::from(size.1) != spec.rows.len()
                || spec
                    .rows
                    .iter()
                    .any(|row| row.graphemes(true).count() != usize::from(size.0)))
        {
            return None;
        }
        spec.palette.fixtures = fixtures.symbols;
        spec.palette.placed = fixtures.placed.symbols;
        Some(Self {
            size,
            spec,
            ops,
            fixtures: fixtures.coordinates,
            placed: fixtures.placed.coordinates,
            radiation,
            clip: false,
            damage: Vec::new(),
        })
    }

    pub(super) fn omit_external_rows(&mut self) {
        let height = self.size.1;
        self.spec.place_loot.retain(|rule| !rule.below(height));
        self.fixtures.retain(|fixture| !fixture.below(height));
    }

    pub(super) fn size(&self) -> Size {
        self.size
    }

    /// An unrotated section may still supply the building's floors and
    /// fixed stairs when a decorative room has unsupported nested pieces.
    pub(super) fn into_base(self) -> Option<MapSpec> {
        (self.size == (SECTOR_SIZE, SECTOR_SIZE)
            && self.ops.rotation.is_none()
            && self.ops.paint.is_empty()
            && !self.spec.rows.is_empty())
        .then_some(self.spec)
    }

    /// Preflight all alternatives, including the ones on a zero-chance spawn.
    fn supported(
        &self,
        catalog: &Catalog,
        chunks: &Chunks,
        palettes: &BTreeMap<String, Palette>,
    ) -> bool {
        let Some(keys) = self.spec.palette.all_overlays(palettes) else {
            return false;
        };
        if self
            .fixtures
            .iter()
            .any(|f| f.check(Some(self.size), catalog).is_err())
            || self.radiation.iter().any(|s| s.check(self.size).is_err())
            || self.ops.paint.check(self.size, catalog).is_err()
            || self.spec.palette.validate(catalog).is_err()
            || self
                .spec
                .fill_ter
                .as_ref()
                .is_some_and(|id| catalog.terrain(id).is_none())
            || self
                .spec
                .coordinate_rules()
                .any(|piece| piece.validate(Some(self.size), catalog).is_err())
            || !self
                .ops
                .place_nested
                .iter()
                .all(|nest| nest.fits(None, self.size, chunks, self.clip))
        {
            return false;
        }
        for (y, row) in self.spec.rows.iter().enumerate() {
            for (x, key) in row.graphemes(true).enumerate() {
                if palette::check_key(key).is_err() {
                    return false;
                }
                if let Some(rules) = keys.get(key) {
                    let at = Point {
                        x: x as u16,
                        y: y as u16,
                    };
                    if !rules.as_ref().is_some_and(|rules| {
                        rules
                            .iter()
                            .all(|rule| rule.fits(Some(at), self.size, chunks, false))
                    }) {
                        return false;
                    }
                }
            }
        }
        true
    }
}

#[derive(Default, Debug)]
pub(super) struct Library {
    pending: Pending,
    wing_pending: Pending,
    wing: Chunks,
    chunks: Chunks,
    pub(super) palettes: Option<BTreeMap<String, Palette>>,
    pub(super) snippets: annotations::Snippets,
}

impl Library {
    pub(super) fn add(&mut self, id: &str, value: Value, weight: u32) {
        if self.palettes.is_some() && rooms::extended(id) {
            Self::insert(&mut self.wing_pending, id, weight, || {
                rooms::read(value.clone())
            });
        }
        Self::insert(&mut self.pending, id, weight, || {
            Template::read(value, None, self.palettes.is_some())
        });
    }

    fn insert(
        pending: &mut Pending,
        id: &str,
        weight: u32,
        read: impl FnOnce() -> Option<Template>,
    ) {
        let slot = pending
            .entry(id.to_owned())
            .or_insert_with(|| Some(Vec::new()));
        if let Some(variants) = slot {
            if let Some(template) = read() {
                variants.push((template, weight));
            } else {
                // Do not change the distribution by dropping just one variant.
                *slot = None;
            }
        }
    }

    pub(super) fn finish(&mut self, catalog: &Catalog) {
        if let Some(palettes) = &mut self.palettes {
            palettes.retain(|_, palette| palette.validate(catalog).is_ok());
        }
        let palettes = self.palettes.as_ref().unwrap_or(&catalog.palettes);
        Self::resolve(
            catalog,
            palettes,
            &mut self.chunks,
            std::mem::take(&mut self.pending),
        );
        if !self.wing_pending.is_empty() {
            // Keep the standard table frozen for earlier campaign revisions.
            self.wing = self.chunks.clone();
            Self::resolve(
                catalog,
                palettes,
                &mut self.wing,
                std::mem::take(&mut self.wing_pending),
            );
        }
    }

    fn resolve(
        catalog: &Catalog,
        palettes: &BTreeMap<String, Palette>,
        chunks: &mut Chunks,
        pending: Pending,
    ) {
        let mut pending = pending
            .into_iter()
            .filter_map(|(id, variants)| Some((id, variants?)))
            .collect::<Vec<_>>();
        for _ in 0..MAX_DEPTH {
            let mut next = Vec::new();
            let mut ready = Vec::new();
            for (id, variants) in pending {
                if variants
                    .iter()
                    .all(|(t, _)| t.supported(catalog, chunks, palettes))
                {
                    ready.push((
                        id,
                        Arc::new(Weighted::from_counts(variants).expect("positive chunk weights")),
                    ));
                } else {
                    next.push((id, variants));
                }
            }
            if ready.is_empty() {
                break;
            }
            chunks.extend(ready);
            pending = next;
        }
    }

    /// Project only the available side rooms of a laboratory. Keep the
    /// outer walls, paths and all independent encounters in the parent.
    pub(super) fn security_projection(&self, root: &mut Template) {
        root.ops
            .place_nested
            .retain(|n| n.fits(None, root.size, &self.chunks, root.clip));
    }

    pub(super) fn supports(&self, catalog: &Catalog, root: &Template) -> bool {
        root.supported(
            catalog,
            &self.chunks,
            self.palettes.as_ref().unwrap_or(&catalog.palettes),
        )
    }

    pub(super) fn generate<'a>(
        &self,
        root: &Template,
        catalog: &'a Catalog,
        seed: u64,
    ) -> Result<(GeneratedMap<'a>, u16)> {
        self.generate_with(root, catalog, seed, &self.chunks)
    }

    pub(super) fn generate_wing<'a>(
        &self,
        mut root: Template,
        catalog: &'a Catalog,
        seed: u64,
    ) -> Result<(GeneratedMap<'a>, u16)> {
        // The western corridor extends past its independent 24×24 section.
        root.clip = true;
        for n in &root.ops.place_nested {
            if !n.fits(None, root.size, &self.wing, root.clip) {
                anyhow::bail!("unavailable security room {:?}", n);
            }
        }
        ensure!(
            root.supported(
                catalog,
                &self.wing,
                self.palettes
                    .as_ref()
                    .context("missing projected palettes")?
            ),
            "missing security room dependencies"
        );
        self.generate_with(&root, catalog, seed, &self.wing)
    }

    fn generate_with<'a>(
        &self,
        root: &Template,
        catalog: &'a Catalog,
        seed: u64,
        chunks: &Chunks,
    ) -> Result<(GeneratedMap<'a>, u16)> {
        let (width, height) = root.size;
        let area = usize::from(width) * usize::from(height);
        let mut run = Run {
            chunks,
            palettes: self.palettes.as_ref().unwrap_or(&catalog.palettes),
            rng: Random(seed),
            radiation: Random(seed ^ 0x7261_6469_6174_696f),
            radiation_budget: 1 << 20,
            fixtures: Random(seed ^ 0x6669_7874_7572_6501),
            fields: start::FieldRolls {
                traps: Random(seed ^ 0x7472_6170_7300_0001),
                trap_attempts: 0,
                rng: Random(seed ^ 0x6669_656c_6473_0001),
                placements: Vec::new(),
            },
            notes: annotations::Rolls::new(seed, &self.snippets),
            depth: 0,
            streams: Streams::new(seed),
            rolls: SpawnRolls::default(),
            budget: 1 << 20,
        };
        run.reserve(area)?;
        let mut canvas = Canvas {
            catalog,
            size: root.size,
            tiles: vec![
                Tile {
                    radiation: 0,
                    blood: 0,
                    terrain: root
                        .spec
                        .fill_ter
                        .as_deref()
                        .and_then(|id| catalog.terrain(id)),
                    trap: None,
                    furniture: None
                };
                area
            ],
        };
        run.apply(root, &mut canvas)?;
        let traps = points(canvas.size)
            .zip(&canvas.tiles)
            .filter(|(_, tile)| !tile.terrain.is_some_and(|t| t.trap.is_some()))
            .filter_map(|(position, tile)| {
                Some(crate::TrapPlacement {
                    position,
                    id: tile.trap?,
                })
            })
            .collect();
        let mut radiation = crate::map::radiation::Radiation::default();
        for (p, tile) in points(root.size).zip(&canvas.tiles) {
            if tile.radiation != 0 {
                radiation.set(p, tile.radiation);
            }
        }
        let mut map = Map::from_cells(
            catalog,
            width,
            height,
            canvas
                .tiles
                .iter()
                .copied()
                .map(Tile::cell)
                .collect::<Result<_>>()?,
        );
        for (p, tile) in points(root.size).zip(&canvas.tiles) {
            if tile.blood > 0 {
                map.mark_blood(p, tile.blood);
            }
        }
        map.radiation = radiation;
        map.initial_fields = run.fields.placements;
        map.initial_traps = traps;
        run.rolls
            .spawns
            .retain(|s| catalog.spawn_enabled(s.kind, &s.id));
        map.resolve_region(&mut run.rng);
        map.annotate(Point { x: 0, y: 0 }, run.notes.finish());
        let turns = root
            .ops
            .rotation
            .unwrap_or(Range::Fixed(0))
            .pick(&mut run.rng);
        Ok((
            GeneratedMap {
                map,
                spawns: run.rolls.spawns,
            },
            turns,
        ))
    }
}

struct Run<'a> {
    chunks: &'a Chunks,
    palettes: &'a BTreeMap<String, Palette>,
    rng: Random,
    fixtures: Random,
    radiation: Random,
    radiation_budget: usize,
    fields: start::FieldRolls,
    notes: annotations::Rolls<'a>,
    depth: usize,
    streams: Streams,
    rolls: SpawnRolls,
    budget: usize,
}

impl Run<'_> {
    fn reserve(&mut self, n: usize) -> Result<()> {
        self.budget = self
            .budget
            .checked_sub(n)
            .context("nested mapgen expansion too large")?;
        Ok(())
    }

    fn apply(&mut self, template: &Template, canvas: &mut Canvas) -> Result<()> {
        let catalog = canvas.catalog;
        let spec = &template.spec;
        let (width, height) = canvas.size;
        let palette = spec
            .palette
            .prepare_layers(catalog, &mut self.rng, Some(self.palettes))?;
        template.ops.paint.background(
            canvas,
            &mut self.rng,
            &mut self.fields.traps,
            &mut self.budget,
        )?;
        for damage in &template.damage {
            damage.apply(canvas, &mut self.fields.rng, &mut self.budget)?;
        }
        for stroke in &template.radiation {
            stroke.apply(canvas, &mut self.radiation, &mut self.radiation_budget)?;
        }
        // BN sorts all objects by phase. Even explicit terrain must precede
        // the furniture from a row when a wall replaces the old furniture.
        for (at, key) in
            points(canvas.size).zip(spec.rows.iter().flat_map(|row| row.graphemes(true)))
        {
            let tile = &mut canvas.tiles[index(at, width)];
            palette.paint_terrain(
                catalog,
                key,
                &mut tile.terrain,
                &mut tile.furniture,
                &mut self.rng,
            )?;
        }
        template
            .ops
            .paint
            .terrain(canvas, &mut self.rng, &mut self.budget)?;
        let mut pieces = Vec::new();
        let mut nests = Vec::new();
        let mut fixtures = Vec::new();
        let mut placed = Vec::new();
        for (at, key) in
            points(canvas.size).zip(spec.rows.iter().flat_map(|row| row.graphemes(true)))
        {
            let tile = &mut canvas.tiles[index(at, width)];
            palette.paint_furniture(catalog, key, &mut tile.furniture, &mut self.rng)?;
            self.reserve(
                palette.pieces(key).len() + palette.nests(key).len() + palette.fixtures(key).len(),
            )?;
            fixtures.extend(palette.fixtures(key).iter().map(|&f| (Some(at), f)));
            placed.extend(palette.placed(key).iter().map(|&p| (Some(at), p)));
            for &piece in palette.pieces(key) {
                pieces.push((Some(at), piece));
            }
            for &nest in palette.nests(key) {
                nests.push((Some(at), nest));
            }
        }
        template
            .ops
            .paint
            .furniture(canvas, &mut self.rng, &mut self.budget)?;
        fixtures.extend(template.fixtures.iter().map(|f| (None, f)));
        for (at, fixture) in fixtures {
            fixture.apply(
                at,
                canvas,
                &mut self.fixtures,
                &mut self.rolls,
                &mut self.fields,
                &mut self.notes,
            )?;
        }
        placed.extend(template.placed.iter().map(|p| (None, p)));
        for (at, rule) in placed {
            self.notes.place(rule, at, canvas.size, self.depth > 0);
        }
        pieces.extend(spec.coordinate_rules().map(|rule| (None, rule)));
        if !pieces.is_empty() {
            // Monster groups probe the local, unrotated footprint before the
            // nested phase. All children share the same placement budgets.
            let cells = canvas
                .tiles
                .iter()
                .copied()
                .map(Tile::cell)
                .collect::<Result<_>>()?;
            let map = Map::from_cells(catalog, width, height, cells);
            for (at, piece) in pieces {
                piece.roll(at, &map, &mut self.streams, &mut self.rolls)?;
            }
        }
        nests.extend(template.ops.place_nested.iter().map(|n| (None, n)));
        for (at, rule) in nests {
            let (x, y) = rule.position(at).context("invalid nested location")?;
            let repeat = rule
                .repeat
                .unwrap_or(Range::Fixed(1))
                .pick(&mut self.rng)
                .max(1);
            self.reserve(usize::from(repeat))?;
            for _ in 0..repeat {
                let id = rule.chunks.pick(&mut self.rng);
                if id == "null" {
                    continue;
                }
                let clip = template.clip;
                let parent_fill = spec.fill_ter.as_deref().and_then(|id| catalog.terrain(id));
                let template = self.chunks[id].pick(&mut self.rng);
                let origin = Point {
                    x: x.pick(&mut self.rng),
                    y: y.pick(&mut self.rng),
                };
                // BN's nest() takes the rotation of the calling piece. The
                // rotation on a nested definition is not an extra turn.
                let turns = rule.rotation.unwrap_or(Range::Fixed(0)).pick(&mut self.rng);
                let size = template.size;
                let transform = |at| {
                    let p = rotate(at, size, turns);
                    Point {
                        x: origin.x + p.x,
                        y: origin.y + p.y,
                    }
                };
                self.reserve(usize::from(size.0) * usize::from(size.1))?;
                let inside = |p: Point| p.x < width && p.y < height;
                let mut child = Canvas {
                    catalog,
                    size,
                    tiles: points(size)
                        .map(|p| {
                            let q = transform(p);
                            if inside(q) {
                                canvas.tiles[index(q, width)]
                            } else {
                                Tile {
                                    radiation: 0,
                                    blood: 0,
                                    terrain: parent_fill,
                                    trap: None,
                                    furniture: None,
                                }
                            }
                        })
                        .collect(),
                };
                let start = self.rolls.spawns.len();
                let first_field = self.fields.placements.len();
                let first_note = self.notes.len();
                self.depth += 1;
                self.apply(template, &mut child)
                    .with_context(|| format!("nested map {id} at {origin:?}"))?;
                self.depth -= 1;
                for (p, tile) in points(size).zip(child.tiles) {
                    let q = transform(p);
                    if inside(q) {
                        canvas.tiles[index(q, width)] = tile;
                    }
                }
                for field in &mut self.fields.placements[first_field..] {
                    field.position = transform(field.position);
                }
                self.notes.relocate(first_note, |p| {
                    let p = transform(p);
                    inside(p).then_some(p)
                });
                for spawn in &mut self.rolls.spawns[start..] {
                    spawn.position = transform(spawn.position);
                }
                // The BN OMT is cropped after drawing all siblings. Only discard
                // placements beyond the complete grid, never wrap x into the next row.
                if clip {
                    // Earlier siblings are already in the parent's coordinates.
                    // Never test them against this child's smaller rectangle.
                    retain_new(&mut self.rolls.spawns, start, |s| inside(s.position));
                    retain_new(&mut self.fields.placements, first_field, |f| {
                        inside(f.position)
                    });
                }
            }
        }
        Ok(())
    }
}

fn retain_new<T>(items: &mut Vec<T>, start: usize, keep: impl Fn(&T) -> bool) {
    if start < items.len() {
        let mut index = 0;
        items.retain(|item| {
            index += 1;
            index <= start || keep(item)
        });
    }
}

/// BN rotates the generated OMT, not the source grid of sibling sections.
pub(super) fn rotate_section(result: &mut GeneratedMap, turns: u16) -> Result<()> {
    if turns % 4 == 0 {
        return Ok(());
    }
    let size = (SECTOR_SIZE, SECTOR_SIZE);
    ensure!(
        (result.map.width(), result.map.height()) == size,
        "rotation requires a complete section"
    );
    let cells = points(size)
        .map(|p| {
            result
                .map
                .at(rotate(p, size, 4 - turns % 4))
                .context("invalid rotation")
        })
        .collect::<Result<_>>()?;
    let mut traps = std::mem::take(&mut result.map.initial_traps);
    for trap in &mut traps {
        trap.position = rotate(trap.position, size, turns);
    }
    let mut fields = std::mem::take(&mut result.map.initial_fields);
    for field in &mut fields {
        field.position = rotate(field.position, size, turns);
    }
    let annotations = std::mem::take(&mut result.map.annotations).turn(size, turns);
    let radiation = result
        .map
        .radiation
        .transform(|p| Some(rotate(p, size, turns)));
    let mut rotated = Map::from_cells(result.map.catalog(), size.0, size.1, cells);
    for (p, level) in result.map.blood_stains() {
        rotated.mark_blood(rotate(p, size, turns), level);
    }
    result.map = rotated;
    result.map.radiation = radiation;
    result.map.initial_fields = fields;
    result.map.initial_traps = traps;
    result.map.annotations = annotations;
    for spawn in &mut result.spawns {
        spawn.position = rotate(spawn.position, size, turns);
    }
    Ok(())
}
