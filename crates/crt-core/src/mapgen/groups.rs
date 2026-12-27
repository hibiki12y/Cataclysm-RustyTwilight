//! BN monster group draws with and without a population budget. See src/mongroup.cpp.
//! Project the group table at BN's default start (spring, 08:00 on the day of the cataclysm).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;

use super::spawn::{Range, SpawnRolls};
use super::{check_cycles, Spawn, SpawnKind};
use crate::{random::Random, Catalog, Point};

#[derive(Debug, Default)]
pub(crate) struct MonsterGroups(BTreeMap<String, Group>);

#[derive(Debug, Default)]
struct Group {
    is_animal: bool,
    fallback: Option<String>,
    total: u64,
    frequencies: u64,
    entries: Vec<Member>,
}

#[derive(Debug)]
struct Member {
    frequency: u32,
    target: Target,
    pack_size: Range,
    cost_multiplier: u32,
}

#[derive(Debug, serde::Serialize)]
enum Target {
    Monster(String),
    Group(String),
}

#[derive(Deserialize)]
struct Record {
    #[serde(alias = "name")]
    id: String,
    #[serde(default, rename = "override")]
    replace: bool,
    default: Option<String>,
    is_animal: Option<bool>,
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
    #[serde(default, deserialize_with = "crate::present")]
    pack_size: Option<[u16; 2]>,
    #[serde(default, deserialize_with = "crate::present")]
    cost_multiplier: Option<u32>,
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
                    "week" | "weeks" | "w" => 604800,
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
        if let Some(animal) = record.is_animal {
            self.is_animal = animal;
        }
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
            let target = match (entry.monster, entry.monster_group) {
                (Some(id), None) => Target::Monster(id),
                (None, Some(id)) => Target::Group(id),
                _ => bail!("expected exactly one of monster and monster_group"),
            };
            // GetResultFromGroup only rolls packs when the maximum exceeds one.
            // In particular GROUP_WATER_TOWER_TANK's [0, 1] always contributes one.
            self.entries.push(Member {
                frequency: if active { frequency } else { 0 },
                target,
                pack_size: if max > 1 {
                    Range::Pair([min, max])
                } else {
                    Range::Fixed(1)
                },
                cost_multiplier: entry.cost_multiplier.unwrap_or(1),
            });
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

    /// A single draw can scan an entire sparse group, even if it yields no monster.
    fn draw(&self, rng: &mut Random, remaining: &mut usize) -> Result<Option<&Member>> {
        *remaining = remaining
            .checked_sub(self.entries.len().max(1))
            .context("monster group expansion too large")?;
        Ok(self.ticket(rng.below(self.total)))
    }

    fn ticket(&self, mut roll: u64) -> Option<&Member> {
        for member in &self.entries {
            if roll < u64::from(member.frequency) {
                return Some(member);
            }
            roll -= u64::from(member.frequency);
        }
        None
    }

