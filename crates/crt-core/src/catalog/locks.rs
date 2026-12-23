//! What a tool can do to a closed square: BN's `pry`, `lockpick_result`,
//! `lockpick_message` and `nail_pull_*` of terrain and furniture. The rules of
//! the jobs are in `world/worksite/pry.rs` and `locks.rs`.

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;

use super::{settlement::Source, Catalog};

/// Each field is inherited alone. A `pry` object replaces the whole [`Pry`].
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Lock {
    pub pry: Option<Pry>,
    /// BN `lockpick_result`.
    pub picked: Option<String>,
    pub pick_message: String,
    /// BN `nail_pull_result`.
    pub unnailed: Option<String>,
    /// Nails and planks.
    pub nails: [u16; 2],
}

/// BN `pry_result`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Pry {
    pub quality: i16,
    pub bonus: i32,
    pub difficulty: i32,
    pub noise: u8,
    pub break_noise: u8,
    pub alarm: bool,
    pub opened: String,
    /// `None`: it cannot break.
    pub broken: Option<String>,
    pub found: Vec<Loot>,
    pub debris: Vec<Loot>,
    pub success: String,
    pub failure: String,
    pub damage: String,
}

/// One row of an item group that BN tries once.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Loot {
    pub item: String,
    pub count: [u16; 2],
    pub charges: Option<[u16; 2]>,
    pub probability: u8,
}

/// A number or a `[min, max]` pair.
fn range(v: &Value) -> Option<[u16; 2]> {
    let n = |v: &Value| u16::try_from(v.as_u64()?).ok();
    match v.as_array() {
        Some(pair) => Some([n(pair.first()?)?, n(pair.get(1)?)?]),
        None => n(v).map(|n| [n, n]),
    }
}

fn text(v: &Value) -> String {
    v.as_str()
        .or_else(|| v["str"].as_str())
        .unwrap_or_default()
        .to_owned()
}

fn id(v: &Value) -> Option<String> {
    v.as_str()
        .filter(|&id| !matches!(id, "t_null" | "f_null" | ""))
        .map(str::to_owned)
}

fn loot(v: &Value) -> Vec<Loot> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some(Loot {
                item: row["item"].as_str()?.to_owned(),
                count: range(&row["count"]).unwrap_or([1, 1]),
                charges: range(&row["charges"]),
                probability: row["prob"].as_u64().unwrap_or(100).min(100) as u8,
            })
        })
        .collect()
}

impl Pry {
    /// BN `pry_result::load`: each member that the object leaves out takes its
    /// default, also in a `copy-from` child.
    fn read(v: &Value) -> Option<Self> {
        let int = |key: &str, default: i32| {
            v[key]
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .unwrap_or(default)
        };
        let loud = |key: &str, default: u8| {
            v[key]
                .as_u64()
                .map_or(default, |n| n.min(u8::MAX.into()) as u8)
        };
        let quality = i16::try_from(v["pry_quality"].as_i64()?)
            .ok()
            .filter(|&q| q != -1)?;
        let noise = loud("noise", 0);
        let breakable = v["breakable"].as_bool().unwrap_or(false);
        let broken = id(&v["break_furn_type"]).or_else(|| id(&v["break_ter_type"]));
        if breakable && broken.is_none() {
            return None;
        }
        Some(Self {
            quality,
            bonus: int("pry_bonus_mult", 1),
            difficulty: int("difficulty", 1),
            noise,
            break_noise: loud("break_noise", noise),
            alarm: v["alarm"].as_bool().unwrap_or(false),
            opened: id(&v["new_furn_type"]).or_else(|| id(&v["new_ter_type"]))?,
            broken: broken.filter(|_| breakable),
            found: loot(&v["pry_items"]),
            debris: loot(&v["break_items"]),
            success: text(&v["success_message"]),
            failure: text(&v["fail_message"]),
            damage: text(&v["break_message"]),
        })
    }
}

impl Lock {
    pub(super) fn apply(&mut self, s: &Source) {
        if let Some(v) = &s.pry {
            self.pry = Pry::read(v);
        }
        if let Some(v) = &s.lockpick_result {
            self.picked = id(v);
        }
        if let Some(v) = &s.lockpick_message {
            self.pick_message = text(v);
        }
        if let Some(v) = &s.nail_pull_result {
            self.unnailed = id(v);
        }
        if let Some(v) = &s.nail_pull_items {
            self.nails = range(v).unwrap_or_default();
        }
    }
}

impl Catalog {
    /// Extend the site rules by what the jobs of locks read. Older games
    /// neither use nor record it.
    pub(crate) fn lock_hash(&self, site: u64) -> Result<u64> {
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&("locks", site))?;
        for table in [&self.terrain, &self.furniture] {
            for (name, entry) in &table.entries {
                if entry.site.lock != Lock::default() {
                    hash.record(&(name, &entry.site.lock))?;
                }
            }
        }
        Ok(hash.finish())
    }

    /// A lockpick that wears, as a BN `TOOL` with `LOCKPICK` does that is
    /// neither durable nor perfect.
    pub(crate) fn pick_wears(&self, item: &str) -> bool {
        let quality = self
            .recipe_catalog()
            .ok()
            .and_then(|recipes| recipes.quality(item, "LOCKPICK"));
        quality.is_some_and(|q| q >= 1)
            && self.item_definition(item).is_some_and(|d| {
                !d.count_by_charges
                    && !d.flags.contains("DURABLE_LOCKPICK")
                    && !d.flags.contains("PERFECT_LOCKPICK")
            })
    }
}
