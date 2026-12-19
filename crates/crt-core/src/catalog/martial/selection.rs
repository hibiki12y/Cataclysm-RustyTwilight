//! Keep selection metadata separate from the hashes of earlier campaigns.
use super::{Catalog, Result, Serialize, Technique, Value};
use crate::fingerprint::Fingerprint;
use anyhow::Context;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct TechniqueSelection {
    pub weighting: i32,
    pub crit_ok: bool,
    pub defensive: bool,
    pub miss_recovery: bool,
    pub side_switch: bool,
    extra: bool,
}

impl TechniqueSelection {
    pub(super) fn read(row: &Value) -> Result<Self> {
        let flag = |k: &str| row[k].as_bool().unwrap_or(false);
        // The new resolver can price critical techniques after the hit roll.
        // Reject other unsupported effects instead of silently ignoring them.
        let extra = (flag("miss_recovery") || flag("crit_tec"))
            && !["dummy", "human_target", "strictly_unarmed"]
                .into_iter()
                .any(flag)
            && !["req_flags", "mutations_required", "flat_bonuses", "aoe"]
                .into_iter()
                .any(|key| row.get(key).is_some())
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
                        && b["scale"]
                            .as_f64()
                            .is_some_and(|n| (0.0..=10.0).contains(&n))
                        && (b["stat"] == "movecost"
                            || b["stat"] == "damage"
                                && matches!(b["type"].as_str(), Some("bash" | "cut" | "stab")))
                });
        Ok(Self {
            weighting: row
                .get("weighting")
                .map(|n| {
                    n.as_i64()
                        .and_then(|x| i32::try_from(x).ok())
                        .context("invalid technique weighting")
                })
                .transpose()?
                .unwrap_or(1),
            crit_ok: flag("crit_ok"),
            defensive: flag("defensive"),
            miss_recovery: flag("miss_recovery"),
            side_switch: flag("side_switch"),
            extra,
        })
    }
}

impl Technique {
    pub fn permits_hit(&self, critical: bool) -> bool {
        self.selection.crit_ok || critical == self.effects.critical_only
    }

    /// BN queries a counter before rolling the counterstrike itself. A later
    /// critical damage roll cannot turn a normal block into a critical block.
    pub fn permits_counter(&self, critical: bool) -> bool {
        (self.dodge_counter ^ self.block_counter)
            && !self.selection.defensive
            && self.permits_hit(critical)
            && (self.supported_with_requirements()
                || self.selection.extra && !self.requirements.conditional())
    }

    pub fn supported_for_selection(&self) -> bool {
        self.supported_with_requirements()
            || (self.selection.extra
                && !self.requirements.conditional()
                && (!(self.dodge_counter || self.block_counter) || self.permits_hit(false)))
    }
}

impl Catalog {
    // An unprofiled weapon can break on the reported strike. Preserve its
    // historical move even when no inventory instance remains.
    pub(crate) fn has_weapon_technique(&self, id: &str, weapon: Option<&str>) -> bool {
        let provides = |name: &str| {
            self.item_definition(name)
                .is_some_and(|d| d.techniques.contains(id))
        };
        weapon.map_or_else(|| self.item_ids().any(provides), provides)
    }

    pub(crate) fn technique_selection_hash(&self) -> Result<u64> {
        let mut h = Fingerprint::new();
        for t in self.techniques() {
            h.record(&(&t.id, t.selection))?;
        }
        for d in self
            .item_ids()
            .filter_map(|id| self.item_definition(id))
            .filter(|d| !d.techniques.is_empty())
        {
            h.record(&(&d.id, &d.techniques))?;
        }
        Ok(h.finish())
    }
}
