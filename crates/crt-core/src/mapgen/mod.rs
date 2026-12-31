//! Seeded tiles, loose items and monster spawns from a single-level JSON mapgen object.

pub mod annotations;
mod builtin;
pub(crate) use builtin::{builtin_section, open_ground, scenario_section};
mod cargo;
mod convoy;
mod encounters;
mod extras;
mod firearms;
mod groups;
pub use extras::{MapExtra, Surroundings};
pub use firearms::FoundFirearm;
pub(crate) use firearms::GunModifier;
pub(crate) use item_state::FoundPiece;
pub use item_state::FoundState;
mod item_groups;
mod item_state;
mod known;
mod library;
mod loot;
mod monster_placement;
mod neighbors;
mod nested;
mod paint;
mod palette;
mod predecessor;
mod radiation;
mod region;
mod scenario;
pub(crate) use scenario::{late_section, LabRules};
#[cfg(feature = "lua")]
mod scripted;
mod sites;
mod slimepit;
pub(crate) mod spawn;
pub(crate) mod spawn_rates;
mod start;
mod tunnels;
pub(crate) mod weights;

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use unicode_segmentation::UnicodeSegmentation;

use crate::{random::Random, Catalog, Map, Point};
pub(crate) use groups::{FirstDay, MonsterGroups};
pub(crate) use item_groups::ItemGroups;
pub use item_groups::ItemSource;
pub(crate) use item_groups::Outputs;
use known::Known;
pub use library::MapLibrary;
use loot::{ItemPlacement, LootPlacement};
use monster_placement::MonsterPlacement;
pub use neighbors::Neighbors;
pub(crate) use palette::{validate_palettes, NamedPalette, Palette};
pub(crate) use region::{Region, RegionSettings};
pub(crate) use sites::RECORDS as SITE_RECORDS;
pub use sites::{SiteCatalog, SiteFloor, SiteSection, SiteStairs, SiteStart};
pub use slimepit::SlimePit;
use spawn::SpawnRule;
pub use spawn::{Spawn, SpawnKind};
pub(crate) use tunnels::linear_id;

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
    #[derive(Clone, Copy, Eq, PartialEq)]
    enum Visit {
        New,
        Open,
        Done,
    }
    let ids: Vec<_> = entries.keys().collect();
    let table: Vec<_> = entries.values().collect();
    let mut states = vec![Visit::New; ids.len()];
    let mut pending = Vec::new();
    for root in 0..ids.len() {
        pending.push((root, false));
        while let Some((at, exit)) = pending.pop() {
            if exit {
                states[at] = Visit::Done;
            } else if states[at] != Visit::Done {
                ensure!(
                    states[at] == Visit::New,
                    "{name} cycle involving {}",
                    ids[at]
                );
                states[at] = Visit::Open;
                pending.push((at, true));
                // The caller reports an unknown id, or permits it.
                let known = edges(table[at]).filter_map(|id| ids.binary_search(&id).ok());
                pending.extend(known.map(|id| (id, false)));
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
    #[serde(skip)]
    validated: palette::Verified,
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
    fn validate(self, size: Option<(u16, u16)>, catalog: Known) -> Result<()> {
        match self {
            Self::Direct(kind, rule) => rule.validate(kind, size, catalog),
            Self::Items(rule) => rule.validate(size, catalog),
            Self::Loot(rule) => rule.validate(size.context("loot requires coordinates")?, catalog),
            Self::Monsters(rule) => rule.validate(size, &catalog),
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
        let validated = self.validated.matches(catalog.id);
        if !validated {
            for (i, rule) in self.coordinate_rules().enumerate() {
                rule.validate(Some((width, height)), catalog.into())
                    .with_context(|| format!("invalid coordinate placement {}", i + 1))?;
            }
        }
        let fill = self
            .fill_ter
            .as_deref()
            .filter(|&id| id != "t_null")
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
                if !validated {
                    palette::check_key(key)?;
                }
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
        if !validated {
            self.validated.record(catalog.id);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A group may use another one twice and may name an unknown id, which the
    /// caller reports. Only a way back to itself is a cycle, also a far one.
    #[test]
    fn only_a_way_back_is_a_cycle() {
        let check = |rows: &[(&str, &[&str])]| {
            let owned = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
            let rows = rows.iter().map(|&(id, used)| (id.to_owned(), owned(used)));
            check_cycles("test", &rows.collect(), |used: &Vec<_>| used.iter())
                .map_err(|e| e.to_string())
        };
        assert_eq!(
            check(&[("a", &["b", "c"]), ("b", &["c", "c", "?"]), ("c", &[])]),
            Ok(())
        );
        let own = check(&[("a", &[]), ("b", &["a", "b"])]);
        assert_eq!(own.unwrap_err(), "test cycle involving b");
        let far = check(&[("a", &["b"]), ("b", &["c"]), ("c", &["d"]), ("d", &["b"])]);
        assert_eq!(far.unwrap_err(), "test cycle involving b");
    }

    /// What: cached `MapSpec` and `Palette` validation skips repeat checks on
    /// the same `Catalog::id`, never caches failures, and re-validates on a
    /// different catalog. Why: ensures one-time validation optimization keeps
    /// validation errors intact across distinct catalogs. How: build an
    /// invalid spec twice, a valid spec twice on `checkout::data()`, then
    /// rebuild the valid spec against a freshly loaded minimal catalog that
    /// lacks the referenced terrain.
    #[test]
    fn cached_validation_rejects_bad_spec_and_revalidates_new_catalog() {
        let catalog = crate::catalog::checkout::data();
        let bad: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": ["."],
            "terrain": { ".": "t_does_not_exist" }
        }))
        .unwrap();
        assert!(bad.build_populated(catalog, 1).is_err());
        assert!(!bad.validated.matches(catalog.id));
        assert!(bad.build_populated(catalog, 1).is_err());

        let good: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [".#"],
            "terrain": { ".": "t_floor", "#": "t_wall" }
        }))
        .unwrap();
        let first = good.build_populated(catalog, 7).unwrap();
        assert!(good.validated.matches(catalog.id));
        assert!(good.palette.validated_for(catalog.id));
        let second = good.build_populated(catalog, 7).unwrap();
        assert_eq!(first.spawns, second.spawns);
        assert_eq!(first.map.width(), second.map.width());
        assert_eq!(
            first.map.at(Point { x: 1, y: 0 }).unwrap().terrain.id,
            second.map.at(Point { x: 1, y: 0 }).unwrap().terrain.id
        );

        let dir = std::env::temp_dir().join(format!(
            "crt-mapgen-reval-{}-{}",
            std::process::id(),
            catalog.id
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("ter.json"),
            r#"[{"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2}]"#,
        )
        .unwrap();
        let other = Catalog::load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_ne!(other.id, catalog.id);
        assert!(good.build_populated(&other, 7).is_err());
    }

    /// What: `fill_ter: "t_null"` leaves background fill empty instead of
    /// failing with `unknown terrain t_null`. Why: BN `src/mapgen/mapgen.cpp`
    /// treats `t_null` as no fill (used by `MagicalNights/worldgen/orc_camp.json`).
    /// How: build one spec where all cells map to terrain and one where a cell
    /// omits terrain with `fill_ter: "t_null"`.
    #[test]
    fn fill_ter_t_null_acts_as_no_background_fill() {
        let catalog = crate::catalog::checkout::data();
        let complete: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [".#"],
            "fill_ter": "t_null",
            "terrain": { ".": "t_floor", "#": "t_wall" }
        }))
        .unwrap();
        let built = complete.build_populated(catalog, 1).unwrap();
        assert_eq!(
            built.map.at(Point { x: 0, y: 0 }).unwrap().terrain.id,
            "t_floor"
        );
        let missing: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [". "],
            "fill_ter": "t_null",
            "terrain": { ".": "t_floor" }
        }))
        .unwrap();
        assert!(missing.build_populated(catalog, 1).is_err());
    }
}
