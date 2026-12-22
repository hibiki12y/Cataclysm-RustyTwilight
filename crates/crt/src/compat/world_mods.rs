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
use crt_core::mods::{Misfit, ModIndex, ModPlan};

use super::notice::Notice;

pub(super) const CORE: &str = "bn";
const LIMIT: u64 = 1024 * 1024;

/// Why the list of a world gives no plan.
pub(super) enum Unusable {
    /// All mods of the list that are not installed.
    Missing(Vec<String>),
    Misfit(Misfit),
}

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
        let Some(listed) = list().with_context(|| path.display().to_string())? else {
            return Ok(None);
        };
        // A row holds the retired name and, unless the mod is gone, the new one.
        let path = mods()?.join("replacements.json");
        let rows = || -> Result<Vec<Vec<String>>> {
            let bytes = read_list(&path)?;
            Ok(bytes.map_or(Ok(vec![]), |b| serde_json::from_slice(&b))?)
        };
        let retired = rows().with_context(|| path.display().to_string())?;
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
    pub fn resolve(&self, index: &ModIndex) -> Result<ModPlan, Unusable> {
        let order = self.order(index);
        let missing = order
            .iter()
            .filter(|id| !index.entries().contains_key(**id))
            .map(|id| (*id).to_owned())
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            return Err(Unusable::Missing(missing));
        }
        index.resolve_existing(&order).map_err(Unusable::Misfit)
    }

    /// What to say about a plan made from this list.
    pub fn applied(&self, index: &ModIndex, plan: &ModPlan) -> Vec<Notice> {
        let ids = plan.ids().collect::<Vec<_>>();
        let list = ids.join(", ");
        let mut notices = vec![Notice {
            ko: format!("월드의 모드를 사용합니다: {list}"),
            en: format!("using the mods of the world: {list}"),
        }];
        if ids != self.order(index) {
            notices.push(Notice {
                ko: "필요한 모드를 먼저 불러오므로 순서가 mods.json과 다릅니다".into(),
                en: "dependencies load first, so the list differs from mods.json".into(),
            });
        }
        notices
    }

    /// How an explicit --mods selection departs from the world's list.
    pub fn difference(&self, index: &ModIndex, chosen: &ModPlan) -> Option<Notice> {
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
            parts.push(("제외", "left out", left_out));
        }
        if !added.is_empty() {
            parts.push(("추가", "added", added));
        }
        let (ko, en) = if parts.is_empty() {
            let order = world.join(", ");
            (
                format!("월드의 순서: {order}"),
                format!("the world's order is {order}"),
            )
        } else {
            let join = |rows: Vec<String>| rows.join("; ");
            let ko = parts.iter().map(|(ko, _, ids)| format!("{ko}: {ids}"));
            let en = parts.iter().map(|(_, en, ids)| format!("{en}: {ids}"));
            (join(ko.collect()), join(en.collect()))
        };
        Some(Notice {
            ko: format!("--mods가 월드의 모드와 다릅니다 ({ko})"),
            en: format!("--mods differs from the mods of the world ({en})"),
        })
    }
}
