//! BN's map extras: the record types, the tables of the region and the choice for one finished
//! section. BN rolls after the map of a tile is drawn (`map::generate`).
//!
//! An extra either paints an `update_mapgen` record (`nested/update.rs`) or calls a builder of
//! [`FUNCTIONS`].

mod nature;
mod wrecks;

use std::collections::BTreeMap;

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

use super::library::{Body, MapLibrary};
use super::nested::{self, Update};
use super::weights::Weighted;
use super::GeneratedMap;
use crate::annotations::Snippets;
use crate::catalog::optional::Row;
use crate::{random::Random, vehicles::VehicleCatalog, world::gates, Catalog, Point, Wave};

const CHOICE_STREAM: u64 = 0x6d61_7065_7874_7261;

/// The extra that BN's mapgen would roll for one finished section.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MapExtra {
    pub id: String,
    pub seed: u64,
}

/// What lies around a region, in the order north, east, south, west.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Surroundings {
    /// The sides of this region that a road leaves. The neighbor has the same road.
    pub roads: [bool; 4],
    /// The neighbors that are wilderness. CRT has no forest region; wilderness stands for
    /// BN's forests and fields.
    pub forest: [bool; 4],
    pub gates: [Option<Point>; 4],
}

/// What a builder of a function extra sees and changes. It gets a copy of the map, which is
/// dropped if it returns false.
#[allow(dead_code)] // The builders of the next packages read it.
pub(in crate::mapgen) struct Site<'m, 'a> {
    pub catalog: &'a Catalog,
    pub generated: &'m mut GeneratedMap<'a>,
    pub rng: Random,
    pub around: Surroundings,
    pub wave: Wave,
}

impl<'a> Site<'_, 'a> {
    /// The vehicles that this game knows.
    fn vehicles(&self) -> Result<&'a VehicleCatalog> {
        Ok(self.catalog.vehicle_catalog()?.of_wave(Some(self.wave)))
    }
}

type Builder = for<'m, 'a> fn(&mut Site<'m, 'a>) -> Result<bool>;

/// A function extra of BN. `build` carries the gate of the package that wrote the builder, so
/// that a builder that comes later does not change the maps of a running campaign.
struct Function {
    name: &'static str,
    build: Option<(u16, Builder)>,
}

const fn wrecks(name: &'static str, build: Builder) -> Function {
    Function {
        name,
        build: Some((gates::W_EXTRAS_WRECKS, build)),
    }
}

const fn nature(name: &'static str, build: Builder) -> Function {
    Function {
        name,
        build: Some((gates::W_EXTRAS_NATURE, build)),
    }
}

/// BN's `builtin_functions` without `mx_null`, which has the method `null`.
const FUNCTIONS: &[Function] = &[
    // The builders of w-extras-wrecks.
    wrecks("mx_roadworks", wrecks::roadworks),
    wrecks("mx_mayhem", wrecks::mayhem),
    wrecks("mx_roadblock", wrecks::roadblock),
    wrecks("mx_bandits_block", wrecks::bandits_block),
    wrecks("mx_minefield", wrecks::minefield),
    wrecks("mx_supplydrop", wrecks::supplydrop),
    wrecks("mx_helicopter", wrecks::helicopter),
    wrecks("mx_aircraft", wrecks::aircraft),
    wrecks("mx_casings", wrecks::casings),
    wrecks("mx_looters", wrecks::looters),
    wrecks("mx_corpses", wrecks::corpses),
    // The builders of w-extras-nature.
    nature("mx_crater", nature::crater),
    nature("mx_portal", nature::portal),
    nature("mx_portal_in", nature::portal_in),
    nature("mx_house_spider", nature::house_spider),
    nature("mx_house_wasp", nature::house_wasp),
    nature("mx_spider", nature::spider),
    nature("mx_shia", nature::shia),
    nature("mx_jabberwock", nature::jabberwock),
    nature("mx_grove", nature::grove),
    nature("mx_shrubbery", nature::shrubbery),
    nature("mx_clearcut", nature::clearcut),
    nature("mx_pond", nature::pond),
    nature("mx_clay_deposit", nature::clay_deposit),
    nature("mx_dead_vegetation", nature::dead_vegetation),
    nature("mx_point_dead_vegetation", nature::point_dead_vegetation),
    nature("mx_burned_ground", nature::burned_ground),
    nature("mx_point_burned_ground", nature::point_burned_ground),
    nature("mx_grave", nature::grave),
];

