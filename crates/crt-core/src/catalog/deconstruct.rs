//! The `deconstruct` blocks of terrain and furniture, the constructions that
//! take such a tile apart, and those that need a handler CRT does not have.
//! See BN `map_deconstruct_info::load` and `done_deconstruct`.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use super::{duration, Catalog};
use crate::{character::StartingItem, random::Random, SpawnKind};

/// One entry of the BN collection of a block.
#[derive(Clone, Debug, Serialize)]
struct Drop {
    item: Option<String>,
    group: Option<String>,
    probability: u8,
    count: [u32; 2],
    charges: Option<[u32; 2]>,
}

/// What is left of a tile that is taken apart.
#[derive(Clone, Debug, Serialize)]
pub struct Deconstruct {
    /// `None` for furniture. `t_null` means the roof of the floor below.
    pub terrain: Option<String>,
    /// `None` leaves no furniture.
    pub furniture: Option<String>,
    /// BN `deconstruct_above`, read for terrain only.
    pub above: bool,
    drops: Vec<Drop>,
}

/// C++ handlers of BN that a construction can name. A package that adds one
/// appends its row and its variant. Reading and completion both match on the
/// variant, so a new one does not compile without its own code for each.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Special {
    TakeApart,
}

/// `pre_special`, `post_special` and what CRT does for them.
type Handlers = [(&'static str, &'static str, Special)];
const SPECIALS: &Handlers = &[("check_deconstruct", "done_deconstruct", Special::TakeApart)];

/// A construction that takes a tile apart.
#[derive(Clone, Debug, Serialize)]
pub struct Takedown {
    pub id: String,
    pub group: String,
    /// The browser uses the same categories as ordinary construction.
    #[serde(skip)]
    pub category: String,
    #[serde(skip)]
    pub hidden: bool,
    pub special: Special,
    pub duration_moves: u32,
    pub skills: BTreeMap<String, u8>,
    pub pre_terrain: Option<String>,
    pub pre_furniture: Option<String>,
    pub pre_flags: BTreeSet<String>,
    pub deny_flags: BTreeSet<String>,
    pub dark_craftable: bool,
    pub requirements: Value,
}

/// A construction that needs a handler CRT does not have.
#[derive(Clone, Debug)]
pub struct ExcludedBuild {
    pub id: String,
    pub handler: String,
}

#[derive(Debug, Default)]
pub(super) struct Takedowns {
    plans: BTreeMap<String, Takedown>,
    excluded: BTreeMap<String, ExcludedBuild>,
    terrain: BTreeMap<String, Deconstruct>,
    furniture: BTreeMap<String, Deconstruct>,
}

impl Takedowns {
    /// File a construction that names a handler. Others are not ours.
    pub(super) fn read_plan(&mut self, raw: &Value) -> Result<()> {
        self.read_with(raw, SPECIALS)
    }

    fn read_with(&mut self, raw: &Value, handlers: &Handlers) -> Result<()> {
        let pre = raw["pre_special"].as_str();
        let post = raw["post_special"].as_str();
        if raw.get("abstract").is_some()
            || post.is_none() && matches!(pre, None | Some("check_empty"))
        {
            return Ok(());
        }
        let id = raw["id"]
            .as_str()
            .context("construction without id")?
            .to_owned();
        let special = handlers
            .iter()
            .find(|row| Some(row.0) == pre && Some(row.1) == post)
            .map(|row| row.2);
        let Some(special) = special else {
            let handler = post.or(pre).unwrap_or_default().to_owned();
            self.excluded
                .insert(id.clone(), ExcludedBuild { id, handler });
            return Ok(());
        };
        // BN `construction::load` refuses a result for this handler alone.
        ensure!(
            post != Some("done_deconstruct")
                || raw.get("post_terrain").is_none() && raw.get("post_furniture").is_none(),
            "{id}: done_deconstruct cannot have a result of its own"
        );
        match special {
            Special::TakeApart => {
                let plan = read_takedown(&id, raw, special)
                    .with_context(|| format!("construction {id}"))?;
                self.plans.insert(id, plan);
            }
        }
        Ok(())
    }
}