    fn subgroups(&self) -> impl Iterator<Item = &String> {
        self.entries.iter().filter_map(|m| match &m.target {
            Target::Group(id) => Some(id),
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
            for member in &group.entries {
                match &member.target {
                    Target::Monster(id) => check(id)?,
                    Target::Group(id) => ensure!(
                        self.0.contains_key(id),
                        "monster group {name}: unknown subgroup {id}"
                    ),
                }
            }
        }
        check_cycles("monster group", &self.0, Group::subgroups)
    }

    fn get(&self, id: &str) -> Result<&Group> {
        self.0
            .get(id)
            .with_context(|| format!("unknown monster group {id}"))
    }

    /// BN's `GetMonstersFromGroup`: the default and then every monster in
    /// data order. Frequencies and conditions count for nothing.
    pub(crate) fn members(&self, id: &str) -> Result<Vec<&str>> {
        let group = self.get(id)?;
        let entries = group
            .entries
            .iter()
            .filter_map(|member| match &member.target {
                Target::Monster(id) => Some(id),
                Target::Group(_) => None,
            });
        Ok(group
            .fallback
            .iter()
            .chain(entries)
            .map(String::as_str)
            .collect())
    }

    /// The monsters that the group names itself, with their weights, as BN's
    /// cloning rules draw them.
    pub(crate) fn weighted(&self, id: &str) -> Vec<(&str, u32)> {
        self.0.get(id).map_or_else(Vec::new, |group| {
            group
                .entries
                .iter()
                .filter_map(|member| match &member.target {
                    Target::Monster(id) => Some((id.as_str(), member.frequency)),
                    Target::Group(_) => None,
                })
                .filter(|&(_, frequency)| frequency > 0)
                .collect()
        })
    }

    pub(crate) fn is_animal(&self, id: &str) -> bool {
        self.0.get(id).is_some_and(|group| group.is_animal)
    }

    pub(crate) fn contains(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    /// A single placement must support every reachable subgroup before drawing a ticket.
    pub(crate) fn validate_single(&self, id: &str) -> Result<()> {
        let mut pending = vec![id];
        let mut visited = BTreeSet::new();
        while let Some(name) = pending.pop() {
            if !visited.insert(name) {
                continue;
            }
            for member in &self.get(name)?.entries {
                if let Target::Group(id) = &member.target {
                    ensure!(
                        member.pack_size.bounds().1 == 1,
                        "multiple draws from subgroup {id} are unsupported"
                    );
                    pending.push(id);
                }
            }
        }
        Ok(())
    }

    /// The projection used by a single upgrade draw. Mature actors and
    /// pending upgrades must resolve to the same table after a restore.
    pub(crate) fn growth_hash(&self, hash: &mut crate::fingerprint::Fingerprint) -> Result<()> {
        for (id, g) in &self.0 {
            hash.record(&(id, g.total, &g.fallback))?;
            for entry in &g.entries {
                hash.record(&(entry.frequency, &entry.target, entry.pack_size.bounds()))?;
            }
        }
        Ok(())
    }

    pub(crate) fn pick<'a>(
        &'a self,
        id: &str,
        rng: &mut Random,
        remaining: &mut usize,
    ) -> Result<Option<&'a str>> {
        let mut next = id;
        let mut fallback = None;
        for _ in 0..self.0.len() {
            let group = self.get(next)?;
            fallback = group.fallback.as_deref().or(fallback);
            let Some(member) = group.draw(rng, remaining)? else {
                return Ok(fallback);
            };
            match &member.target {
                Target::Monster(id) => return Ok(Some(id)),
                Target::Group(id) => {
                    ensure!(
                        member.pack_size.bounds().1 == 1,
                        "multiple draws from subgroup {id} are unsupported"
                    );
                    next = id;
                }
            }
        }
        bail!("unknown or cyclic monster group {next}")
    }

    /// The BN submap loop increments its draw index while each draw also
    /// reduces the remaining population by the pack's full cost.
    pub(crate) fn horde_population(&self, remaining: u64, rng: &mut Random) -> Result<Vec<Spawn>> {
        self.population("GROUP_ZOMBIE", remaining, rng)
    }

    /// Draw packs of one group until its population is spent. An absent
    /// group draws nothing.
    pub(crate) fn population(
        &self,
        id: &str,
        mut remaining: u64,
        rng: &mut Random,
    ) -> Result<Vec<Spawn>> {
        let mut rolls = SpawnRolls::default();
        if self.contains(id) {
            while remaining > 0 {
                let cost = self.draw_pack(id, Point { x: 0, y: 0 }, rng, &mut rolls)?;
                remaining = remaining.saturating_sub(cost.saturating_add(1));
            }
        }
        Ok(rolls.spawns)
    }

