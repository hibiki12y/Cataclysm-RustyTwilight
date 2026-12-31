//! Explicit BN mod discovery and dependency resolution. Parsing metadata
//! never executes the Lua entry points in a mod directory.
mod load;
#[cfg(feature = "lua")]
mod lua;
mod misfit;
pub use load::ModAudit;
#[cfg(feature = "lua")]
pub(crate) use lua::events::{
    AiDefinition, AiState, AiTurn, Callback, CharacterEvent, CivilianTurn, ConsumeOverrides,
    ConsumeParams, CraftResultParams, CreatureEvent, DeviceEffect, DeviceUse, DroneBirth,
    DroneOrder, Event, MoveParams, Session, Storage, TrapCall, TrapResponse, HAIRCUT,
};
#[cfg(feature = "lua")]
pub(crate) use lua::events::{Called, Calls, LuaActivity, Reply, Stop};
#[cfg(feature = "lua")]
pub(crate) use lua::events::{Energy, Handle, Id, LiveWorld, MonsterType, Tripoint, Turns, Who};
// For the packages that read what the hooks answered.
#[cfg(feature = "lua")]
pub(crate) use lua::events::MonsterRef;
#[cfg(feature = "lua")]
#[allow(unused_imports)]
pub(crate) use lua::events::{Answer, Row};
#[cfg(feature = "lua")]
pub use lua::events::{
    ExamineEntry, ExamineOutcome, LuaConversation, LuaMenu, RpgProgress, SkillDisplay,
};
#[cfg(feature = "lua")]
pub use lua::LuaRuntime;
#[cfg(feature = "lua")]
pub(crate) use lua::MapgenProgram;
pub use misfit::{BrokenFile, Misfit, MissingMod, ScriptsChanged};

use super::{collect_files, read_data_file};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModInfo {
    #[serde(alias = "ident")]
    pub id: String,
    pub name: String,
    /// One of BN's groups, such as "rebalance". Empty without a group. Saves
    /// hold a fingerprint of the serialized mod, so this must stay out of it.
    #[serde(default, skip_serializing)]
    pub category: String,
    #[serde(default)]
    pub core: bool,
    #[serde(default)]
    pub obsolete: bool,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    pub lua_api_version: Option<u16>,
    /// What a player reads about the mod. The fingerprint leaves it out, as
    /// it does the category.
    #[serde(default, skip_serializing)]
    pub description: String,
    #[serde(default, skip_serializing, deserialize_with = "names")]
    pub authors: Vec<String>,
    #[serde(default, skip_serializing, deserialize_with = "names")]
    pub maintainers: Vec<String>,
    #[serde(default, skip_serializing)]
    pub license: String,
    #[serde(default, skip_serializing)]
    pub version: String,
    #[serde(skip)]
    root: PathBuf,
}

/// BN reads one name in the place of a list, and keeps a set.
fn names<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Names {
        One(String),
        Many(BTreeSet<String>),
    }
    Ok(match Names::deserialize(de)? {
        Names::One(name) => vec![name],
        Names::Many(names) => names.into_iter().collect(),
    })
}

impl ModInfo {
    /// Whether BN runs Lua code for this mod.
    pub fn has_scripts(&self) -> bool {
        self.lua_api_version.is_some()
    }

    /// The directory with the data of the mod.
    pub fn root_dir(&self) -> &Path {
        &self.root
    }
}