fn builder(table: &[Function], name: &str, wave: Wave) -> Option<Builder> {
    let (gate, build) = table.iter().find(|f| f.name == name)?.build?;
    wave.reaches(gate).then_some(build)
}

fn run_function<'a>(
    build: Builder,
    catalog: &'a Catalog,
    base: &GeneratedMap<'a>,
    seed: u64,
    around: Surroundings,
    wave: Wave,
) -> Result<Option<GeneratedMap<'a>>> {
    let mut generated = GeneratedMap {
        map: base.map.clone(),
        spawns: base.spawns.clone(),
    };
    let mut site = Site {
        catalog,
        generated: &mut generated,
        rng: Random(seed),
        around,
        wave,
    };
    Ok(build(&mut site)?.then_some(generated))
}

#[derive(Clone, Debug)]
enum Kind {
    Nothing,
    Function(String),
    Update(String),
}

#[derive(Clone, Debug, Default)]
struct Group {
    chance: u32,
    weights: BTreeMap<String, u32>,
}

#[derive(Clone, Debug, Default)]
struct Terrain {
    extras: Option<String>,
    parent: Option<String>,
}

/// Tables of BN's map extras for the region "default".
#[derive(Debug, Default)]
pub(super) struct Extras {
    kinds: BTreeMap<String, Kind>,
    groups: BTreeMap<String, Group>,
    terrain: BTreeMap<String, Terrain>,
    updates: BTreeMap<String, Body>,
    /// The labels of `mx_grave`.
    snippets: Snippets,
}

#[derive(Deserialize)]
struct GroupRow {
    #[serde(default)]
    chance: Option<i64>,
    #[serde(default)]
    extras: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct TerrainRow {
    id: Option<Value>,
    #[serde(rename = "abstract")]
    base: Option<String>,
    #[serde(rename = "copy-from")]
    parent: Option<String>,
    extras: Option<String>,
}

fn count(name: &str, value: i64) -> Result<u32> {
    ensure!(value >= 0, "negative {name}");
    Ok(u32::try_from(value.min(i64::from(u32::MAX)))?)
}

impl Extras {
    pub(super) fn add_snippet(&mut self, row: &Value) {
        self.snippets.add(row);
    }

    /// A later `default` region replaces the table as a whole.
    fn add_region(&mut self, row: &Value) -> Result<()> {
        if row["id"] != "default" {
            return Ok(());
        }
        self.groups.clear();
        self.merge(&row["map_extras"])
    }

    fn add_overlay(&mut self, row: &Value) -> Result<()> {
        let applies = row["regions"]
            .as_array()
            .is_some_and(|r| r.iter().any(|id| id == "all" || id == "default"));
        if applies {
            self.merge(&row["map_extras"])?;
        }
        Ok(())
    }

    /// BN's `load_map_extras`: `chance` only if present, each weight added or replaced.
    fn merge(&mut self, groups: &Value) -> Result<()> {
        for (name, value) in groups.as_object().into_iter().flatten() {
            if name.starts_with("//") {
                continue;
            }
            let row = GroupRow::deserialize(value)?;
            let group = self.groups.entry(name.clone()).or_default();
            if let Some(chance) = row.chance {
                group.chance = u32::try_from(chance.clamp(0, i64::from(u32::MAX)))?;
            }
            for (id, weight) in row.extras {
                if id.starts_with("//") {
                    continue;
                }
                let weight = weight
                    .as_i64()
                    .with_context(|| format!("invalid extra weight for {id}"))?;
                group.weights.insert(id, count("extra weight", weight)?);
            }
        }
        Ok(())
    }

    fn add_kind(&mut self, row: &Value) -> Result<()> {
        let id = crate::catalog::optional::id(row)?.to_owned();
        let generator = &row["generator"];
        if generator.is_null() {
            let copied = row["copy-from"]
                .as_str()
                .and_then(|from| self.kinds.get(from))
                .cloned();
            self.kinds.insert(id, copied.unwrap_or(Kind::Nothing));
            return Ok(());
        }
        let name = || match generator["generator_id"].as_str() {
            Some(name) => Ok(name.to_owned()),
            None => Err(anyhow::anyhow!("map extra {id}: missing generator_id")),
        };
        let kind = match generator["generator_method"].as_str() {
            None | Some("null" | "mapgen") => Kind::Nothing,
            Some("update_mapgen") => Kind::Update(name()?),
            Some("map_extra_function") => {
                let name = name()?;
                if FUNCTIONS.iter().any(|f| f.name == name) {
                    Kind::Function(name)
                } else {
                    Kind::Nothing
                }
            }
            Some(method) => bail!("map extra {id}: unknown method {method}"),
        };
        self.kinds.insert(id, kind);
        Ok(())
    }

