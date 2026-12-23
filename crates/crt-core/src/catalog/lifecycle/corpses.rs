//! What BN reads about a body: the whole harvest list, the functions it calls
//! when a creature dies, and the blood, gibs and size of a species.

use super::super::{Catalog, MonsterDefinition};
use crate::{fingerprint::Fingerprint, FieldKind, SpawnKind};
use anyhow::{anyhow, ensure, Result};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Flesh,
    Bone,
    Skin,
    Offal,
    Blood,
    Bionic,
    BionicGroup,
    Other,
}

impl Part {
    fn read(name: &str) -> Self {
        match name {
            "flesh" => Self::Flesh,
            "bone" => Self::Bone,
            "skin" => Self::Skin,
            "offal" => Self::Offal,
            "blood" => Self::Blood,
            "bionic" => Self::Bionic,
            "bionic_group" => Self::BionicGroup,
            _ => Self::Other,
        }
    }
}

/// One harvest entry with every number that BN reads.
#[derive(Clone, Debug, Serialize)]
pub struct Yield {
    pub drop: String,
    pub part: Part,
    pub mass_ratio: f32,
    pub base: [f32; 2],
    pub scale: [f32; 2],
    pub max: i32,
    pub flags: BTreeSet<String>,
    pub faults: BTreeSet<String>,
}

/// BN's assign of a pair: one number sets both ends, and they are sorted.
fn pair(row: &Value, key: &str, default: f32) -> Result<[f32; 2]> {
    let Some(value) = row.get(key) else {
        return Ok([default; 2]);
    };
    let number = |v: &Value| v.as_f64().map(|n| n as f32);
    let [lo, hi] = match value.as_array().map(Vec::as_slice) {
        Some([a, b]) => [number(a), number(b)],
        _ => [number(value); 2],
    }
    .map(|n| n.ok_or_else(|| anyhow!("invalid harvest {key}")));
    let (lo, hi) = (lo?, hi?);
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    ensure!(lo >= -1000. && hi.is_finite(), "invalid harvest {key}");
    Ok([lo, hi])
}

fn entry(row: &Value) -> Result<Yield> {
    let strings = |key: &str| {
        let list = row[key].as_array().into_iter().flatten();
        list.filter_map(|v| v.as_str().map(str::to_owned)).collect()
    };
    let mass_ratio = row["mass_ratio"].as_f64().unwrap_or(0.) as f32;
    ensure!(
        mass_ratio.is_finite() && mass_ratio >= 0.,
        "invalid harvest mass ratio"
    );
    let max = row["max"].as_i64().unwrap_or(1000);
    ensure!(max >= 1, "invalid harvest max");
    Ok(Yield {
        drop: row["drop"].as_str().unwrap_or("null").into(),
        part: Part::read(row["type"].as_str().unwrap_or("null")),
        mass_ratio,
        base: pair(row, "base_num", 1.)?,
        scale: pair(row, "scale_num", 0.)?,
        max: i32::try_from(max).unwrap_or(i32::MAX),
        flags: strings("flags"),
        faults: strings("faults"),
    })
}

/// The entries of one harvest list, in their order.
pub(in crate::catalog) fn yields(row: &Value) -> Result<Vec<Yield>> {
    let entries = row["entries"].as_array();
    let entries = entries.ok_or_else(|| anyhow!("missing harvest entries"))?;
    entries.iter().map(entry).collect()
}

/// What BN calls when a creature dies, resolved like `mtype::dies` and
/// `on_death`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Callbacks {
    functions: BTreeSet<String>,
    spawns: bool,
    error: Option<String>,
}

