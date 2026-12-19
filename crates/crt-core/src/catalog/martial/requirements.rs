//! Character requirements are checked when selecting a technique. Target
//! state, critical hits and the resolved attack profile are checked at impact.
use super::{BTreeMap, BTreeSet, Catalog, DamageType, Result, Serialize, Value};
use crate::{catalog::string_set, fingerprint::Fingerprint};
use anyhow::{ensure, Context};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct TechniqueRequirements {
    pub req_buffs: BTreeSet<String>,
    pub weapon_categories_allowed: BTreeSet<String>,
    pub weapon_damage_requirements: BTreeMap<DamageType, u16>,
    pub wall_adjacent: bool,
    pub downed_target: bool,
    pub stunned_target: bool,
    pub(crate) strength_penetration: BTreeSet<DamageType>,
    pub(super) supported: bool,
}

impl TechniqueRequirements {
    pub fn conditional(&self) -> bool {
        !self.req_buffs.is_empty()
            || !self.weapon_categories_allowed.is_empty()
            || !self.weapon_damage_requirements.is_empty()
            || self.wall_adjacent
            || self.downed_target
            || self.stunned_target
    }

    pub(super) fn read(row: &Value) -> Result<Self> {
        let tags = |key: &str| -> Result<BTreeSet<String>> {
            row.get(key)
                .map(string_set)
                .transpose()
                .with_context(|| format!("invalid technique {key}"))
                .map(Option::unwrap_or_default)
        };
        let flag = |key: &str| row[key].as_bool().unwrap_or(false);
        let mut requirements = Self {
            req_buffs: tags("req_buffs")?,
            weapon_categories_allowed: tags("weapon_categories_allowed")?,
            wall_adjacent: flag("wall_adjacent"),
            downed_target: flag("downed_target"),
            stunned_target: flag("stunned_target"),
            ..Default::default()
        };
        if let Some(damage) = row.get("weapon_damage_requirements") {
            for req in damage
                .as_array()
                .context("invalid weapon damage requirements")?
            {
                let kind = serde_json::from_value(req["type"].clone())?;
                let minimum = serde_json::from_value(req["min"].clone())?;
                ensure!(
                    requirements
                        .weapon_damage_requirements
                        .insert(kind, minimum)
                        .is_none(),
                    "duplicate technique damage requirement"
                );
            }
        }
        if !requirements.conditional() {
            return Ok(requirements);
        }
        // Keep unsupported effects out of the selector. The real Krav Maga
        // pin ignores one point of physical armor per point of strength.
        for bonus in row["flat_bonuses"].as_array().into_iter().flatten() {
            if bonus["stat"] != "arpen"
                || bonus["scaling-stat"] != "str"
                || bonus["scale"].as_f64() != Some(1.)
            {
                return Ok(requirements);
            }
            requirements
                .strength_penetration
                .insert(serde_json::from_value(bonus["type"].clone())?);
        }
        requirements.supported = ![
            "dummy",
            "human_target",
            "side_switch",
            "miss_recovery",
            "strictly_unarmed",
        ]
        .into_iter()
        .any(flag)
            && !["req_flags", "mutations_required"]
                .into_iter()
                .any(|k| row.get(k).is_some())
            && row["skill_requirements"]
                .as_array()
                .into_iter()
                .flatten()
                .all(|r| matches!(r["name"].as_str(), Some("unarmed" | "melee")))
            && row["mult_bonuses"]
                .as_array()
                .into_iter()
                .flatten()
                .all(|b| {
                    b.get("scaling-stat").is_none()
                        && b["scale"].is_number()
                        && (b["stat"] == "movecost"
                            || b["stat"] == "damage"
                                && matches!(b["type"].as_str(), Some("bash" | "cut" | "stab")))
                })
            && (row.get("aoe").is_none()
                || matches!(row["aoe"].as_str(), Some("impale" | "wide" | "spin")));
        Ok(requirements)
    }
}

impl Catalog {
    pub(crate) fn technique_requirements_hash(&self) -> Result<u64> {
        let mut hash = Fingerprint::new();
        for t in self.techniques().filter(|t| t.requirements.conditional()) {
            hash.record(&(&t.id, &t.requirements))?;
        }
        for s in self.martial_styles() {
            hash.record(&(
                &s.id,
                s.arm_block_with_bio_armor_arms,
                s.leg_block_with_bio_armor_legs,
            ))?;
        }
        Ok(hash.finish())
    }
}