    fn add_terrain(&mut self, row: TerrainRow) {
        let ids = match row.id {
            Some(Value::String(id)) => vec![id],
            Some(Value::Array(ids)) => ids
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            _ => row.base.into_iter().collect(),
        };
        for id in ids {
            // A mod that changes a record copies it from itself.
            if row.parent.as_ref() == Some(&id) {
                if row.extras.is_some() {
                    self.terrain.entry(id).or_default().extras = row.extras.clone();
                }
                continue;
            }
            let entry = Terrain {
                extras: row.extras.clone(),
                parent: row.parent.clone(),
            };
            self.terrain.insert(id, entry);
        }
    }

    /// The group that `overmap_terrain` or one of its parents names.
    fn group_name(&self, id: &str) -> Option<&str> {
        let mut at = self.terrain.get(id)?;
        for _ in 0..32 {
            if let Some(extras) = &at.extras {
                return Some(extras);
            }
            at = self.terrain.get(at.parent.as_deref()?)?;
        }
        None
    }

    /// The one roll of BN's `map::generate` for a section: `one_in(chance)`, then a weight.
    fn choose(&self, map_id: &str, region_seed: u64, density: f32) -> Option<MapExtra> {
        let group = self.groups.get(self.group_name(map_id)?)?;
        let mut rng = Random(region_seed ^ CHOICE_STREAM);
        // A chance of 0 or 1 always passes.
        let chance = (group.chance as f32 / density).max(1.0) as u64;
        if chance > 1 && rng.below(chance) != 0 {
            return None;
        }
        let weights = group.weights.iter().filter(|(_, &n)| n > 0);
        let choices = Weighted::from_counts(weights.map(|(id, &n)| (id, n))).ok()?;
        let id = (*choices.pick(&mut rng)).clone();
        Some(MapExtra {
            id,
            seed: rng.next(),
        })
    }

    /// The painted record of an `update_mapgen` id, if the port can draw it.
    fn update<'a>(
        &self,
        library: &nested::Library,
        catalog: &'a Catalog,
        base: &GeneratedMap<'a>,
        id: &str,
        seed: u64,
    ) -> Result<Option<GeneratedMap<'a>>> {
        let Some(update) = self.updates.get(id).and_then(|b| Update::read(b.value())) else {
            return Ok(None);
        };
        library.overlay(&update, catalog, base, seed)
    }
}

impl MapLibrary {
    /// The records of the extra tables. Only the library with start maps keeps them.
    pub(crate) fn add_extra_data(&mut self, kind: &str, input: &Row) -> Result<()> {
        if self.nested_maps().is_none() {
            return Ok(());
        }
        match kind {
            "region_settings" => self.extras.add_region(&input.value_without(|_| false)?),
            "region_overlay" => self.extras.add_overlay(&input.value_without(|_| false)?),
            "map_extra" => self.extras.add_kind(&input.value_without(|_| false)?),
            _ => {
                let row = input.typed_without(|key| {
                    !matches!(key, "id" | "abstract" | "copy-from" | "extras")
                })?;
                self.extras.add_terrain(row);
                Ok(())
            }
        }
    }

    /// Only the first record of an id counts, as in BN's `run_mapgen_update_func`.
    pub(super) fn add_update(&mut self, id: &str, body: Body) {
        if self.nested_maps().is_some() {
            self.extras.updates.entry(id.to_owned()).or_insert(body);
        }
    }

    /// Whether the extra tables were read.
    pub(crate) fn has_extras(&self) -> bool {
        self.nested_maps().is_some()
    }

    /// The extra of the finished section `map_id`, by the group of its overmap terrain.
    pub fn choose_extra(&self, map_id: &str, region_seed: u64) -> Option<MapExtra> {
        self.choose_dense_extra(map_id, region_seed, 1.0)
    }