#[derive(Clone, Debug)]
pub struct ModIndex {
    entries: BTreeMap<String, ModInfo>,
    preselected: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ModPlan {
    ordered: Vec<ModInfo>,
}

impl ModIndex {
    /// Pass the directory containing each mod folder, normally data/mods.
    pub fn discover(mods: &Path) -> Result<Self> {
        let mods = mods.canonicalize()?;
        let mut files = vec![];
        collect_files(&mods, &mut files)?;
        let mut entries = BTreeMap::new();
        for path in files
            .into_iter()
            .filter(|p| p.file_stem().is_some_and(|s| s == "modinfo"))
        {
            let dir = path.parent().context("missing mod directory")?;
            let text = read_data_file(&path)?;
            let rows: Value =
                serde_json::from_str(&text).with_context(|| path.display().to_string())?;
            for row in rows
                .as_array()
                .map_or(std::slice::from_ref(&rows), Vec::as_slice)
            {
                if row["type"] != "MOD_INFO" {
                    continue;
                }
                let mut info: ModInfo = serde_json::from_value(row.clone())
                    .with_context(|| path.display().to_string())?;
                let id = info.id.clone();
                ensure!(
                    !id.trim().is_empty()
                        && !id.chars().any(char::is_control)
                        && !info.dependencies.contains(&id)
                        && !info.conflicts.contains(&id)
                        && info
                            .dependencies
                            .iter()
                            .all(|d| !info.conflicts.contains(d)),
                    "invalid mod metadata for {id}"
                );
                let relative = match row.get("path") {
                    Some(p) => p.as_str().context("expected a mod data path")?,
                    None => "",
                };
                let root = dir
                    .join(relative)
                    .canonicalize()
                    .with_context(|| format!("missing data directory for {id}"))?;
                let core = info.core
                    && id == "bn"
                    && mods.parent().is_some_and(|p| p.join("json") == root);
                ensure!(
                    root.is_dir() && (root.starts_with(dir) || core),
                    "data path leaves mod directory for {id}"
                );
                info.root = root;
                ensure!(
                    entries.insert(id.clone(), info).is_none(),
                    "duplicate mod id {id}"
                );
            }
        }
        let preselected = match mods.join("default.json") {
            path if path.is_file() => {
                let ids: Vec<String> = serde_json::from_str(&read_data_file(&path)?)
                    .with_context(|| path.display().to_string())?;
                ids.into_iter()
                    .filter(|id| entries.contains_key(id))
                    .collect()
            }
            _ => vec![],
        };
        Ok(Self {
            entries,
            preselected,
        })
    }
    /// The mods that BN puts in the list of a new world, in this order. As in
    /// mod_manager::remove_invalid_mods, one that is not installed drops out.
    pub fn preselected(&self) -> &[String] {
        &self.preselected
    }
    pub fn entries(&self) -> &BTreeMap<String, ModInfo> {
        &self.entries
    }
    pub fn resolve(&self, ids: &[&str]) -> Result<ModPlan, Misfit> {
        self.plan(ids, false)
    }
    /// Existing worlds can explicitly name mods hidden from new-game lists.
    pub fn resolve_existing(&self, ids: &[&str]) -> Result<ModPlan, Misfit> {
        self.plan(ids, true)
    }
    /// Every mod that the list or a dependency names and the directory lacks.
    fn missing(&self, ids: &[&str]) -> Vec<MissingMod> {
        let mut found = vec![];
        let mut seen = BTreeSet::new();
        let mut queue: VecDeque<_> = ids.iter().map(|id| (*id, None)).collect();
        while let Some((id, needed_by)) = queue.pop_front() {
            if !seen.insert(id) {
                continue;
            }
            match self.entries.get(id) {
                Some(info) => {
                    queue.extend(info.dependencies.iter().map(|d| (d.as_str(), Some(id))));
                }
                None => found.push(MissingMod {
                    id: id.to_owned(),
                    needed_by: needed_by.map(str::to_owned),
                }),
            }
        }
        found
    }
    fn plan(&self, ids: &[&str], allow_obsolete: bool) -> Result<ModPlan, Misfit> {
        let missing = self.missing(ids);
        if !missing.is_empty() {
            return Err(Misfit::Missing(missing));
        }
        let mut ordered = vec![];
        // A mod and whether its dependencies are done.
        let mut stack: Vec<_> = ids
            .iter()
            .rev()
            .map(|id| ((*id).to_owned(), false))
            .collect();
        let mut active = BTreeSet::new();
        let mut done = BTreeSet::new();
        while let Some((id, finish)) = stack.pop() {
            if done.contains(&id) {
                continue;
            }
            let info = &self.entries[&id];
            if info.obsolete && !allow_obsolete {
                return Err(Misfit::Obsolete { id });
            }
            if finish {
                active.remove(&id);
                done.insert(id);
                ordered.push(info.clone());
            } else {
                if !active.insert(id.clone()) {
                    return Err(Misfit::Cycle { id });
                }
                stack.push((id, true));
                stack.extend(info.dependencies.iter().rev().map(|d| (d.clone(), false)));
            }
        }
        if ordered.iter().filter(|m| m.core).count() != 1
            || !ordered.first().is_some_and(|m| m.core)
        {
            return Err(Misfit::Core);
        }
        for info in &ordered {
            if let Some(other) = info.conflicts.iter().find(|id| done.contains(*id)) {
                return Err(Misfit::Conflict {
                    id: info.id.clone(),
                    other: other.clone(),
                });
            }
        }
        Ok(ModPlan { ordered })
    }
}

impl ModPlan {
    pub fn mods(&self) -> &[ModInfo] {
        &self.ordered
    }
    /// Location of a selected pack, including dependency-resolved packs.
    pub fn root(&self, id: &str) -> Option<&Path> {
        self.ordered
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.root.as_path())
    }
    pub fn ids(&self) -> impl ExactSizeIterator<Item = &str> {
        self.ordered.iter().map(|m| m.id.as_str())
    }
}
