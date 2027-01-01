//! Keep file order lexical within each mod and preserve mod order across
//! directories. Optional catalogs read the same layers as the main one.
use super::{collect_files, read_data_file, BrokenFile, ModInfo, ModPlan};
use crate::{
    catalog::{
        optional::{self, DataFile, DataFiles, Selection},
        options::Loader as OptionLoader,
        Header, Sources,
    },
    fingerprint::Fingerprint,
    Catalog, GameOptions, MapLibrary, SpawnKind,
};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::{value::RawValue, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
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
            Some("region_settings") if row["id"] == "default" => {
                if let Some(id) = row["base_weather"].as_str() {
                    self.weather = Some(id.into());
                }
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
        let mut excluded = BTreeSet::new();
        for (id, def) in &mut Arc::make_mut(&mut catalog.monsters).definitions {
            if !self.allowed.contains(id)
                && self.allowed_categories.is_disjoint(&def.categories)
                && (self.blacklist.contains(id)
                    || !self.categories.is_disjoint(&def.categories)
                    || self.exclusive
                        && (!self.allowed.is_empty() || !self.allowed_categories.is_empty()))
            {
                excluded.insert(id.clone());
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
                    def.sync_flag_bits();
                }
                if rule["special"] == "no_zombify" {
                    def.traits.remains.zombify_into = None;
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
        catalog.excluded_monsters = excluded;
        Ok(())
    }
}

impl ModInfo {
    fn files(&self) -> Result<Vec<PathBuf>> {
        let mut files = vec![];
        collect_files(&self.root, &mut files)?;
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
            let mut count = |kind: &str| *result.records.entry(kind.to_owned()).or_insert(0) += 1;
            match DataFile::new(text) {
                DataFile::Split(rows) => rows.iter().for_each(|row| count(row.kind())),
                DataFile::Whole(text) => {
                    let rows: Vec<&RawValue> = if text.trim_start().starts_with('[') {
                        serde_json::from_str(&text)?
                    } else {
                        vec![serde_json::from_str(&text)?]
                    };
                    for row in rows {
                        let header: Header = serde_json::from_str(row.get())
                            .with_context(|| path.display().to_string())?;
                        count(&header.kind);
                    }
                }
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
        self.source().context("missing character data")?;
        self.optional("character", crate::character::CharacterCatalog::load_layers)
    }
    /// Use the same building layers as the selected mapgen definitions.
    pub fn site_catalog(&self) -> Result<crate::overmap::SiteCatalog> {
        self.source().context("missing site directory")?;
        self.optional("site", crate::overmap::SiteCatalog::load_layers)
    }
    pub fn mod_hash(&self) -> Option<u64> {
        self.mod_hash
    }
    /// Fingerprint of the ordered mod ids, independent of their file contents.
    pub fn mod_order_hash(&self) -> Option<u64> {
        self.mod_hash?;
        let mut hash = Fingerprint::new();
        for info in &self.mod_sources {
            hash.record(&info.id).ok()?;
        }
        Some(hash.finish())
    }
    pub fn spawn_enabled(&self, kind: SpawnKind, id: &str) -> bool {
        match kind {
            SpawnKind::Item => !self.excluded_items.contains(id),
            SpawnKind::Monster => !self.excluded_monsters.contains(id),
        }
    }
}
/// Rows of a mod that filter the definitions of all layers.
const FILTERS: Selection = optional::all(&[
    "ITEM_BLACKLIST",
    "MONSTER_BLACKLIST",
    "MONSTER_WHITELIST",
    "monster_adjustment",
    "region_settings",
    "region_overlay",
    "base_weather",
]);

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

    /// The files of each mod in the order in which BN reads them, and whether
    /// the core has files for interactions. DynamicDataLoader loads ordinary
    /// content first, then interactions only for the selected targets, in the
    /// active world's mod order.
    #[allow(clippy::type_complexity)]
    fn layers(&self) -> Result<(Vec<(&ModInfo, Vec<PathBuf>)>, bool)> {
        let mut layers = vec![];
        let mut interactions = vec![];
        let mut core_interacts = false;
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
            core_interacts |= m.core && !conditional.is_empty();
            for target in self.ids() {
                if let Some(files) = conditional.remove(target) {
                    interactions.push((m, files));
                }
            }
        }
        layers.extend(interactions);
        Ok((layers, core_interacts))
    }

    /// The game options that these mods set, without the rest of their data.
    /// The rows of the core data are left out, because reading them takes as
    /// long as loading the game.
    pub fn options(&self) -> Result<GameOptions> {
        let mut options = OptionLoader::default();
        for (m, files) in self.layers()?.0 {
            if m.core {
                continue;
            }
            options.begin_mod(Some(&m.id));
            for path in files {
                let broken = || BrokenFile {
                    mod_id: m.id.clone(),
                    file: path.clone(),
                };
                let text = read_data_file(&path).with_context(broken)?;
                if !text.contains("EXTERNAL_OPTION") {
                    continue;
                }
                let rows: Value = serde_json::from_str(&text).with_context(broken)?;
                let rows = rows
                    .as_array()
                    .map_or(std::slice::from_ref(&rows), Vec::as_slice);
                for (entry, row) in rows.iter().enumerate() {
                    if row["type"] == "EXTERNAL_OPTION" {
                        options.add(row.clone(), &path, entry);
                    }
                }
            }
        }
        Ok(options.finish())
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
        let (layers, core_interacts) = self.layers()?;
        // The optional catalogs take the whole directory of the first mod and
        // only add-on files of the others. Without such a base they read the disk.
        let mut data = (self.ordered[0].core && !core_interacts).then(DataFiles::default);
        for (layer, (m, files)) in layers.into_iter().enumerate() {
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
                let file = sources.read(text, &path).with_context(broken)?;
                if !m.core {
                    let mut rows = vec![];
                    file.select(&FILTERS, &mut rows)?;
                    for row in &rows {
                        filters.add(row)?;
                    }
                }
                if let Some(data) = data.as_mut().filter(|_| layer == 0 || !m.core) {
                    data.push(path, file, !m.core);
                }
            }
        }
        let mut maps = sources.maps.take().unwrap_or_default();
        let mut catalog = sources.resolve()?;
        filters.apply(&mut catalog)?;
        catalog.source = Some(self.ordered[0].root.clone());
        catalog.mod_files = extras;
        catalog.files = data;
        catalog.mod_sources.clone_from(&self.ordered);
        catalog.mod_hash = Some(hash.finish());
        catalog.resolve_item_spells();
        maps.finish(&catalog);
        Ok((catalog, maps))
    }
}

#[cfg(test)]
mod tests {
    use crate::mods::ModIndex;

    /// Checks: `region_settings.base_weather` in a mod overrides the default
    /// weather profile (`desert_region_default`). Why: `#277`.
    /// How: load shipped `bn` + `desertpack` and compare spring weather against
    /// vanilla `bn` for the same seed and clock.
    #[test]
    fn desertpack_region_settings_applies_base_weather() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let index = ModIndex::discover(&root).unwrap();
        let bn_data = index
            .resolve_existing(&["bn"])
            .unwrap()
            .load_for_mission()
            .unwrap();
        let desert_data = index
            .resolve_existing(&["bn", "desertpack"])
            .unwrap()
            .load_for_mission()
            .unwrap();
        let clock = crate::Calendar::new(0, 8, 16).unwrap();
        let bn_w = bn_data.weather_at(clock, 42, 0);
        let desert_w = desert_data.weather_at(clock, 42, 0);
        assert!(
            desert_w.temperature_c > bn_w.temperature_c + 4.0
                && desert_w.humidity + 20 < bn_w.humidity,
            "bn={bn_w:?} desert={desert_w:?}"
        );
    }
}
