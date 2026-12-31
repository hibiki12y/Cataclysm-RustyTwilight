//! The relations between all monster factions, resolved once from the
//! MONSTER_FACTION records (src/game/monfaction.cpp).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;

use super::{FactionRelation, Factions};
use crate::fingerprint::Fingerprint;

/// A full table of the directed relations of every faction that the data
/// names. A name outside the table acts as a child of the root faction.
#[derive(Clone, Debug, Default)]
pub(crate) struct Relations {
    index: BTreeMap<String, usize>,
    table: Vec<FactionRelation>,
    rules: u64,
}

impl Relations {
    /// `used` are the factions of the monsters, which need no record.
    pub(crate) fn new<'a>(
        factions: &Factions,
        used: impl Iterator<Item = &'a str>,
    ) -> Result<Self> {
        let mut names: BTreeSet<&str> = used.chain([""]).collect();
        for (name, faction) in &factions.0 {
            names.extend([name.as_str(), faction.parent.as_str()]);
            names.extend(faction.relations.keys().map(String::as_str));
        }
        let mut table = Vec::with_capacity(names.len() * names.len());
        let mut hash = Fingerprint::new();
        for &source in &names {
            hash.update(source.as_bytes());
            hash.update(&[0]);
            for &target in &names {
                table.push(factions.relation(source, target)?);
            }
        }
        let codes: Vec<u8> = table.iter().map(|&relation| relation as u8).collect();
        hash.update(&codes);
        Ok(Self {
            index: names.into_iter().map(str::to_owned).zip(0..).collect(),
            table,
            rules: hash.finish(),
        })
    }

    /// The relation is directed: what `source` thinks of `target`.
    pub(crate) fn between(&self, source: &str, target: &str) -> FactionRelation {
        if self.table.is_empty() {
            return if source == target && !source.is_empty() {
                FactionRelation::Friendly
            } else {
                FactionRelation::ByMood
            };
        }
        let known = |name: &str| self.index.get(name).copied();
        let from = known(source);
        if source == target && !source.is_empty() && from.is_none() {
            return FactionRelation::Friendly;
        }
        // The name of the root faction is empty and comes first.
        let (from, to) = (from.unwrap_or(0), known(target).unwrap_or(0));
        self.table[from * self.index.len() + to]
    }

    /// Changes when a save would meet other relations.
    pub(crate) fn rules(&self) -> u64 {
        self.rules
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FactionRelation::{ByMood, Friendly, Hate, Neutral};

    fn resolve(records: &[serde_json::Value]) -> Result<Relations> {
        let mut factions = Factions::default();
        for record in records {
            factions.add(&record.to_string())?;
        }
        Relations::new(&factions, ["zombie", "lone"].into_iter())
    }

    /// The relations of the shipped factions: the four lists, what a child
    /// takes from its base and the direction of an entry. The values are those
    /// of monfactions::finalize for data/json/monster_factions.json.
    #[test]
    fn the_core_factions_resolve_as_in_bn() {
        let data: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../../../data/json/monster_factions.json"))
                .unwrap();
        let table = resolve(&data).unwrap();
        for (source, target, relation) in [
            ("zombie", "roach", ByMood),
            ("roach", "zombie", Hate),
            ("bee", "zombie", ByMood),
            ("wasp", "bee", Hate),
            ("dragonfly", "wasp", Hate),
            ("roach", "bee", ByMood),
            ("zombie", "cult", Friendly),
            ("cult", "nether", Neutral),
            ("zombie", "nether", Neutral),
            ("nether", "zombie", Neutral),
            ("nurse_bot", "zombie", ByMood),
            ("nurse_bot", "small_animal", Neutral),
            ("cop_bot", "zombie", ByMood),
            ("zombie", "cop_bot", ByMood),
            ("dog", "small_animal", Friendly),
            ("small_animal", "dog", ByMood),
            ("zombie", "zombie", Friendly),
            ("jabberwock", "jabberwock", ByMood),
            ("insect", "insect", ByMood),
            ("roach", "roach", Friendly),
            ("centipede", "spider", Neutral),
            ("centipede", "dog", Hate),
            ("fungus", "zombie", ByMood),
            ("zombie", "ant", ByMood),
        ] {
            assert_eq!(table.between(source, target), relation, "{source} {target}");
        }
    }

    /// The factions of a mod join the same table: DinoMod declares that its
    /// small hunters hate small animals, a faction of the core data.
    #[test]
    fn a_mod_adds_its_factions() {
        let mut data: Vec<serde_json::Value> = Vec::new();
        for text in [
            include_str!("../../../../data/json/monster_factions.json"),
            include_str!("../../../../data/mods/DinoMod/monster_factions.json"),
        ] {
            data.extend(serde_json::from_str::<Vec<serde_json::Value>>(text).unwrap());
        }
        let table = resolve(&data).unwrap();
        assert_eq!(table.between("small_predator", "small_animal"), Hate);
        assert_eq!(table.between("small_animal", "small_predator"), ByMood);
        // The base small_animal makes the two kinds of prey one side.
        assert_eq!(table.between("small_predator", "small_predator"), ByMood);
    }

    /// A faction without a record is a child of the root, a second record adds
    /// to the first one and a loop of bases is refused.
    #[test]
    fn unknown_names_and_bad_records() {
        let records = [
            serde_json::json!({"name":"","by_mood":[""]}),
            serde_json::json!({"name":"zombie","hate":"prey","neutral":"other"}),
            serde_json::json!({"name":"zombie","friendly":"other"}),
        ];
        let table = resolve(&records).unwrap();
        assert_eq!(table.between("zombie", "prey"), Hate);
        assert_eq!(table.between("zombie", "other"), Friendly);
        assert_eq!(table.between("stranger", "stranger"), Friendly);
        assert_eq!(table.between("stranger", "zombie"), ByMood);
        assert_eq!(table.between("lone", "stranger"), ByMood);
        let rules = table.rules();
        assert_eq!(rules, resolve(&records).unwrap().rules());
        assert_ne!(rules, resolve(&records[..2]).unwrap().rules());
        let cycle = [
            serde_json::json!({"name":"a","base_faction":"b"}),
            serde_json::json!({"name":"b","base_faction":"a"}),
        ];
        assert!(resolve(&cycle).is_err());
    }
}