    /// The same under the EXTRAS_DENSITY of a world.
    pub(crate) fn choose_dense_extra(
        &self,
        map_id: &str,
        region_seed: u64,
        density: f32,
    ) -> Option<MapExtra> {
        self.extras.choose(map_id, region_seed, density)
    }

    /// The map with the extra on top. `None` if this extra does nothing under the rules of
    /// `wave`.
    pub fn apply_extra<'a>(
        &self,
        catalog: &'a Catalog,
        base: &GeneratedMap<'a>,
        extra: &MapExtra,
        around: Surroundings,
        wave: Wave,
    ) -> Result<Option<GeneratedMap<'a>>> {
        // `W_MAPGEN_RULES` keeps the fields of nested chunks, such as the blood of a deal.
        let maps = if wave.reaches(gates::W_MAPGEN_RULES) {
            self.ruled_maps()
        } else {
            self.nested_maps()
        };
        let Some(library) = maps.filter(|_| wave.reaches(gates::W_EXTRAS_CORE)) else {
            return Ok(None);
        };
        match self.extras.kinds.get(&extra.id) {
            None | Some(Kind::Nothing) => Ok(None),
            Some(Kind::Update(id)) => self.extras.update(library, catalog, base, id, extra.seed),
            Some(Kind::Function(name)) => match builder(FUNCTIONS, name, wave) {
                Some(build) => {
                    let mut made = run_function(build, catalog, base, extra.seed, around, wave)?;
                    if let Some(made) = &mut made {
                        nature::label_graves(
                            made,
                            self.extras.snippets.get("grave_label"),
                            extra.seed,
                        );
                    }
                    Ok(made)
                }
                None => Ok(None),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn region(extras: &mut Extras, chance: i64) {
        let row = json!({"id":"default","map_extras":{"g":{"chance":chance,"extras":{"mx_a":1}}}});
        extras.add_region(&row).unwrap();
        extras.add_terrain(TerrainRow {
            id: Some("m".into()),
            base: None,
            parent: None,
            extras: Some("g".into()),
        });
    }

    /// What: an overlay changes only what it names, and a later `default` region replaces
    /// everything. Why: mods such as DinoMod add extras, `innawoods` replaces them. How: rows
    /// of the shapes that the data has, then the table after each.
    #[test]
    fn overlays_change_only_what_they_name() {
        let mut extras = Extras::default();
        region(&mut extras, 75);
        let overlay = json!({"regions":["all"],"map_extras":{"g":{"extras":{"mx_b":10}},"h":{"extras":{"mx_a":1}},"//":"x"}});
        extras.add_overlay(&overlay).unwrap();
        let g = &extras.groups["g"];
        assert_eq!((g.chance, g.weights.len(), g.weights["mx_b"]), (75, 2, 10));
        // An unknown group has chance 0, which always passes.
        assert_eq!(extras.groups["h"].chance, 0);
        let other = json!({"regions":["desert_test"],"map_extras":{"g":{"chance":1}}});
        extras.add_overlay(&other).unwrap();
        assert_eq!(extras.groups["g"].chance, 75);
        // A weight of 0 switches an extra off. No extra is left, which is no error.
        let zero =
            json!({"regions":["all"],"map_extras":{"g":{"chance":1,"extras":{"mx_a":0,"mx_b":0}}}});
        extras.add_overlay(&zero).unwrap();
        assert!(extras.choose("m", 3, 1.0).is_none());
        region(&mut extras, 0);
        assert_eq!(extras.groups.len(), 1);
        for seed in 0..50 {
            assert_eq!(extras.choose("m", seed, 1.0).unwrap().id, "mx_a");
        }
        let bad = json!({"regions":["all"],"map_extras":{"g":{"extras":{"mx_a":-1}}}});
        assert!(extras.add_overlay(&bad).is_err());
    }

    /// EXTRAS_DENSITY divides the chance of an extra, as BN's `map::generate` does. Count the
    /// sections with one under three densities: more, none lost at 1, and always.
    #[test]
    fn density_changes_how_many_sections_have_an_extra() {
        let mut extras = Extras::default();
        region(&mut extras, 40);
        let count = |density| {
            let seeds = 0..2000;
            seeds
                .filter(|&seed| extras.choose("m", seed, density).is_some())
                .count()
        };
        assert!((20..90).contains(&count(1.0)), "{}", count(1.0));
        assert!(count(10.0) > 4 * count(1.0));
        assert!(count(0.01) < 10);
        region(&mut extras, 5);
        assert_eq!(
            extras.choose("m", 1, 10.0).map(|e| e.id),
            Some("mx_a".into())
        );
    }

    /// What: `extras` is inherited and a mod row that copies itself keeps it. Why: BN's
    /// `generic_factory`. How: parent, child, self-copy and an unknown parent.
    #[test]
    fn terrain_rows_inherit_the_group() {
        let mut extras = Extras::default();
        for row in [
            json!({"abstract":"p","extras":"g"}),
            json!({"id":["c","d"],"copy-from":"p"}),
            json!({"id":"c","copy-from":"c"}),
            json!({"id":"e","copy-from":"nothing"}),
        ] {
            extras.add_terrain(TerrainRow::deserialize(row).unwrap());
        }
        assert_eq!(extras.group_name("c"), Some("g"));
        assert_eq!(extras.group_name("d"), Some("g"));
        assert_eq!(extras.group_name("e"), None);
    }

    fn reads_around(site: &mut Site<'_, '_>) -> Result<bool> {
        let around = site.around;
        Ok(around.roads[0] && around.forest[1] && around.gates[2].is_some())
    }

    /// What: the table holds BN's 29 function extras, a builder runs only from its gate on and
    /// sees the neighbors. Why: a builder of a later release must not change older games. How:
    /// every name has a builder, and a table with one builder is asked for both
    /// rules.
    #[test]
    fn missing_functions_are_listed_and_gated() {
        let names: Vec<_> = FUNCTIONS.iter().map(|f| f.name).collect();
        assert_eq!(names.len(), 29);
        let mut unique = names.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), 29);
        let without: Vec<_> = FUNCTIONS
            .iter()
            .filter(|f| f.build.is_none())
            .map(|f| f.name)
            .collect();
        assert!(without.is_empty(), "{without:?}");
        let table = [Function {
            name: "mx_a",
            build: Some((gates::W_EXTRAS_CORE, reads_around as Builder)),
        }];
        assert!(builder(&table, "mx_a", Wave::CURRENT).is_some());
        let old = Wave::of_release("0.209.0").unwrap();
        assert!(builder(&table, "mx_a", old).is_none());
        assert!(builder(&table, "mx_b", Wave::CURRENT).is_none());
        let data = Catalog::from_json(
            r#"[{"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2}]"#,
        )
        .unwrap();
        let rows = json!({"rows":[".."],"terrain":{".":"floor"}});
        let spec: crate::MapSpec = serde_json::from_value(rows).unwrap();
        let base = spec.build_populated(&data, 1).unwrap();
        let build = builder(&table, "mx_a", Wave::CURRENT).unwrap();
        let ran = |around| run_function(build, &data, &base, 1, around, Wave::CURRENT).unwrap();
        assert!(ran(Surroundings::default()).is_none());
        let around = Surroundings {
            roads: [true; 4],
            forest: [true; 4],
            gates: [Some(Point { x: 0, y: 0 }); 4],
        };
        assert!(ran(around).is_some());
    }

    /// What: `"//"` comments inside `extras` are skipped and unknown
    /// `map_extra_function` ids become `Kind::Nothing`. Why: BN data and mods
    /// include string comments and custom functions that must not break load.
    /// How: feed an overlay comment entry and an unknown function extra.
    #[test]
    fn comment_in_extras_and_unknown_function_do_not_fail() {
        let mut extras = Extras::default();
        region(&mut extras, 10);
        let overlay = json!({
            "regions": ["all"],
            "map_extras": {
                "g": { "extras": { "//": "note", "mx_b": 5 } }
            }
        });
        extras.add_overlay(&overlay).unwrap();
        assert_eq!(extras.groups["g"].weights.get("mx_b"), Some(&5));
        assert!(!extras.groups["g"].weights.contains_key("//"));

        let custom = json!({
            "id": "mx_mod_custom",
            "generator": {
                "generator_method": "map_extra_function",
                "generator_id": "mod_only_fn"
            }
        });
        extras.add_kind(&custom).unwrap();
        assert!(matches!(
            extras.kinds.get("mx_mod_custom"),
            Some(Kind::Nothing)
        ));
    }
}
