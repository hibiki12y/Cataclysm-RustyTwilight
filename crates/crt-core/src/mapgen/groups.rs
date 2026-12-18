//! Single-monster mapgen uses MonsterGroupManager::GetResultFromGroup with no population budget.
//! Project the group table at BN's default start (spring, 08:00 on the day of the cataclysm).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;

use super::check_cycles;
use crate::{random::Random, Catalog};

#[derive(Debug, Default)]
pub(crate) struct MonsterGroups(BTreeMap<String, Group>);

#[derive(Debug, Default)]
struct Group {
    fallback: Option<String>,
    total: u64,
    frequencies: u64,
    entries: Vec<(u32, Target)>,
}

#[derive(Debug)]
enum Target {
    Monster(String),
    Group { id: String, multiple: bool },
}

#[derive(Deserialize)]
struct Record {
    #[serde(alias = "name")]
    id: String,
    #[serde(default, rename = "override")]
    replace: bool,
    default: Option<String>,
    freq_total: Option<u32>,
    #[serde(default)]
    auto_total: bool,
    #[serde(default)]
    monsters: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    monster: Option<String>,
    monster_group: Option<String>,
    freq: Option<u32>,
    weight: Option<u32>,
    pack_size: Option<[u32; 2]>,
    starts: Option<Time>,
    ends: Option<Time>,
    #[serde(default)]
    conditions: Vec<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Time {
    Hours(u32),
    Duration(String),
}

impl Time {
    fn seconds(&self) -> Result<u64> {
        let (amount, scale) = match self {
            Self::Hours(n) => (*n, 3600),
            Self::Duration(text) => {
                let (n, unit) = text
                    .split_once(' ')
                    .context("expected a duration and unit")?;
                let scale = match unit {
                    "second" | "seconds" | "s" => 1,
                    "minute" | "minutes" | "m" => 60,
                    "hour" | "hours" | "h" => 3600,
                    "day" | "days" | "d" => 86400,
                    _ => bail!("unsupported monster group duration {text:?}"),
                };
                (n.parse()?, scale)
            }
        };
        Ok(u64::from(amount) * scale)
    }
}

impl Entry {
    fn active(&self) -> Result<bool> {
        // BN scales starts and ends by the default MONSTER_UPGRADE_FACTOR (2.0).
        let now = 8 * 3600;
        let starts = self
            .starts
            .as_ref()
            .map(Time::seconds)
            .transpose()?
            .unwrap_or(0);
        let ends = self
            .ends
            .as_ref()
            .map(Time::seconds)
            .transpose()?
            .unwrap_or(0);
        let matches = |allowed: &[&str], current: &str| {
            !self
                .conditions
                .iter()
                .any(|c| allowed.contains(&c.as_str()))
                || self.conditions.iter().any(|c| c == current)
        };
        Ok(starts * 2 < now
            && (ends == 0 || ends * 2 > now)
            && matches(&["SPRING", "SUMMER", "AUTUMN", "WINTER"], "SPRING")
            && matches(&["DAY", "NIGHT", "DAWN", "DUSK"], "DAY"))
    }
}

impl Group {
    fn load(&mut self, record: Record) -> Result<()> {
        if let Some(id) = record.default {
            self.fallback = (id != "mon_null").then_some(id);
        }
        let mut weights = 0_u64;
        for entry in record.monsters {
            let frequency = match (entry.freq, entry.weight) {
                (Some(n), None) => n,
                (None, Some(n)) => {
                    weights += u64::from(n);
                    n
                }
                _ => bail!("expected exactly one of freq and weight"),
            };
            self.frequencies += u64::from(frequency);
            let active = entry.active()?;
            let [min, max] = entry.pack_size.unwrap_or([1, 1]);
            ensure!(min <= max, "invalid monster group pack_size");
            // jmapgen_monster ignores the leaf result's pack size. A subgroup pack, however,
            // would produce several separate results, outside this single-draw projection.
            let target = match (entry.monster, entry.monster_group) {
                (Some(id), None) => Target::Monster(id),
                (None, Some(id)) => Target::Group {
                    id,
                    multiple: max > 1,
                },
                _ => bail!("expected exactly one of monster and monster_group"),
            };
            self.entries
                .push((if active { frequency } else { 0 }, target));
        }
        // Inactive entries never consume a ticket, but still contribute to the original total.
        let base = record.freq_total.map(u64::from).unwrap_or(self.total);
        self.total = if record.auto_total {
            self.frequencies
        } else if base == 1000 && weights != 0 {
            weights
        } else {
            base + weights
        };
        ensure!(self.total > 0, "empty monster group frequency range");
        Ok(())
    }

