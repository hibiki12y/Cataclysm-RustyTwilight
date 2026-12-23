//! Keep file order lexical within each mod and preserve mod order across
//! directories. Optional catalogs read the same layers as the main one.
use super::{collect_files, read_data_file, BrokenFile, ModInfo, ModPlan};
use crate::{
    catalog::{Header, Sources},
    fingerprint::Fingerprint,
    Catalog, MapLibrary, SpawnKind,
};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::{value::RawValue, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Default, Clone, Debug, Serialize)]
pub struct ModAudit {
    pub files: usize,
    pub records: BTreeMap<String, usize>,
    pub scripts: Vec<String>,
    pub hash: u64,
}
#[derive(Default, Debug)]
struct Filters {
    blacklist: BTreeSet<String>,
    categories: BTreeSet<String>,
    allowed: BTreeSet<String>,
    allowed_categories: BTreeSet<String>,
    exclusive: bool,
    items: BTreeSet<String>,
    adjustments: Vec<Value>,
    weather_bases: BTreeMap<String, Value>,
    weather: Option<String>,
}

fn set(v: &Value) -> Result<BTreeSet<String>> {
    if v.is_null() {
        return Ok(BTreeSet::new());
    }
    Ok(crate::catalog::string_set(v)?)
}
impl Filters {
    fn add(&mut self, row: &Value) -> Result<()> {
        match row["type"].as_str() {
            Some("MONSTER_BLACKLIST") => {
                self.blacklist.extend(set(&row["monsters"])?);
                self.categories.extend(set(&row["categories"])?);
            }
            Some("MONSTER_WHITELIST") => {
                self.allowed.extend(set(&row["monsters"])?);
                self.allowed_categories.extend(set(&row["categories"])?);
                self.exclusive |= row["mode"] == "EXCLUSIVE";
            }
            Some("ITEM_BLACKLIST") => self.items.extend(set(&row["items"])?),
            Some("monster_adjustment") => self.adjustments.push(row.clone()),
            Some("base_weather") => {
                self.weather_bases
                    .insert(crate::catalog::optional::id(row)?.into(), row.clone());
            }
            Some("region_overlay")
                if row["regions"]
                    .as_array()
                    .is_some_and(|r| r.iter().any(|id| id == "default")) =>
            {
                if let Some(id) = row["base_weather"].as_str() {
                    self.weather = Some(id.into());
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn apply(self, catalog: &mut Catalog) -> Result<()> {
        if let Some(id) = self.weather.as_deref().filter(|id| *id != "default") {
            let row = self
                .weather_bases
                .get(id)
                .context("unknown region weather profile")?;
            catalog.climate.overlay(row)?;
        }
        #[cfg(feature = "lua")]
        {
            // Only a mod can stop training, so a core row does not count.
            let speed = catalog.options().get("SKILL_TRAINING_SPEED");
            catalog.no_practice = speed.is_some_and(|speed| {
                speed.mod_id.is_some() && speed.value == crate::catalog::OptionValue::Float(0.)
            });
        }
        catalog.excluded_items = self.items;
        for (id, def) in &mut catalog.monsters.definitions {
            if !self.allowed.contains(id)
                && self.allowed_categories.is_disjoint(&def.categories)
                && (self.blacklist.contains(id)
                    || !self.categories.is_disjoint(&def.categories)
                    || self.exclusive
                        && (!self.allowed.is_empty() || !self.allowed_categories.is_empty()))
            {
                catalog.excluded_monsters.insert(id.clone());
            }
            for rule in &self.adjustments {
                let species = rule["species"]
                    .as_str()
                    .context("missing adjustment species")?;
                if species != "ALL" && !def.species.contains(species) {
                    continue;
                }
                if let Some(flag) = rule.get("flag") {
                    let name = flag["name"].as_str().context("invalid monster flag")?;
                    if flag["value"]
                        .as_bool()
                        .context("invalid monster flag value")?
                    {
                        def.flags.insert(name.into());
                    } else {
                        def.flags.remove(name);
                    }
                }
                if let Some(stat) = rule.get("stat") {
                    let f = stat["modifier"].as_f64().context("missing modifier")?;
                    let slot = match stat["name"].as_str() {
                        Some("hp") => &mut def.hp,
                        Some("speed") => &mut def.speed,
                        _ => anyhow::bail!("unsupported monster adjustment"),
                    };
                    let n = f * f64::from(*slot);
                    ensure!(
                        (1.0..=f64::from(u16::MAX)).contains(&n),
                        "invalid monster adjustment"
                    );
                    *slot = n as u16;
                }
            }
        }
        Ok(())
    }
}

impl ModInfo {
    fn files(&self) -> Result<Vec<PathBuf>> {
        let mut files = vec![];
        collect_files(&self.root, &mut files)?;
        files.sort();
        Ok(files)
    }
    /// Validate JSON and JSONC record headers and inventory the entry points.
    /// This is separate from full resolution of a particular combination.
    pub fn audit(&self) -> Result<ModAudit> {
        let mut result = ModAudit::default();
        let mut hash = Fingerprint::new();
        hash.record(self)?;
        for path in self.files()? {
            let text = read_data_file(&path)?;
            hash.record(&path.strip_prefix(&self.root)?)?;
            hash.update(text.as_bytes());
            let rows: Vec<&RawValue> = if text.trim_start().starts_with('[') {
                serde_json::from_str(&text)?
            } else {
                vec![serde_json::from_str(&text)?]
            };
            for row in rows {
                let header: Header =
                    serde_json::from_str(row.get()).with_context(|| path.display().to_string())?;
                *result.records.entry(header.kind.into_owned()).or_insert(0) += 1;
            }
            result.files += 1;
        }
        for script in ["preload.lua", "main.lua", "finalize.lua"] {
            let path = self.root.join(script);
            if path.is_file() {
                ensure!(!path.is_symlink(), "symlinked Lua entry point");
                hash.record(&script)?;
                hash.update(&std::fs::read(path)?);
                result.scripts.push(script.to_owned());
            }
        }
        result.hash = hash.finish();
        Ok(result)
    }
}

impl Catalog {
    pub fn character_catalog(&self) -> Result<crate::character::CharacterCatalog> {
        crate::character::CharacterCatalog::load_layers(
            self.source().context("missing character data")?,
            &self.mod_files,
        )
    }
    /// Use the same building layers as the selected mapgen definitions.
    pub fn site_catalog(&self) -> Result<crate::overmap::SiteCatalog> {
        crate::overmap::SiteCatalog::load_layers(
            self.source().context("missing site directory")?,
            &self.mod_files,
        )
    }
    pub fn mod_hash(&self) -> Option<u64> {
        self.mod_hash
    }
    pub fn spawn_enabled(&self, kind: SpawnKind, id: &str) -> bool {
        match kind {
            SpawnKind::Item => !self.excluded_items.contains(id),
            SpawnKind::Monster => !self.excluded_monsters.contains(id),
        }
    }
}
impl ModPlan {
    /// Match Catalog::load_for_mission when using a partial data directory.
    /// A relay uses its own placements and needs no BN spawn groups.
    pub fn load_for_mission(&self) -> Result<Catalog> {
        self.read(None).map(|(catalog, _)| catalog)
    }

    pub fn load_with_maps(&self) -> Result<(Catalog, MapLibrary)> {
        self.read(Some(MapLibrary::default()))
    }

    /// Include scenario projections and site sections in this mod plan.
    pub fn load_with_start_maps(&self) -> Result<(Catalog, MapLibrary)> {
        self.read(Some(MapLibrary::with_start_maps()))
    }

    fn read(&self, maps: Option<MapLibrary>) -> Result<(Catalog, MapLibrary)> {
        let mut sources = Sources {
            mission_only: maps.is_none(),
            maps,
            ..Default::default()
        };
        let mut hash = Fingerprint::new();
        let mut filters = Filters::default();
        let mut extras = vec![];
        let mut layers = vec![];
        let mut interactions = vec![];
        // DynamicDataLoader loads ordinary content first, then interactions
        // only for the selected targets, in the active world's mod order.
        for m in &self.ordered {
            let mut primary = vec![];
            let mut conditional: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
            for path in m.files()? {
                if let Ok(rest) = path.strip_prefix(m.root.join("mod_interactions")) {
                    if let Some(id) = rest.iter().next().and_then(|s| s.to_str()) {
                        conditional.entry(id.to_owned()).or_default().push(path);
                    }
                } else {
                    primary.push(path);
                }
            }
            layers.push((m, primary));
            for target in self.ids() {
                if let Some(files) = conditional.remove(target) {
                    interactions.push((m, files));
                }
            }
        }
        for (layer, (m, files)) in layers.into_iter().chain(interactions).enumerate() {
            sources.layer = layer;
            hash.record(m)?;
            sources.monsters.begin_layer();
            sources
                .options
                .begin_mod((!m.core).then_some(m.id.as_str()));
            sources.items.overlay = !m.core;
            for path in files {
                if !m.core {
                    extras.push(path.clone());
                }
                let broken = || BrokenFile {
                    mod_id: m.id.clone(),
                    file: path.clone(),
                };
                let text = read_data_file(&path).with_context(broken)?;
                hash.record(&path.strip_prefix(&m.root)?)?;
                hash.update(text.as_bytes());
                sources.add(&text, &path).with_context(broken)?;
                if !m.core {
                    for row in crate::catalog::optional::parse(
                        &text,
                        &[
                            "ITEM_BLACKLIST",
                            "MONSTER_BLACKLIST",
                            "MONSTER_WHITELIST",
                            "monster_adjustment",
                            "region_overlay",
                            "base_weather",
                        ],
                    )? {
                        filters.add(&row)?;
                    }
                }
            }
        }
        let mut maps = sources.maps.take().unwrap_or_default();
        let mut catalog = sources.resolve()?;
        filters.apply(&mut catalog)?;
        catalog.source = Some(self.ordered[0].root.clone());
        catalog.mod_files = extras;
        #[cfg(feature = "lua")]
        catalog.mod_sources.clone_from(&self.ordered);
        catalog.mod_hash = Some(hash.finish());
        maps.finish(&catalog);
        Ok((catalog, maps))
    }
}
