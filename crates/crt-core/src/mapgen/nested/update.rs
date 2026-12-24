//! BN's `update_mapgen`: the same operations as a map, painted over a finished section.

use anyhow::{Context, Result};
use serde::Deserialize;

use super::super::paint::{index, points, Canvas, Size, Tile};
use super::super::spawn::{defaulted, Range, SpawnRolls};
use super::super::{annotations, start, Streams};
use super::{Library, Run, Template};
use crate::{
    overmap::SECTOR_SIZE, random::Random, Catalog, Cell, FieldKind, FieldPlacement, GeneratedMap,
    Point, SpawnKind, TrapPlacement,
};

const ERASE: &str = "ERASE_ALL_BEFORE_PLACING_TERRAIN";
const SECTION: Size = (SECTOR_SIZE, SECTOR_SIZE);

/// A `place_fields` entry of an update. The projection of start maps keeps only some kinds,
/// but blood and gibs belong to extras.
#[derive(Debug, Deserialize)]
pub(in crate::mapgen) struct FieldRule {
    field: FieldKind,
    x: Range,
    y: Range,
    #[serde(default, deserialize_with = "defaulted::<_, 1>")]
    repeat: Option<Range>,
    #[serde(default = "one")]
    intensity: u8,
    #[serde(default)]
    age: u32,
}

fn one() -> u8 {
    1
}

/// The record of an `update_mapgen` id in the form that can be painted.
pub(in crate::mapgen) struct Update {
    template: Template,
    fields: Vec<FieldRule>,
    erase: bool,
}

impl Update {
    /// `None` if this port cannot draw every part of the record.
    pub(in crate::mapgen) fn read(mut value: serde_json::Value) -> Option<Self> {
        let object = value.as_object_mut()?;
        let flags: Vec<String> = match object.remove("flags") {
            Some(flags) => serde_json::from_value(flags).ok()?,
            None => Vec::new(),
        };
        if flags.iter().any(|flag| flag != ERASE) {
            return None;
        }
        let fields: Vec<FieldRule> = match object.remove("place_fields") {
            Some(fields) => serde_json::from_value(fields).ok()?,
            None => Vec::new(),
        };
        if fields.iter().any(|f| {
            f.x.check_axis("x", SECTION.0).is_err() || f.y.check_axis("y", SECTION.1).is_err()
        }) {
            return None;
        }
        if !object.contains_key("rows") {
            // Only the reader asks for it. The canvas starts from the finished map.
            object.entry("fill_ter").or_insert_with(|| "t_dirt".into());
        }
        Some(Self {
            template: Template::read(value, Some(SECTION), true)?,
            fields,
            erase: flags.iter().any(|flag| flag == ERASE),
        })
    }
}

impl Library {
    /// Paint `update` over a finished section, as BN's `update_map` does on a map that faces
    /// north. The spawns of `base` come first, so its monsters keep their order.
    pub(in crate::mapgen) fn overlay<'a>(
        &self,
        update: &Update,
        catalog: &'a Catalog,
        base: &GeneratedMap<'a>,
        seed: u64,
    ) -> Result<Option<GeneratedMap<'a>>> {
        let root = &update.template;
        if !self.supports(catalog.into(), root)
            || base.map.width() != SECTION.0
            || base.map.height() != SECTION.1
        {
            return Ok(None);
        }
        let chunks = |id: &str| self.chunk(catalog, id);
        let mut run = Run {
            place: Default::default(),
            chunks: &chunks,
            palettes: self.palettes(catalog),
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
            // Vehicles of the root count as those of a nested map. BN never places them from
            // the vehicle table of a map id.
            depth: 1,
            streams: Streams::new(seed),
            rolls: SpawnRolls::default(),
            budget: 1 << 20,
        };
        let before = points(SECTION)
            .map(|p| base.map.at(p).context("incomplete base map"))
            .collect::<Result<Vec<_>>>()?;
        let mut canvas = Canvas {
            catalog,
            size: SECTION,
            tiles: points(SECTION)
                .zip(&before)
                .map(|(p, cell)| Tile {
                    radiation: base.map.initial_radiation(p).unwrap_or(0),
                    blood: 0,
                    terrain: Some(cell.terrain),
                    trap: None,
                    furniture: cell.furniture,
                })
                .collect(),
        };
        run.reserve(canvas.tiles.len())?;
        run.apply(root, &mut canvas)?;

        let mut map = base.map.clone();
        let mut spawns = base.spawns.clone();
        for (p, old) in points(SECTION).zip(&before) {
            let tile = canvas.tiles[index(p, SECTION.0)];
            let terrain = tile.terrain.context("undefined terrain")?;
            let changed = terrain.id != old.terrain.id;
            let wall = changed && terrain.flags.contains("WALL");
            let erased = changed && update.erase;
            let mut furniture = tile.furniture;
            // The update's own furniture comes after the ground, so it stays.
            if (wall || erased) && furniture.map(|f| &f.id) == old.furniture.map(|f| &f.id) {
                furniture = None;
            }
            if erased || wall && !terrain.flags.contains("PLACE_ITEM") {
                spawns.retain(|s| s.kind != SpawnKind::Item || s.position != p);
            }
            if erased {
                map.initial_traps.retain(|t| t.position != p);
                map.initial_fields.retain(|f| f.position != p);
                map.annotations =
                    std::mem::take(&mut map.annotations).relocate(|at| (at != p).then_some(at));
            }
            if changed && terrain.trap.is_some() {
                map.initial_traps.retain(|t| t.position != p);
            }
            map.rebuild_tile(p, Cell { terrain, furniture });
            map.radiation.set(p, tile.radiation);
            if tile.blood > 0 {
                map.mark_blood(p, tile.blood);
            }
            if let Some(id) = tile.trap.filter(|_| terrain.trap.is_none()) {
                map.initial_traps.retain(|t| t.position != p);
                map.initial_traps.push(TrapPlacement { position: p, id });
            }
        }
        // The base has no regional placeholders left, so only new squares draw.
        map.resolve_region(&mut run.rng);
        map.initial_fields.append(&mut run.fields.placements);
        map.initial_fields
            .extend(place_fields(&update.fields, seed));
        map.annotate(Point { x: 0, y: 0 }, run.notes.finish());
        run.rolls
            .spawns
            .retain(|s| catalog.spawn_enabled(s.kind, &s.id));
        spawns.append(&mut run.rolls.spawns);
        Ok(Some(GeneratedMap { map, spawns }))
    }
}

fn place_fields(rules: &[FieldRule], seed: u64) -> Vec<FieldPlacement> {
    let mut rng = Random(seed ^ 0x6578_6669_656c_6473);
    let mut placed = Vec::new();
    for rule in rules {
        // BN takes at least one.
        let repeat = rule.repeat.unwrap_or(Range::Fixed(1)).pick(&mut rng).max(1);
        for _ in 0..repeat {
            let position = Point {
                x: rule.x.pick(&mut rng),
                y: rule.y.pick(&mut rng),
            };
            placed.push(FieldPlacement {
                position,
                kind: rule.field,
                intensity: rule.intensity.clamp(1, 3),
                age: rule.age,
            });
        }
    }
    placed
}
