//! What BN says about every effect type, also those without a rule here: the
//! names of its levels and whether it lasts until something removes it.

use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub(crate) struct EffectType {
    pub(crate) permanent: bool,
    /// The English name of each level. BN leaves hidden effects without one.
    pub(crate) names: Vec<String>,
}

/// A later row of the same id keeps the fields that it does not repeat.
pub(super) fn load(table: &mut BTreeMap<String, EffectType>, row: &Value) {
    let Some(id) = row["id"].as_str() else {
        return;
    };
    let kind = table.entry(id.into()).or_default();
    if let Some(permanent) = row["permanent"].as_bool() {
        kind.permanent = permanent;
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Read the rows of effects.json and of a mod that redefines one of them.
    /// The names come in every spelling of BN and the flag stays when a later
    /// row does not name it.
    #[test]
    fn names_and_permanence_of_a_row() {
        let mut table = BTreeMap::new();
        load(
            &mut table,
            &json!({"id": "a", "permanent": true, "name": ["x", {"str": "y"}]}),
        );
        load(&mut table, &json!({"id": "a", "name": [{"str_sp": "z"}]}));
        load(&mut table, &json!({"id": "b"}));
        assert!(table["a"].permanent && table["a"].names == ["z"]);
        assert!(!table["b"].permanent && table["b"].names.is_empty());
    }
}