impl Callbacks {
    /// An object `on_death` wins over the member `death_function`. BN puts
    /// NORMAL in while a row loads, only when there is no function and no
    /// spawn, so a child keeps the NORMAL of its parent.
    pub(super) fn apply(&mut self, row: &Value) {
        let read = match row.get("on_death").filter(|v| v.is_object()) {
            Some(on_death) => {
                let near = &on_death["spawn_mon_near"]["ids"];
                self.spawns |= on_death["spawn_mon"].is_string()
                    || near.as_array().is_some_and(|ids| !ids.is_empty());
                super::super::items::tags(on_death, "death_function", &mut self.functions)
            }
            None => super::super::items::tags(row, "death_function", &mut self.functions),
        };
        if let Err(e) = read {
            self.error = Some(format!("{e:#}"));
        }
        if self.functions.is_empty() && !self.spawns {
            self.functions.insert("NORMAL".into());
        }
    }

    fn has(&self, id: &str) -> bool {
        self.functions.contains(id)
    }
}

impl MonsterDefinition {
    pub(crate) fn blood(&self) -> Option<FieldKind> {
        let flag = |f: &str| self.flags.contains(f);
        let made = |m: &str| self.life.materials.contains(m);
        Some(if flag("ACID_BLOOD") {
            FieldKind::Acid
        } else if flag("BILE_BLOOD") {
            FieldKind::Bile
        } else if flag("LARVA") || flag("ARTHROPOD_BLOOD") {
            FieldKind::BloodInvertebrate
        } else if made("veggy") {
            FieldKind::BloodVeggy
        } else if made("iflesh") {
            FieldKind::BloodInsect
        } else if flag("WARM") && made("flesh") {
            FieldKind::Blood
        } else {
            return None;
        })
    }

    pub(crate) fn gibs(&self) -> Option<FieldKind> {
        let made = |m: &str| self.life.materials.contains(m);
        Some(
            if self.flags.contains("LARVA") || self.species.contains("MOLLUSK") {
                FieldKind::GibsInvertebrate
            } else if made("veggy") {
                FieldKind::GibsVeggy
            } else if made("iflesh") {
                FieldKind::GibsInsect
            } else if made("flesh") {
                FieldKind::GibsFlesh
            } else {
                return None;
            },
        )
    }

    /// 0 for tiny to 4 for huge.
    pub(crate) fn size_rank(&self) -> u8 {
        match self.combat.size_penalty {
            30 => 0,
            15 => 1,
            0 => 2,
            -10 => 3,
            _ => 4,
        }
    }

    /// The remains of a person, not of a zombie.
    pub(crate) fn human_remains(&self) -> bool {
        self.species.contains("HUMAN") && !self.species.contains("ZOMBIE")
    }

    /// A death function that runs `mdeath::normal`.
    pub(crate) fn dies_normally(&self) -> bool {
        let callbacks = &self.life.callbacks;
        ["NORMAL", "JABBERWOCKY", "DETONATE", "FIREBALL"]
            .iter()
            .any(|id| callbacks.has(id))
    }

    pub(crate) fn bursts_apart(&self) -> bool {
        self.life.callbacks.has("SPLATTER")
    }
}

/// The traits that make butchering a person no burden.
pub(crate) const HARDENED: [&str; 3] = ["CANNIBAL", "PSYCHOPATH", "SAPIOVORE"];

impl Catalog {
    /// The list of the species. One without a list has that of a human, as in
    /// BN. `None` for the list "null" and for an unknown one.
    pub fn body_yields(&self, species: &MonsterDefinition) -> Option<&[Yield]> {
        let id = species.life.harvest.as_deref().unwrap_or("human");
        if id == "null" {
            return None;
        }
        self.yields.get(id)?.as_ref().ok().map(Vec::as_slice)
    }

    /// Also entries without a mass ratio.
    pub fn has_part(&self, species: &MonsterDefinition, part: Part) -> bool {
        self.body_yields(species)
            .is_some_and(|list| list.iter().any(|e| e.part == part))
    }