    /// Draw once at one spawn point. A subgroup's pack rolls its children independently.
    /// A leaf's pack is one result with several creatures and can overspend the budget.
    pub(crate) fn draw_pack(
        &self,
        id: &str,
        position: Point,
        rng: &mut Random,
        out: &mut SpawnRolls,
    ) -> Result<u64> {
        enum Step<'a> {
            Draw(&'a Group),
            Default(&'a str, usize),
        }
        out.reserve(1)?;
        let mut pending = vec![Step::Draw(self.get(id)?)];
        let mut cost = 0;
        let mut results = 0;
        while let Some(step) = pending.pop() {
            let (id, count) = match step {
                Step::Draw(group) => {
                    if let Some(member) = group.draw(rng, &mut out.group_budget)? {
                        let count = member.pack_size.pick(rng);
                        match &member.target {
                            Target::Monster(id) => {
                                cost +=
                                    (u64::from(member.cost_multiplier) * u64::from(count)).max(1);
                                (id.as_str(), count)
                            }
                            Target::Group(id) => {
                                // Charge all child draws before growing the stack, including misses.
                                out.reserve(count)?;
                                let child = self.get(id)?;
                                if let Some(fallback) = &group.fallback {
                                    pending.push(Step::Default(fallback, results));
                                }
                                pending.extend((0..count).map(|_| Step::Draw(child)));
                                continue;
                            }
                        }
                    } else if let Some(fallback) = &group.fallback {
                        (fallback.as_str(), 1)
                    } else {
                        continue;
                    }
                }
                Step::Default(id, before) if before == results => (id, 1),
                Step::Default(..) => continue,
            };
            results += 1;
            if count != 0 {
                out.spawns.push(Spawn::new(
                    SpawnKind::Monster,
                    id,
                    position,
                    u32::from(count),
                ));
            }
        }
        // A missed top-level ticket costs one. Also guarantee progress when every nested
        // group misses, even if this group only points at an empty subgroup.
        Ok(cost.max(1))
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
            .map(|n| match g.ticket(n).map(|m| &m.target) {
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
        let mut remaining = 100;
        assert_eq!(
            groups.pick("inner", &mut rng, &mut remaining).unwrap(),
            None
        );
        assert_eq!(
            groups.pick("outer", &mut rng, &mut remaining).unwrap(),
            Some("mon_a")
        );
        groups
            .add(r#"{"name":"inner","monsters":[{"monster":"mon_b","freq":2}],"auto_total":true}"#)
            .unwrap();
        assert_eq!(
            groups.pick("outer", &mut rng, &mut remaining).unwrap(),
            Some("mon_b")
        );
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

    /// Two draws from the same subgroup can give different packs. Only leaf costs count,
    /// including the minimum debit of one for a zero cost multiplier.
    #[test]
    fn nested_packs_draw_independently_and_charge_leaf_costs() {
        let mut groups = MonsterGroups::default();
        groups
            .add(
                r#"{"id":"outer","default":"mon_b","monsters":[
            {"monster_group":"inner","freq":1000,"pack_size":[2,2],"cost_multiplier":100}
        ]}"#,
            )
            .unwrap();
        groups
            .add(
                r#"{"id":"inner","monsters":[
            {"monster":"mon_a","weight":1,"pack_size":[3,3],"cost_multiplier":2},
            {"monster":"mon_b","weight":1,"pack_size":[4,4],"cost_multiplier":0}
        ]}"#,
            )
            .unwrap();
        groups.validate(&catalog()).unwrap();
        let mut out = SpawnRolls::default();
        let pos = Point { x: 3, y: 6 };
        let cost = groups
            .draw_pack("outer", pos, &mut Random(0), &mut out)
            .unwrap();
        assert_eq!(cost, 7);
        let packs: Vec<_> = out
            .spawns
            .iter()
            .map(|s| (s.id.as_str(), s.count, s.position))
            .collect();
        assert_eq!(packs, [("mon_a", 3, pos), ("mon_b", 4, pos)]);
    }

    /// Empty nested draws trigger the parent default once. A child with its own default
    /// produces one result per child draw and suppresses the parent fallback.
    #[test]
    fn group_defaults_apply_after_all_child_draws() {
        let mut groups = MonsterGroups::default();
        groups
            .add(
                r#"{"id":"outer","default":"mon_a","monsters":[
            {"monster_group":"inner","freq":1000,"pack_size":[2,2]}
        ]}"#,
            )
            .unwrap();
        let mut out = SpawnRolls::default();
        let mut rng = Random(0);
        for fallback in ["mon_null", "mon_b"] {
            groups
                .add(&format!(r#"{{"id":"inner","default":"{fallback}"}}"#))
                .unwrap();
            let cost = groups
                .draw_pack("outer", Point { x: 0, y: 0 }, &mut rng, &mut out)
                .unwrap();
            assert_eq!(cost, 1);
        }
        let ids: Vec<_> = out.spawns.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["mon_a", "mon_b", "mon_b"]);
    }

