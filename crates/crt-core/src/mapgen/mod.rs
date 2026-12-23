//! Seeded tiles, loose items and monster spawns from a single-level JSON mapgen object.

mod convoy;
mod encounters;
mod firearms;
mod groups;
pub use firearms::FoundFirearm;
pub(crate) use firearms::GunModifier;
pub(crate) use item_state::FoundPiece;
pub use item_state::FoundState;
mod item_groups;
mod item_state;
mod library;
mod loot;
mod monster_placement;
mod nested;
mod paint;
mod palette;
mod radiation;
mod region;
mod sites;
mod spawn;
pub(crate) mod spawn_rates;
mod start;
pub(crate) mod weights;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use unicode_segmentation::UnicodeSegmentation;

use crate::{random::Random, Catalog, Map, Point};
pub(crate) use groups::MonsterGroups;
pub(crate) use item_groups::ItemGroups;
pub use item_groups::ItemSource;
pub use library::MapLibrary;
use loot::{ItemPlacement, LootPlacement};
use monster_placement::MonsterPlacement;
pub(crate) use palette::{validate_palettes, NamedPalette, Palette};
pub(crate) use region::{Region, RegionSettings};
pub use sites::{SiteCatalog, SiteFloor, SiteSection, SiteStairs, SiteStart};
use spawn::SpawnRule;
pub use spawn::{Spawn, SpawnKind};

/// Check every alternative before sampling, even one with a very small weight.
/// The caller verifies terminal ids. They need no outgoing edges here.
fn check_cycles<'a, T, I>(
    name: &str,
    entries: &'a BTreeMap<String, T>,
    edges: impl Fn(&'a T) -> I,
) -> Result<()>
where
    I: Iterator<Item = &'a String>,
{
    let mut complete = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    for root in entries.keys() {
        let mut pending = vec![(root, false)];
        while let Some((id, exit)) = pending.pop() {
            if exit {
                visiting.remove(id);
                complete.insert(id);
            } else if !complete.contains(id) {
                if let Some(entry) = entries.get(id) {
                    ensure!(visiting.insert(id), "{name} cycle involving {id}");
                    pending.push((id, true));
                    pending.extend(edges(entry).map(|id| (id, false)));
                }
            }
        }
    }
    Ok(())
}

/// A map and the placements requested by its mapgen record, before gameplay begins.
#[derive(Debug)]
pub struct GeneratedMap<'a> {
    pub map: Map<'a>,
    pub spawns: Vec<Spawn>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapSpec {
    pub rows: Vec<String>,
    pub fill_ter: Option<String>,
    #[serde(default)]
    place_item: Vec<SpawnRule>,
    #[serde(default)]
    place_monster: Vec<SpawnRule>,
    #[serde(default)]
    place_items: Vec<ItemPlacement>,
    #[serde(default)]
    place_loot: Vec<LootPlacement>,
    #[serde(default)]
    place_monsters: Vec<MonsterPlacement>,
    #[serde(flatten)]
    palette: Palette,
}

