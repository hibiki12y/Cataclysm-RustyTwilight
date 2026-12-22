//! The mod list of the BN world that an imported save comes from. BN keeps it
//! in mods.json beside the save, also for SQLite worlds. The list only names
//! data: it never approves a script.
use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

use anyhow::{ensure, Context, Result};
use crt_core::mods::{ModIndex, ModPlan};

const CORE: &str = "bn";
const LIMIT: u64 = 1024 * 1024;

pub(super) struct WorldMods {
    /// In the order of the file, after BN's replacements and without repeats.
    ids: Vec<String>,
}

fn read_list(path: &Path) -> Result<Option<Vec<u8>>> {
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        meta => meta?,
    };
    ensure!(meta.is_file(), "expected a regular file");
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "the mod list exceeds 1 MiB");
    Ok(Some(bytes))
}

impl WorldMods {
    /// None for a save that was copied out of its world, and for a world
    /// without a list, which BN opens with its core data only.
    pub fn read(save: &Path, mods: impl FnOnce() -> Result<PathBuf>) -> Result<Option<Self>> {
        let path = save.with_file_name("mods.json");
        let list = || -> Result<Option<Vec<String>>> {
            let bytes = read_list(&path)?;
            Ok(bytes.map(|b| serde_json::from_slice(&b)).transpose()?)
        };
        let Some(listed) = list().with_context(|| format!("reading {}", path.display()))? else {
            return Ok(None);
        };
        // A row holds the retired name and, unless the mod is gone, the new one.
        let path = mods()?.join("replacements.json");
        let rows = || -> Result<Vec<Vec<String>>> {
            let bytes = read_list(&path)?;
            Ok(bytes.map_or(Ok(vec![]), |b| serde_json::from_slice(&b))?)
        };
        let retired = rows().with_context(|| format!("reading {}", path.display()))?;
        let mut seen = BTreeSet::new();
        let ids = listed
            .into_iter()
            .filter_map(|id| {
                let row = retired.iter().find(|row| row.first() == Some(&id));
                row.map_or(Some(id), |row| row.get(1).cloned())
            })
            .filter(|id| !id.is_empty() && seen.insert(id.clone()))
            .collect();
        Ok(Some(Self { ids }))
    }

    pub fn is_core_only(&self) -> bool {
        self.ids.iter().all(|id| id == CORE)
    }

    /// BN loads its core first wherever the list names it, or leaves it out.
    fn order(&self, index: &ModIndex) -> Vec<&str> {
        let is_core = |id: &str| index.entries().get(id).is_some_and(|m| m.core);
        let ids = || self.ids.iter().map(String::as_str);
        let core = ids().find(|id| is_core(id)).unwrap_or(CORE);
        std::iter::once(core)
            .chain(ids().filter(|id| *id != core))
            .collect()
    }

    /// Existing worlds may use mods that BN hides from a new game.
    pub fn resolve(&self, index: &ModIndex) -> Result<ModPlan> {
        let order = self.order(index);
        let missing = order
            .iter()
            .copied()
            .filter(|id| !index.entries().contains_key(*id))
            .collect::<Vec<_>>();
        ensure!(
            missing.is_empty(),
            "the BN world uses mods that are not installed: {}. Select their directory with --mods-dir, or choose other mods with --mods",
            missing.join(", ")
        );
        index
            .resolve_existing(&order)
            .context("the mods of the BN world do not fit together. Choose other mods with --mods")
    }

    /// What to say about a plan made from this list. Scripts stay off until
    /// the player names their mods in --lua-mods.
    pub fn applied(&self, index: &ModIndex, plan: &ModPlan, approved: &[String]) -> Vec<String> {
        let ids = plan.ids().collect::<Vec<_>>();
        let mut notices = vec![format!("using the mods of the world: {}", ids.join(", "))];
        if ids != self.order(index) {
            notices.push("dependencies load first, so the list differs from mods.json".to_owned());
        }
        let silent = plan
            .mods()
            .iter()
            .filter(|m| m.lua_api_version.is_some() && !approved.contains(&m.id))
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>();
        if !silent.is_empty() {
            notices.push(format!(
                "scripts stay off in: {}. Allow them with --lua-mods in a build with --features lua",
                silent.join(", ")
            ));
        }
        notices
    }

    /// How an explicit --mods selection departs from the world's list.
    pub fn difference(&self, index: &ModIndex, chosen: &ModPlan) -> Option<String> {
        let world = self.order(index);
        let chosen = chosen.ids().collect::<Vec<_>>();
        if world == chosen {
            return None;
        }
        let without = |from: &[&str], other: &[&str]| {
            from.iter()
                .copied()
                .filter(|id| !other.contains(id))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let left_out = without(&world, &chosen);
        let added = without(&chosen, &world);
        let mut parts = vec![];
        if !left_out.is_empty() {
            parts.push(format!("left out: {left_out}"));
        }
        if !added.is_empty() {
            parts.push(format!("added: {added}"));
        }
        if parts.is_empty() {
            parts.push(format!("the world's order is {}", world.join(", ")));
        }
        Some(format!(
            "--mods differs from the mods of the world ({})",
            parts.join("; ")
        ))
    }
}