    fn ticket(&self, mut roll: u64) -> Option<&Target> {
        for (frequency, target) in &self.entries {
            if roll < u64::from(*frequency) {
                return Some(target);
            }
            roll -= u64::from(*frequency);
        }
        None
    }

    fn subgroups(&self) -> impl Iterator<Item = &String> {
        self.entries.iter().filter_map(|(_, target)| match target {
            Target::Group { id, .. } => Some(id),
            Target::Monster(_) => None,
        })
    }
}

impl MonsterGroups {
    pub(crate) fn add(&mut self, text: &str) -> Result<()> {
        let record: Record = serde_json::from_str(text)?;
        ensure!(!record.id.is_empty(), "empty monster group id");
        let id = record.id.clone();
        // GROUP_BEARS and GROUP_MOOSE each have two definitions in the base game.
        if record.replace {
            self.0.remove(&id);
        }
        self.0
            .entry(id.clone())
            .or_insert_with(|| Group {
                total: 1000,
                ..Group::default()
            })
            .load(record)
            .with_context(|| format!("monster group {id}"))
    }

    /// Check inactive choices too. A typo must fail before the first random draw.
    pub(crate) fn validate(&self, catalog: &Catalog) -> Result<()> {
        for (name, group) in &self.0 {
            let check = |id: &str| -> Result<()> {
                ensure!(
                    catalog.has_monster(id),
                    "monster group {name}: unknown monster {id}"
                );
                Ok(())
            };
            if let Some(id) = &group.fallback {
                check(id)?;
            }
            for (_, target) in &group.entries {
                match target {
                    Target::Monster(id) => check(id)?,
                    Target::Group { id, .. } => ensure!(
                        self.0.contains_key(id),
                        "monster group {name}: unknown subgroup {id}"
                    ),
                }
            }
        }
        check_cycles("monster group", &self.0, Group::subgroups)
    }

    /// A single placement must support every reachable subgroup before drawing a ticket.
    pub(crate) fn validate_single(&self, id: &str) -> Result<()> {
        let mut pending = vec![id];
        let mut visited = BTreeSet::new();
        while let Some(name) = pending.pop() {
            if !visited.insert(name) {
                continue;
            }
            let group = self
                .0
                .get(name)
                .with_context(|| format!("unknown monster group {name}"))?;
            for (_, target) in &group.entries {
                if let Target::Group { id, multiple } = target {
                    ensure!(
                        !multiple,
                        "multiple draws from subgroup {id} are unsupported"
                    );
                    pending.push(id);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn pick<'a>(&'a self, id: &str, rng: &mut Random) -> Result<Option<&'a str>> {
        let mut next = id;
        let mut fallback = None;
        for _ in 0..self.0.len() {
            let group = self
                .0
                .get(next)
                .with_context(|| format!("unknown monster group {next}"))?;
            fallback = group.fallback.as_deref().or(fallback);
            match group.ticket(rng.below(group.total)) {
                None => return Ok(fallback),
                Some(Target::Monster(id)) => return Ok(Some(id)),
                Some(Target::Group {
                    id,
                    multiple: false,
                }) => next = id,
                Some(Target::Group { id, multiple: true }) => {
                    bail!("multiple draws from subgroup {id} are unsupported")
                }
            }
        }
        bail!("unknown or cyclic monster group {next}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        Catalog::from_json(
            r#"[{"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":"."},
            {"type":"MONSTER","id":"mon_a"},{"type":"MONSTER","id":"mon_b"}]"#,
        )
        .unwrap()
    }

    /// Enumerate all seven tickets. Only entries eligible at 08:00 in spring consume tickets.
    #[test]
    fn initial_time_filters_entries_without_rescaling_the_total() {
        let mut groups = MonsterGroups::default();
        groups.add(r#"{"name":"wild","monsters":[
            {"monster":"mon_a","weight":1,"starts":4},
            {"monster":"mon_a","weight":1,"ends":"4 hours"},
            {"monster":"mon_a","weight":1,"conditions":["WINTER"]},
            {"monster":"mon_a","weight":1,"conditions":["NIGHT","DUSK"]},
            {"monster":"mon_b","weight":2,"conditions":["DAY","SPRING","SUMMER"],"starts":3,"ends":"1 day"},
            {"monster":"mon_a","weight":1}]}"#).unwrap();
        let g = &groups.0["wild"];
        let tickets: Vec<_> = (0..g.total)
            .map(|n| match g.ticket(n) {
                Some(Target::Monster(id)) => id.as_str(),
                None => "-",
                _ => panic!("unexpected subgroup"),
            })
            .collect();
        assert_eq!(tickets, ["mon_b", "mon_b", "mon_a", "-", "-", "-", "-"]);
    }

