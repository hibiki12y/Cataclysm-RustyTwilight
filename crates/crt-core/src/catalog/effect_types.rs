//! What BN says about every effect type, also those without a rule here: the
//! names of its levels, how its level follows its time and whether it lasts
//! until something removes it.

use super::status::seconds;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub(crate) struct EffectType {
    pub(crate) permanent: bool,
    /// The English name of each level. BN leaves hidden effects without one.
    pub(crate) names: Vec<String>,
    /// Text and color of a blood test. Some detectable effects have no visible name.
    pub(crate) blood_analysis: String,
    pub(crate) good: bool,
    pub(crate) max_intensity: u16,
    pub(crate) max_duration: u32,
    pub(crate) intensity_period: u32,
    pub(crate) decay_tick: u32,
    pub(crate) decay_step: i16,
    /// Raw `base_enchantments` entries kept out of legacy hashes (`#397`).
    pub(crate) base_enchantments_raw: Vec<Value>,
    /// Effect flags (`EFFECT_COLD_IMMUNE`, `EFFECT_HEAT_IMMUNE`, `EFFECT_FEATHER_FALL`, ...).
    pub(crate) flags: BTreeSet<String>,
    /// Spell effects are resolved after all mod overlays have been read.
    pub(crate) spell_mods: Option<Value>,
}

impl Default for EffectType {
    /// The values of a BN row that does not name a field.
    fn default() -> Self {
        Self {
            permanent: false,
            names: Vec::new(),
            blood_analysis: String::new(),
            good: false,
            max_intensity: 1,
            max_duration: 0,
            intensity_period: 0,
            decay_tick: 0,
            decay_step: -1,
            base_enchantments_raw: Vec::new(),
            flags: BTreeSet::new(),
            spell_mods: None,
        }
    }
}

/// As BN's generic factory, a row starts from its `copy-from` row or from the
/// defaults. It takes nothing from an earlier row of its own id.
pub(super) fn load(table: &mut BTreeMap<String, EffectType>, row: &Value) {
    let Some(id) = row["id"].as_str().or_else(|| row["abstract"].as_str()) else {
        return;
    };
    let mut kind = row["copy-from"]
        .as_str()
        .and_then(|base| table.get(base))
        .cloned()
        .unwrap_or_default();
    if let Some(permanent) = row["permanent"].as_bool() {
        kind.permanent = permanent;
    }
    if let Some(description) = row["blood_analysis_description"].as_str() {
        kind.blood_analysis = description.into();
    }
    if let Some(rating) = row["rating"].as_str() {
        kind.good = rating == "good";
    }
    if let Some(names) = row["name"].as_array() {
        kind.names = names
            .iter()
            .map(|n| {
                n.as_str()
                    .or_else(|| n["str"].as_str())
                    .or_else(|| n["str_sp"].as_str())
                    .unwrap_or_default()
                    .into()
            })
            .collect();
    }
    let number = |key: &str| row[key].as_i64();
    if let Some(n) = number("max_intensity") {
        kind.max_intensity = n.clamp(1, i64::from(u16::MAX)) as u16;
    }
    if let Some(n) = number("int_decay_step") {
        kind.decay_step = n.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
    }
    for (key, field) in [
        ("max_duration", &mut kind.max_duration),
        ("int_dur_factor", &mut kind.intensity_period),
        ("int_decay_tick", &mut kind.decay_tick),
    ] {
        if let Some(n) = row.get(key).and_then(|raw| seconds(raw).ok()) {
            *field = n;
        }
    }
    if let Some(entries) = row.get("base_enchantments").and_then(Value::as_array) {
        kind.base_enchantments_raw = entries.clone();
    }
    if let Some(flags) = row.get("flags").and_then(Value::as_array) {
        kind.flags = flags
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
    }
    if matches!(
        id,
        "magic_sign_exertion" | "hardened_senses" | "zapped" | "arcana_evil_mimic"
    ) || row.get("base_mods").is_some()
        || row.get("scaling_mods").is_some()
    {
        kind.spell_mods = Some(row.clone());
    }
    table.insert(id.into(), kind);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Read a row of effects.json, a mod that defines it again and a mod that
    /// copies it. As in BN only `copy-from` keeps the fields that a row does
    /// not name, and the names come in every spelling.
    #[test]
    fn a_row_keeps_old_fields_only_with_copy_from() {
        let mut table = BTreeMap::new();
        load(
            &mut table,
            &json!({"id": "a", "permanent": true, "max_intensity": 3,
                "int_dur_factor": "6 h", "name": ["x", {"str": "y"}]}),
        );
        load(
            &mut table,
            &json!({"id": "c", "copy-from": "a", "name": [{"str_sp": "z"}]}),
        );
        assert!(table["c"].permanent && table["c"].names == ["z"]);
        assert_eq!(
            (table["c"].max_intensity, table["c"].intensity_period),
            (3, 21_600)
        );
        load(&mut table, &json!({"id": "a", "name": ["new"]}));
        assert!(!table["a"].permanent && table["a"].names == ["new"]);
        assert_eq!((table["a"].max_intensity, table["a"].decay_step), (1, -1));
    }
}