/// Every rule is validated before drawing, including rules on unused palette keys.
#[derive(Clone, Copy)]
enum Piece<'a> {
    Direct(SpawnKind, &'a SpawnRule),
    Items(&'a ItemPlacement),
    Loot(&'a LootPlacement),
    Monsters(&'a MonsterPlacement),
}

impl Piece<'_> {
    fn validate(self, size: Option<(u16, u16)>, catalog: &Catalog) -> Result<()> {
        match self {
            Self::Direct(kind, rule) => rule.validate(kind, size, catalog),
            Self::Items(rule) => rule.validate(size, catalog),
            Self::Loot(rule) => rule.validate(size.context("loot requires coordinates")?, catalog),
            Self::Monsters(rule) => rule.validate(size, catalog),
        }
    }

    fn roll(
        self,
        point: Option<Point>,
        map: &Map,
        streams: &mut Streams,
        out: &mut spawn::SpawnRolls,
    ) -> Result<()> {
        match self {
            Self::Direct(_, rule) => rule.roll(point, map.catalog(), &mut streams.direct, out),
            Self::Items(rule) => rule.roll(point, map.catalog(), &mut streams.items, out),
            Self::Loot(rule) => rule.roll(map.catalog(), &mut streams.items, out),
            Self::Monsters(rule) => rule.roll(point, map, &mut streams.monsters, out),
        }
    }
}

struct Streams {
    direct: Random,
    items: Random,
    monsters: Random,
}

impl Streams {
    fn new(seed: u64) -> Self {
        Self {
            direct: Random(seed ^ 0x7370_6177_6e73_0001),
            items: Random(seed ^ 0x6974_656d_7300_0001),
            monsters: Random(seed ^ 0x7061_636b_7300_0001),
        }
    }
}

impl MapSpec {
    fn coordinate_rules(&self) -> impl Iterator<Item = Piece<'_>> {
        self.place_item
            .iter()
            .map(|r| Piece::Direct(SpawnKind::Item, r))
            .chain(self.place_items.iter().map(Piece::Items))
            .chain(self.place_loot.iter().map(Piece::Loot))
            .chain(self.place_monsters.iter().map(Piece::Monsters))
            .chain(
                self.place_monster
                    .iter()
                    .map(|r| Piece::Direct(SpawnKind::Monster, r)),
            )
    }

    fn dimensions(&self) -> Result<(u16, u16)> {
        let height = u16::try_from(self.rows.len()).context("map too tall")?;
        let first = self.rows.first().context("map has no rows")?;
        let width = u16::try_from(first.graphemes(true).count()).context("map too wide")?;
        ensure!(width > 0, "empty map row");
        Ok((width, height))
    }

    /// Fixed maps and the original relay mission do not require a seed.
    pub fn build<'a>(&self, catalog: &'a Catalog) -> Result<Map<'a>> {
        self.build_seeded(catalog, 0)
    }

    pub fn build_seeded<'a>(&self, catalog: &'a Catalog, seed: u64) -> Result<Map<'a>> {
        Ok(self.build_populated(catalog, seed)?.map)
    }

    /// Use an independent stream so adding a spawn cannot change a terrain or furniture roll.
    pub fn build_populated<'a>(&self, catalog: &'a Catalog, seed: u64) -> Result<GeneratedMap<'a>> {
        let mut rng = Random(seed);
        let mut streams = Streams::new(seed);
        let (width, height) = self.dimensions()?;
        for (i, rule) in self.coordinate_rules().enumerate() {
            rule.validate(Some((width, height)), catalog)
                .with_context(|| format!("invalid coordinate placement {}", i + 1))?;
        }
        let fill = self
            .fill_ter
            .as_deref()
            .map(|id| {
                catalog
                    .terrain(id)
                    .with_context(|| format!("unknown terrain {id}"))
            })
            .transpose()?;
        let placements = self.palette.prepare(catalog, &mut rng)?;
        let mut cells = Vec::new();
        let mut pending = Vec::new();
        for (y, row) in self.rows.iter().enumerate() {
            let start = cells.len();
            for (x, key) in row.graphemes(true).enumerate() {
                palette::check_key(key)?;
                let pieces = placements.pieces(key);
                if !pieces.is_empty() {
                    pending.push((
                        Point {
                            x: u16::try_from(x).context("map too wide")?,
                            y: y as u16,
                        },
                        pieces,
                    ));
                }
                cells.push(
                    placements
                        .cell(catalog, key, fill, &mut rng)
                        .with_context(|| format!("map key {key:?} at ({x}, {y})"))?,
                );
            }
            ensure!(
                cells.len() - start == usize::from(width),
                "uneven map row at y={y}"
            );
        }
        // BN probes passability after painting the rows, before replacing regional templates.
        let mut map = Map::from_cells(catalog, width, height, cells);
        let mut rolls = spawn::SpawnRolls::default();
        for (point, pieces) in pending {
            for &piece in pieces {
                piece
                    .roll(Some(point), &map, &mut streams, &mut rolls)
                    .with_context(|| format!("placement at {point:?}"))?;
            }
        }
        for (i, rule) in self.coordinate_rules().enumerate() {
            rule.roll(None, &map, &mut streams, &mut rolls)
                .with_context(|| format!("coordinate placement {}", i + 1))?;
        }
        map.resolve_region(&mut rng);
        rolls
            .spawns
            .retain(|s| catalog.spawn_enabled(s.kind, &s.id));
        Ok(GeneratedMap {
            map,
            spawns: rolls.spawns,
        })
    }
}
