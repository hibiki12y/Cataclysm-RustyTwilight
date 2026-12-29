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

/// The Korean text of a BN message of these jobs.
pub(crate) fn korean(english: &str) -> Option<&'static str> {
    Some(match english {
        "You pry open the door." => "지레질해 문을 열었습니다.",
        "You pry, but cannot pry open the door." => "지레질을 시도했지만, 문이 열리지 않았습니다.",
        "You damage the door!" => "문을 망가뜨립니다!",
        "You pry open the window." => "지레질해 창문을 열었습니다.",
        "You pry, but cannot pry open the window." => {
            "지레질을 시도했지만, 창문이 열리지 않았습니다."
        }
        "You break the glass." => "유리를 깨뜨렸습니다.",
        "You lift the manhole cover." => "맨홀 뚜껑을 들어올립니다.",
        "You pry, but cannot lift the manhole cover." => {
            "지레질을 시도했지만, 맨홀 뚜껑을 들어올리지 못했습니다."
        }
        "You pry open the gate." => "지레질해 철책 문을 열었습니다.",
        "You pry, but cannot pry open the gate." => {
            "지레질을 시도했지만, 철책 문이 열리지 않았습니다."
        }
        "You wedge open the coffin." => "관 뚜껑을 쐐기질해 열었습니다.",
        "You pry, but the coffin remains closed." => {
            "지레질을 시도했지만, 관 뚜껑이 열리지 않았습니다."
        }
        "You pop open the crate." => "상자를 열었습니다.",
        "You pry, but cannot pop open the crate." => {
            "지레질을 시도했지만, 상자가 열리지 않았습니다."
        }
        "You pry open the safe." => "지레질해 금고를 열었습니다.",
        "You pry, but cannot pry open the safe." => {
            "지레질을 시도했지만, 금고가 열리지 않았습니다."
        }
        "Your clumsy attempt jams the safe!" => "섣불리 시도하다가 금고 자물쇠가 망가졌습니다!",
        "You pry open the display case." => "지레질해 장식장을 열었습니다.",
        "You pry, but cannot pry open the display." => {
            "지레질을 시도했지만, 장식장이 열리지 않았습니다."
        }
        "With a satisfying click, the lock on the gate opens." => {
            "기분좋은 딸깍소리와 함께 대문의 자물쇠가 열립니다."
        }
        "With a satisfying click, the lock on the gun safe door opens." => {
            "기분좋은 딸깍소리와 함께 총기 금고의 자물쇠가 열립니다!"
        }
        "With a satisfying click, the display case slides open." => {
            "기분좋은 딸깍소리와 함께 장식장의 자물쇠가 열립니다."
        }
        "With a satisfying click, the lock on the door opens." => {
            "기분좋은 딸깍소리와 함께 문의 잠금 장치가 열립니다."
        }
        "The door swings open…" => "문이 활짝 열립니다...",
        "The lock opens…" => "자물쇠가 열립니다…",
        _ => return None,
    })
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
                if let Some(b) = &entry.site.whole_bash {
                    hash.record(&(name, b, b.below, b.blocked, b.supported, &b.items))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// How many rules the data of the game has, and that every tile and item
    /// that they name exists and every message has a Korean text. A missing
    /// one would hide a job or show English.
    #[test]
    fn every_rule_of_the_data_is_complete() {
        let data = crate::catalog::checkout::data();
        let mut counts = [0; 3];
        let mut seconds = Vec::new();
        for (furniture, table) in [(false, &data.terrain), (true, &data.furniture)] {
            for (name, entry) in &table.entries {
                let lock = &entry.site.lock;
                let exists = |id: &str| {
                    assert!(
                        if furniture {
                            data.furniture(id).is_some()
                        } else {
                            data.terrain(id).is_some()
                        },
                        "{name}: {id}"
                    );
                };
                let spoken = |text: &str| {
                    assert!(text.is_empty() || korean(text).is_some(), "{name}: {text}");
                };
                if let Some(rule) = &lock.pry {
                    counts[0] += 1;
                    exists(&rule.opened);
                    rule.broken.iter().for_each(|id| exists(id));
                    for row in rule.found.iter().chain(&rule.debris) {
                        assert!(data.item_definition(&row.item).is_some(), "{}", row.item);
                    }
                    [&rule.success, &rule.failure, &rule.damage]
                        .into_iter()
                        .for_each(|text| spoken(text));
                    if matches!(name.as_str(), "t_door_locked" | "f_crate_c") {
                        seconds.push((name.as_str(), rule.break_noise));
                    }
                }
                if let Some(next) = &lock.picked {
                    counts[1] += 1;
                    exists(next);
                    spoken(&lock.pick_message);
                }
                if let Some(next) = &lock.unnailed {
                    counts[2] += 1;
                    exists(next);
                    assert!(lock.nails[0] > 0 && lock.nails[1] > 0, "{name}");
                }
            }
        }
        assert_eq!(counts, [18, 10, 11]);
        seconds.sort_unstable();
        assert_eq!(seconds, [("f_crate_c", 12), ("t_door_locked", 10)]);
    }
}