    /// The parent's default is used if the selected subgroup cannot place any monster.
    #[test]
    fn null_and_nested_fallbacks() {
        let mut groups = MonsterGroups::default();
        groups.add(r#"{"id":"outer","default":"mon_a","monsters":[{"monster_group":"inner","freq":1000}]}"#).unwrap();
        groups
            .add(r#"{"name":"inner","default":"mon_null"}"#)
            .unwrap();
        groups.validate(&catalog()).unwrap();
        let mut rng = Random(42);
        assert_eq!(groups.pick("inner", &mut rng).unwrap(), None);
        assert_eq!(groups.pick("outer", &mut rng).unwrap(), Some("mon_a"));
        groups
            .add(r#"{"name":"inner","monsters":[{"monster":"mon_b","freq":2}],"auto_total":true}"#)
            .unwrap();
        assert_eq!(groups.pick("outer", &mut rng).unwrap(), Some("mon_b"));
    }

    /// Later definitions append, unless override explicitly replaces the earlier definition.
    #[test]
    fn group_extensions_keep_legacy_and_weighted_counts() {
        let mut groups = MonsterGroups::default();
        groups
            .add(r#"{"name":"g","freq_total":12,"monsters":[{"monster":"mon_a","freq":5}]}"#)
            .unwrap();
        groups
            .add(r#"{"name":"g","monsters":[{"monster":"mon_b","weight":4}]}"#)
            .unwrap();
        assert_eq!(groups.0["g"].total, 16);
        assert_eq!(groups.0["g"].entries.len(), 2);
        groups
            .add(r#"{"id":"g","override":true,"default":"mon_a"}"#)
            .unwrap();
        assert_eq!(groups.0["g"].total, 1000);
        assert!(groups.0["g"].entries.is_empty());
    }

    /// Group and monster references are validated even when their frequency is zero.
    #[test]
    fn rejects_invalid_group_links_before_sampling() {
        let data = catalog();
        for (text, why) in [
            (
                r#"{"id":"g","monsters":[{"monster_group":"g","freq":0}]}"#,
                "cycle",
            ),
            (
                r#"{"id":"g","monsters":[{"monster_group":"missing","freq":0}]}"#,
                "missing",
            ),
            (
                r#"{"id":"g","monsters":[{"monster":"absent","freq":0}]}"#,
                "absent",
            ),
            (r#"{"id":"g","default":"absent"}"#, "absent"),
        ] {
            let mut groups = MonsterGroups::default();
            groups.add(text).unwrap();
            let error = groups.validate(&data).unwrap_err();
            assert!(error.to_string().contains(why), "{error}");
        }
    }

    /// Even a rare nested pack needs several draws. Only a leaf pack can use a single draw.
    #[test]
    fn checks_subgroup_packs_only_for_single_placements() {
        let mut groups = MonsterGroups::default();
        groups
            .add(r#"{"id":"outer","monsters":[{"monster_group":"inner","freq":1}]}"#)
            .unwrap();
        groups
            .add(r#"{"id":"inner","monsters":[{"monster_group":"pack","freq":1,"pack_size":[1,3]}]}"#)
            .unwrap();
        groups
            .add(r#"{"id":"pack","monsters":[{"monster":"mon_a","freq":1,"pack_size":[1,3]}]}"#)
            .unwrap();
        groups.validate(&catalog()).unwrap();
        groups.validate_single("pack").unwrap();
        let error = groups.validate_single("outer").unwrap_err();
        assert!(
            error
                .to_string()
                .contains("multiple draws from subgroup pack"),
            "{error}"
        );
        assert!(groups.validate_single("missing").is_err());
    }

    /// Invalid ranges or ambiguous choices cannot be left for the random number generator.
    #[test]
    fn rejects_malformed_groups() {
        for record in [
            r#"{"id":"x","freq_total":0}"#,
            r#"{"id":"x","monsters":[{"monster":"mon_a","monster_group":"x","freq":1}]}"#,
            r#"{"id":"x","monsters":[{"monster":"mon_a","weight":3,"freq":1}]}"#,
            r#"{"id":"x","monsters":[{"monster":"mon_a","weight":1,"pack_size":[4,2]}]}"#,
        ] {
            assert!(MonsterGroups::default().add(record).is_err(), "{record}");
        }
    }
}