    /// Everything that can change a product, a body or a field of a body.
    pub(crate) fn yield_hash(&self) -> Result<u64> {
        let mut hash = Fingerprint::new();
        for def in self.monster_definitions() {
            let callbacks = &def.life.callbacks;
            if let Some(e) = &callbacks.error {
                return Err(anyhow!("{}: {e}", def.id));
            }
            hash.record(&(
                &def.id,
                &def.life.harvest,
                def.life.weight_mg,
                def.size_rank(),
                (def.blood(), def.gibs(), def.human_remains()),
                (
                    def.flags.contains("NOGIB"),
                    def.flags.contains("NO_CORPSE"),
                    def.flags.contains("IRRADIATED"),
                ),
                (&callbacks.functions, callbacks.spawns),
            ))?;
        }
        for (id, list) in &self.yields {
            let list = list.as_ref().map_err(|e| anyhow!("harvest {id}: {e}"))?;
            hash.record(&id)?;
            for e in list {
                let bits = |p: [f32; 2]| p.map(f32::to_bits);
                hash.record(&(
                    &e.drop,
                    e.part,
                    e.mass_ratio.to_bits(),
                    bits(e.base),
                    bits(e.scale),
                    e.max,
                    &e.flags,
                    &e.faults,
                ))?;
                let spoils = self
                    .item_kind(&e.drop)
                    .and_then(|k| self.food_stats(k))
                    .map(|s| s.spoils_seconds);
                let item = self.item_definition(&e.drop).map(|d| {
                    (
                        d.weight_mg,
                        d.liquid,
                        d.count_by_charges,
                        d.default_charges,
                        d.flags.contains("NO_DROP"),
                    )
                });
                hash.record(&(item, spoils, self.spawn_enabled(SpawnKind::Item, &e.drop)))?;
            }
        }
        for m in self.mutations() {
            if HARDENED.iter().any(|f| m.traits.flags.contains(*f)) {
                hash.record(&m.id)?;
            }
        }
        Ok(hash.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::checkout;
    use super::*;

    fn species(id: &str) -> &'static MonsterDefinition {
        checkout::data().monster_definition(id).expect(id)
    }

    /// The kind of blood and gibs follows flags, material and species, in
    /// that order. Read real species and count the core ones as BN does.
    #[test]
    fn each_species_has_its_blood() {
        for (id, blood, gibs) in [
            (
                "mon_zombie",
                Some(FieldKind::Blood),
                Some(FieldKind::GibsFlesh),
            ),
            (
                "mon_boomer",
                Some(FieldKind::Bile),
                Some(FieldKind::GibsFlesh),
            ),
            (
                "mon_giant_cockroach",
                Some(FieldKind::BloodInsect),
                Some(FieldKind::GibsInsect),
            ),
            (
                "mon_triffid",
                Some(FieldKind::BloodVeggy),
                Some(FieldKind::GibsVeggy),
            ),
            ("mon_shoggoth", Some(FieldKind::Acid), None),
            ("mon_breather", None, None),
        ] {
            assert_eq!(
                (species(id).blood(), species(id).gibs()),
                (blood, gibs),
                "{id}"
            );
        }
    }

    /// The mood of butchering asks the species, not the flag, and a death
    /// leaves a body only through a function that runs `normal`.
    #[test]
    fn species_and_death_functions_are_read_like_bn() {
        let data = checkout::data();
        let humans: Vec<_> = data
            .monster_definitions()
            .filter(|d| d.human_remains())
            .map(|d| d.id.as_str())
            .collect();
        assert_eq!(humans.len(), 43, "{humans:?}");
        assert!(species("mon_feral_swat_boss_cloaker").human_remains());
        assert!(!species("mon_blank").human_remains());
        assert!(!species("mon_zombie").human_remains());
        let normal = data
            .monster_definitions()
            .filter(|d| d.dies_normally())
            .count();
        assert_eq!(normal, 493);
        for id in [
            "mon_zombie_crawler_pupa",
            "mon_zombie_pupa",
            "mon_zombie_pupa_shady",
        ] {
            assert!(
                species(id).bursts_apart() && species(id).dies_normally(),
                "{id}"
            );
        }
        assert!(!species("mon_zombie_soldier_shieldman").dies_normally());
        assert!(!species("mon_zombie_jackson").dies_normally());
    }
}