fn read_takedown(id: &str, raw: &Value, special: Special) -> Result<Takedown> {
    let duration_moves = duration(&raw["time"])
        .and_then(|n| u32::try_from(n).ok())
        .and_then(|n| n.checked_mul(crate::MOVES_PER_TURN))
        .context("invalid duration")?;
    let mut skills = BTreeMap::new();
    for row in raw["required_skills"].as_array().into_iter().flatten() {
        let level = row[1]
            .as_u64()
            .context("invalid construction skill level")?;
        skills.insert(
            row[0].as_str().context("invalid skill")?.to_owned(),
            u8::try_from(level)?,
        );
    }
    let flags = |key: &str| {
        raw.get(key)
            .map(super::string_set)
            .transpose()
            .map(Option::unwrap_or_default)
    };
    let text = |key: &str| raw[key].as_str().map(str::to_owned);
    let requirements = raw
        .as_object()
        .context("construction")?
        .iter()
        .filter(|(k, _)| matches!(k.as_str(), "using" | "tools" | "components" | "qualities"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Ok(Takedown {
        id: id.to_owned(),
        group: text("group").unwrap_or_default(),
        category: text("category").unwrap_or_else(|| "OTHER".to_owned()),
        hidden: raw["on_display"] == false,
        special,
        duration_moves,
        skills,
        pre_terrain: text("pre_terrain"),
        pre_furniture: text("pre_furniture"),
        pre_flags: flags("pre_flags")?,
        deny_flags: flags("deny_flags")?,
        dark_craftable: raw["dark_craftable"].as_bool().unwrap_or(false),
        requirements: Value::Object(requirements),
    })
}

/// An integer or a `[min, max]` pair.
fn bounds(v: &Value) -> Result<[u32; 2]> {
    let n = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
    let pair = match v.as_array() {
        Some(a) if a.len() == 2 => n(&a[0]).zip(n(&a[1])),
        Some(_) => None,
        None => n(v).map(|n| (n, n)),
    };
    match pair {
        Some((lo, hi)) if lo <= hi && hi <= u32::from(u16::MAX) => Ok([lo, hi]),
        _ => bail!("invalid quantity {v}"),
    }
}

fn read_drop(v: &Value, migrations: &[(String, String)]) -> Result<Option<Drop>> {
    let object = v.as_object().context("invalid deconstruct item")?;
    for key in object.keys() {
        ensure!(
            key.starts_with("//")
                || matches!(
                    key.as_str(),
                    "item" | "group" | "count" | "charges" | "prob"
                ),
            "unknown deconstruct item member {key:?}"
        );
    }
    let text = |key: &str| v[key].as_str().map(str::to_owned);
    let mut item = text("item");
    if let Some(id) = &mut item {
        for (old, new) in migrations {
            if id == old {
                id.clone_from(new);
            }
        }
    }
    let group = text("group");
    ensure!(
        item.is_some() != group.is_some(),
        "expected an item or a group"
    );
    let probability = v.get("prob").map_or(Some(100), Value::as_i64);
    let probability = probability.context("invalid probability")?.clamp(0, 100) as u8;
    let drop = Drop {
        item,
        group,
        probability,
        count: v.get("count").map(bounds).transpose()?.unwrap_or([1, 1]),
        charges: v.get("charges").map(bounds).transpose()?,
    };
    Ok((probability > 0).then_some(drop))
}

/// `None` where the object is not a block that CRT can read.
fn read_block(
    v: &Value,
    terrain: bool,
    migrations: &[(String, String)],
) -> Result<Option<Deconstruct>> {
    let drops = match &v["items"] {
        Value::Array(rows) => rows
            .iter()
            .filter_map(|row| read_drop(row, migrations).transpose())
            .collect::<Result<Vec<_>>>()?,
        Value::String(name) => vec![Drop {
            item: None,
            group: Some(name.clone()),
            probability: 100,
            count: [1, 1],
            charges: None,
        }],
        _ => return Ok(None),
    };
    let text = |key: &str| v[key].as_str().map(str::to_owned);
    let result = text("ter_set");
    if terrain && result.is_none() {
        return Ok(None);
    }
    Ok(Some(Deconstruct {
        terrain: result.filter(|_| terrain),
        furniture: text("furn_set").filter(|id| !terrain && id != "f_null"),
        above: terrain && v["deconstruct_above"].as_bool().unwrap_or(false),
        drops,
    }))
}

impl Deconstruct {
    /// Roll the collection, one row for each BN item. Entry by entry: the
    /// chance, the count, then the charges of each copy. BN spends further
    /// draws of its own, so only the chances are the same.
    pub(crate) fn pieces(&self, data: &Catalog, rng: &mut Random) -> Result<Vec<StartingItem>> {
        let draw = |[lo, hi]: [u32; 2], rng: &mut Random| {
            if lo == hi {
                lo
            } else {
                lo + rng.below(u64::from(hi - lo) + 1) as u32
            }
        };
        let mut rows = Vec::new();
        let mut push = |id: &str, charges: Option<u32>| {
            let Some(def) = data.item_definition(id) else {
                return;
            };
            if !data.spawn_enabled(SpawnKind::Item, id) {
                return;
            }
            let charges = charges.and_then(|n| {
                if def.count_by_charges {
                    Some(n.max(1))
                } else {
                    (def.tool_capacity > 0).then(|| n.min(def.tool_capacity))
                }
            });
            rows.push(StartingItem {
                id: id.to_owned(),
                count: 1,
                charges,
                ..Default::default()
            });
        };
        for drop in &self.drops {
            if rng.below(100) >= u64::from(drop.probability) {
                continue;
            }
            for _ in 0..draw(drop.count, rng) {
                if let Some(id) = &drop.item {
                    let charges = drop.charges.map(|range| draw(range, rng));
                    push(id, charges);
                } else if let Some(group) = &drop.group {
                    let mut budget = usize::from(u16::MAX);
                    for (id, count) in data.item_groups.roll(group, rng, &mut budget)? {
                        (0..count).for_each(|_| push(&id, None));
                    }
                }
            }
        }
        Ok(rows)
    }

    /// Id, least and most pieces or charges, for the menu.
    pub fn ranges(&self, data: &Catalog) -> Vec<(String, u32, u32)> {
        let mut rows = Vec::new();
        for drop in &self.drops {
            let least = if drop.probability < 100 {
                0
            } else {
                drop.count[0]
            };
            if let Some(group) = &drop.group {
                for id in data.item_groups.members(group).unwrap_or_default() {
                    rows.push((id, 0, drop.count[1]));
                }
                continue;
            }
            let Some(def) = drop.item.as_deref().and_then(|id| data.item_definition(id)) else {
                continue;
            };
            let each = match drop.charges {
                _ if !def.count_by_charges => [1, 1],
                Some([lo, hi]) => [lo.max(1), hi.max(1)],
                None => [u32::from(def.default_charges.max(1)); 2],
            };
            rows.push((def.id.clone(), least * each[0], drop.count[1] * each[1]));
        }
        rows
    }
}

impl Catalog {
    /// Parse the blocks of the finished tiles and check what they name. A
    /// catalog without item groups has no use for them.
    pub(super) fn read_takedown_blocks(
        &mut self,
        mission_only: bool,
        migrations: &[(String, String)],
    ) -> Result<()> {
        if mission_only {
            return Ok(());
        }
        let mut read = Vec::new();
        for (table, terrain) in [(&self.terrain, true), (&self.furniture, false)] {
            for (id, entry) in &table.entries {
                let Some(raw) = &entry.site.deconstruct else {
                    continue;
                };
                let block = read_block(raw, terrain, migrations)
                    .with_context(|| format!("deconstruct of {id}"))?;
                read.push((terrain, id.clone(), block));
            }
        }
        for (terrain, id, block) in read {
            // A pack without the items or tiles keeps the block unused.
            let known = block.filter(|b| {
                b.terrain
                    .as_deref()
                    .map_or(true, |t| t == "t_null" || self.terrain(t).is_some())
                    && b.furniture
                        .as_deref()
                        .map_or(true, |f| self.furniture(f).is_some())
                    && b.drops.iter().all(|d| {
                        d.item.as_deref().map_or(true, |i| self.has_item(i))
                            && d.group
                                .as_deref()
                                .map_or(true, |g| self.item_groups.contains(g))
                    })
            });
            let Some(block) = known else {
                self.tolerated.push(format!("unusable deconstruct of {id}"));
                continue;
            };
            let table = if terrain {
                &mut self.takedown.terrain
            } else {
                &mut self.takedown.furniture
            };
            table.insert(id, block);
        }
        Ok(())
    }

    pub fn takedown(&self, id: &str) -> Option<&Takedown> {
        self.takedown.plans.get(id)
    }

    pub fn takedowns(&self) -> impl Iterator<Item = &Takedown> {
        self.takedown.plans.values()
    }

    pub fn excluded_builds(&self) -> impl Iterator<Item = &ExcludedBuild> {
        self.takedown.excluded.values()
    }

    pub fn terrain_takedown(&self, id: &str) -> Option<&Deconstruct> {
        self.takedown.terrain.get(id)
    }

    pub fn furniture_takedown(&self, id: &str) -> Option<&Deconstruct> {
        self.takedown.furniture.get(id)
    }

    /// Extend the site rules by everything that taking a tile apart reads.
    /// The products need not exist yet, so the item fingerprint of a
    /// snapshot does not cover them.
    pub(crate) fn takedown_hash(&self, rules: u64) -> Result<u64> {
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&("takedown", rules, &self.takedown.plans))?;
        let mut items = BTreeSet::new();
        let mut groups = BTreeSet::new();
        for (blocks, table) in [
            (&self.takedown.terrain, &self.terrain),
            (&self.takedown.furniture, &self.furniture),
        ] {
            for (id, block) in blocks {
                hash.record(&(id, block, table.entries[id].site.powered))?;
                for drop in &block.drops {
                    items.extend(drop.item.clone());
                    groups.extend(drop.group.clone());
                }
            }
        }
        for (id, entry) in &self.terrain.entries {
            hash.record(&(id, &entry.roof))?;
        }
        for name in &groups {
            hash.record(&(name, self.item_groups.draw_rules(name)))?;
            items.extend(self.item_groups.members(name).unwrap_or_default());
        }
        for id in &items {
            if let Some(d) = self.item_definition(id) {
                hash.record(&(
                    (
                        id,
                        d.count_by_charges,
                        d.default_charges,
                        d.tool_capacity,
                        d.tool_initial,
                    ),
                    (
                        d.volume_ml,
                        d.stack_size,
                        d.liquid,
                        d.flags.contains("NO_DROP"),
                    ),
                    (
                        &d.default_container,
                        self.spawn_enabled(SpawnKind::Item, id),
                        d.battery,
                    ),
                ))?;
            }
        }
        self.bind_drop_sites(&mut hash)?;
        Ok(hash.finish())
    }
}

#[cfg(test)]
#[path = "deconstruct/tests.rs"]
mod tests;