    /// BN rolls a pack only when max > 1. For [0,2], a zero draw costs one but adds no marker.
    #[test]
    fn zero_pack_draws_never_leave_empty_markers() {
        let mut groups = MonsterGroups::default();
        for max in [1, 2] {
            groups
                .add(&format!(
                    r#"{{"id":"g","override":true,"monsters":[
                {{"monster":"mon_a","freq":1000,"pack_size":[0,{max}]}}
            ]}}"#
                ))
                .unwrap();
            let mut out = SpawnRolls::default();
            let cost = groups
                .draw_pack("g", Point { x: 0, y: 0 }, &mut Random(0), &mut out)
                .unwrap();
            assert_eq!(cost, 1);
            assert_eq!(out.spawns.len(), usize::from(max == 1));
            assert!(out.spawns.iter().all(|s| s.count == 1));
        }
    }

    /// Single placements and packs share the cost of scanning a sparse subgroup.
    #[test]
    fn sparse_groups_charge_every_draw_against_the_map_budget() {
        let mut groups = MonsterGroups::default();
        groups
            .add(r#"{"id":"outer","monsters":[{"monster_group":"inner","freq":1000}]}"#)
            .unwrap();
        groups
            .add(
                r#"{"id":"inner","monsters":[
            {"monster":"mon_a","freq":0},{"monster":"mon_b","freq":1000}
        ]}"#,
            )
            .unwrap();
        let mut rng = Random(42);
        let mut out = SpawnRolls::default();
        out.group_budget = 5;
        assert_eq!(
            groups
                .pick("outer", &mut rng, &mut out.group_budget)
                .unwrap(),
            Some("mon_b")
        );
        assert_eq!(out.group_budget, 2);
        let err = groups
            .draw_pack("outer", Point { x: 0, y: 0 }, &mut rng, &mut out)
            .unwrap_err();
        assert!(err
            .to_string()
            .contains("monster group expansion too large"));
        assert!(out.spawns.is_empty());
    }

    /// Reserve a nested pack before expanding it, even if its children always miss.
    #[test]
    fn nested_pack_cannot_bypass_the_attempt_limit() {
        let mut groups = MonsterGroups::default();
        groups
            .add(
                r#"{"id":"g","monsters":[
            {"monster_group":"empty","freq":1000,"pack_size":[65535,65535]}
        ]}"#,
            )
            .unwrap();
        groups.add(r#"{"id":"empty"}"#).unwrap();
        let mut out = SpawnRolls::default();
        let err = groups
            .draw_pack("g", Point { x: 0, y: 0 }, &mut Random(0), &mut out)
            .unwrap_err();
        assert!(err
            .to_string()
            .contains("too many mapgen placement attempts"));
        assert!(out.spawns.is_empty());
    }

    /// Invalid ranges or ambiguous choices cannot be left for the random number generator.
    #[test]
    fn rejects_malformed_groups() {
        for record in [
            r#"{"id":"x","freq_total":0}"#,
            r#"{"id":"x","monsters":[{"monster":"mon_a","monster_group":"x","freq":1}]}"#,
            r#"{"id":"x","monsters":[{"monster":"mon_a","weight":3,"freq":1}]}"#,
            r#"{"id":"x","monsters":[{"monster":"mon_a","weight":1,"pack_size":[4,2]}]}"#,
            r#"{"id":"x","monsters":[{"monster":"mon_a","weight":1,"pack_size":null}]}"#,
            r#"{"id":"x","monsters":[{"monster":"mon_a","freq":1,"cost_multiplier":-1}]}"#,
            r#"{"id":"x","monsters":[{"monster":"mon_a","freq":1,"cost_multiplier":null}]}"#,
        ] {
            assert!(MonsterGroups::default().add(record).is_err(), "{record}");
        }
    }
}
