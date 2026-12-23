//! Every kind of effect that a BN character can carry. BN writes `permanent`
//! only when the type of an effect is not permanent itself, so a saved effect
//! cannot be judged without the whole list. The list is in no fingerprint.
use super::Catalog;
use serde_json::Value;
use std::collections::BTreeMap;

/// What the data says about one effect.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct EffectKind {
    /// One name for all levels, or one for each of them. Empty means unseen.
    pub names: Vec<String>,
    pub permanent: bool,
    pub max_intensity: u16,
    /// The longest time in seconds. Zero means no limit.
    pub max_duration: u32,
    /// `int_dur_factor` in seconds. Zero means that time sets no level.
    pub period: u32,
    /// Loses one level each turn while less than `max_duration` is left.
    pub fades: bool,
    /// Rated good, bad or mixed. Many real conditions have no rating, and so
    /// do the marks of the AI. BN shows both.
    pub rated: bool,
}

fn seconds(raw: &Value) -> Option<u32> {
    let n = raw.as_i64().or_else(|| super::duration(raw))?;
    u32::try_from(n).ok()
}

fn text(raw: &Value) -> Option<String> {
    let value = if raw.is_object() {
        raw.get("str").or_else(|| raw.get("str_sp"))?
    } else {
        raw
    };
    value.as_str().map(str::to_owned)
}

fn level(raw: Option<&Value>) -> u16 {
    raw.and_then(Value::as_u64)
        .map_or(1, |n| n.clamp(1, u64::from(u16::MAX)) as u16)
}

impl EffectKind {
    /// A later record replaces an earlier one. A malformed field takes its
    /// default, as earlier campaigns load the same catalog.
    pub(super) fn load(table: &mut BTreeMap<String, Self>, raw: &Value) {
        let Some(id) = raw["id"].as_str() else {
            return;
        };
        let kind = Self {
            names: raw["name"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|name| text(name).unwrap_or_default())
                .collect(),
            permanent: raw["permanent"] == true,
            max_intensity: level(raw.get("max_intensity")),
            max_duration: raw.get("max_duration").and_then(seconds).unwrap_or(0),
            period: raw.get("int_dur_factor").and_then(seconds).unwrap_or(0),
            // `int_decay_tick` of the data follows the calendar of BN, which
            // a resident does not have. Such effects keep their level.
            fades: false,
            rated: matches!(raw["rating"].as_str(), Some("good" | "bad" | "mixed")),
        };
        table.insert(id.to_owned(), kind);
    }

    /// BN makes one effect for every buff of a martial art (`mabuff:`).
    pub(super) fn load_buffs(table: &mut BTreeMap<String, Self>, style: &Value) {
        let lists = style.as_object().into_iter().flatten();
        let buffs = lists
            .filter(|(key, _)| key.ends_with("_buffs"))
            .filter_map(|(_, list)| list.as_array())
            .flatten();
        for buff in buffs {
            let Some(id) = buff["id"].as_str() else {
                continue;
            };
            let kind = Self {
                names: buff.get("name").and_then(text).into_iter().collect(),
                permanent: false,
                max_intensity: level(buff.get("max_stacks")),
                max_duration: buff
                    .get("buff_duration")
                    .map_or(Some(2), seconds)
                    .unwrap_or(2),
                period: 0,
                fades: true,
                rated: true,
            };
            table.insert(format!("mabuff:{id}"), kind);
        }
    }

    /// BN `effect::disp_name`. `None` when the level has no visible name.
    pub fn name(&self, level: u16) -> Option<&str> {
        let index = usize::from(level.max(1)).min(self.names.len());
        let name = self.names.get(index.checked_sub(1)?)?;
        (!name.is_empty()).then_some(name.as_str())
    }
}

impl Catalog {
    pub(crate) fn effect_kind(&self, id: &str) -> Option<&EffectKind> {
        self.effect_kinds.get(id)
    }
}
