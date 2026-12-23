//! What a bomb does apart from pressure, fragments and electronic pulses: the
//! flash of BN's `explosion_funcs::flashbang` and the cloud of a field of
//! `explosion_iuse`. It also reads `FLASH_PROTECTION` of items, implants and
//! mutations.

use super::{Catalog, ExplosionStats, Item, ItemDefinition};
use crate::{fingerprint::Fingerprint, FieldKind};
use anyhow::Result;
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeMap, sync::OnceLock};

/// How far a flash reaches, BN's `dist <= 8`.
pub(crate) const FLASH_RANGE: u16 = 8;

/// The flash of a bomb.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Flash {
    /// The survivor is not blinded. The noise still reaches them.
    pub spares_survivor: bool,
}

/// A cloud of one field on every square that the bomb can splash.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct GasCloud {
    pub kind: FieldKind,
    pub radius: u16,
    /// Each square draws its intensity between the two, both included.
    pub min: u8,
    pub max: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Payload {
    pub flash: Option<Flash>,
    pub cloud: Option<GasCloud>,
}

/// A bomb tool with a payload.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct PayloadTool {
    pub payload: Payload,
    pub pressure: Option<ExplosionStats>,
    /// Seconds from the throw. 0 for the active item itself.
    pub fuse: u16,
}

impl PayloadTool {
    /// What a throw and the report show. Damage is always dealt with
    /// [`PayloadTool::pressure`], whose radius can be smaller.
    pub(crate) fn preview(self) -> ExplosionStats {
        let stats = self
            .pressure
            .unwrap_or_else(|| ExplosionStats::pressure(0, 0));
        let flash = self.payload.flash.map_or(0, |_| FLASH_RANGE);
        let cloud = self.payload.cloud.map_or(0, |c| c.radius);
        ExplosionStats {
            radius: stats.radius.max(flash).max(cloud),
            fuse: self.fuse,
            ..stats
        }
    }
}

/// One `FLASH_PROTECTION` value and the conditions under which it counts.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct FlashRow {
    pub(crate) max: u8,
    pub(crate) worn: bool,
    pub(crate) active: bool,
}

/// The `FLASH_PROTECTION` of a list of enchantments. BN's value is a `max`
/// only. An effect with another condition never counts.
pub(crate) fn flash_rows(effects: &Value) -> Vec<FlashRow> {
    let mut rows = Vec::new();
    for effect in effects.as_array().into_iter().flatten() {
        let names = effect["conditions"]
            .as_array()
            .into_iter()
            .flatten()
            .chain([&effect["has"], &effect["condition"]])
            .filter_map(Value::as_str);
        let (mut worn, mut active, mut other) = (false, false, false);
        for name in names {
            match name {
                "ALWAYS" | "HELD" => {}
                "WORN" => worn = true,
                "ACTIVE" => active = true,
                _ => other = true,
            }
        }
        if other {
            continue;
        }
        let values = effect["values"].as_array().into_iter().flatten();
        for max in values
            .filter(|v| v["value"] == "FLASH_PROTECTION")
            .filter_map(|v| v["max"].as_i64())
        {
            let max = max.clamp(0, i64::from(u8::MAX)) as u8;
            rows.push(FlashRow { max, worn, active });
        }
    }
    rows
}

#[derive(Debug)]
struct Entry {
    flash: Option<Flash>,
    cloud: Option<GasCloud>,
    pressure: Option<ExplosionStats>,
    fuse: u16,
    capacity: u32,
}

#[derive(Debug, Default)]
pub(super) struct Payloads {
    tools: BTreeMap<Item, Entry>,
    /// Transforms that arm a bomb: item, active item and fuse.
    links: Vec<(Item, String, Option<u16>)>,
    /// Bombs whose cloud has no field here, by item id.
    unknown: BTreeMap<String, String>,
    invalid: Option<String>,
    rules: OnceLock<u64>,
}

/// The first action of a `use_action`, which may be one or a list, that
/// `wanted` accepts.
fn actions(data: &Value) -> impl Iterator<Item = &Value> {
    let list = &data["use_action"];
    list.as_array()
        .map_or_else(|| std::slice::from_ref(list), Vec::as_slice)
        .iter()
}

/// The explosion action of a tool.
pub(super) fn explosion_action(data: &Value) -> Option<&Value> {
    actions(data).find(|action| action["type"] == "explosion")
}

/// The cloud of an action as BN reads it. A radius below zero is none.
fn cloud(action: &Value) -> Result<Option<(String, u16, u8, u8)>, String> {
    let number = |key: &str, fallback: i64| match action.get(key) {
        None => Ok(fallback),
        Some(n) => n.as_i64().ok_or_else(|| format!("invalid {key}")),
    };
    let radius = number("fields_radius", -1)?;
    if radius < 0 {
        return Ok(None);
    }
    let Some(kind) = action["fields_type"].as_str() else {
        return if radius > 0 {
            Err("missing fields_type".into())
        } else {
            Ok(None)
        };
    };
    let (min, max) = (
        number("fields_min_intensity", 1)?,
        number("fields_max_intensity", 0)?,
    );
    if min < 0 || max < 0 {
        return Err("negative field intensity".into());
    }
    let radius = u16::try_from(radius).map_err(|_| "invalid fields_radius")?;
    let byte = |n: i64| n.min(i64::from(u8::MAX)) as u8;
    Ok(Some((kind.to_owned(), radius, byte(min), byte(max))))
}

impl Payloads {
    /// Keep diagnostics local to this rule. A bad mod must not break
    /// loading an older campaign.
    pub(super) fn add(
        &mut self,
        item: Item,
        def: &ItemDefinition,
        action: &Value,
        pressure: Option<ExplosionStats>,
    ) {
        let flash = (action["do_flashbang"] == true).then(|| Flash {
            spares_survivor: action["flashbang_player_immune"] == true,
        });
        let cloud = match cloud(action) {
            Err(reason) => {
                self.invalid = Some(format!("{}: {reason}", def.id));
                None
            }
            Ok(None) => None,
            Ok(Some((id, radius, min, max))) => match FieldKind::from_id(&id) {
                Some(kind) => Some(GasCloud {
                    kind,
                    radius,
                    min,
                    max,
                }),
                None => {
                    self.unknown.insert(def.id.clone(), id);
                    None
                }
            },
        };
        if flash.is_some() || cloud.is_some() {
            self.tools.insert(
                item,
                Entry {
                    flash,
                    cloud,
                    pressure,
                    fuse: 0,
                    capacity: def.tool_capacity,
                },
            );
        }
    }

    /// Note the first activation of an item. A weapon that must be wielded
    /// is no bomb that is thrown.
    pub(super) fn follow(&mut self, item: Item, data: &Value) {
        let arm = actions(data).find(|a| a["type"] == "transform" && a["active"] == true);
        let Some(arm) = arm.filter(|a| a["need_wielding"] != true) else {
            return;
        };
        let fuse = arm["target_charges"]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok());
        if let Some(target) = arm["target"].as_str() {
            if fuse.is_some() || arm["set_timer"] == true {
                self.links.push((item, target.to_owned(), fuse));
            }
        }
    }

    /// Give every item that arms a bomb the payload of the active item. A
    /// `set_timer` activation takes the maximum charge of the active item.
    pub(super) fn finish(&mut self, kinds: &BTreeMap<String, Item>) {
        for (item, id, fuse) in self.links.drain(..) {
            let Some(active) = kinds.get(&id).and_then(|i| self.tools.get(i)) else {
                continue;
            };
            let fuse = fuse.or_else(|| u16::try_from(active.capacity).ok());
            let Some(fuse) = fuse.filter(|&n| n > 0) else {
                self.invalid = Some(format!("{id}: invalid fuse"));
                continue;
            };
            let entry = Entry { fuse, ..*active };
            self.tools.insert(item, entry);
        }
    }
}

impl Catalog {
    /// What the bomb `item` does apart from pressure, if it does anything.
    pub fn payload_tool(&self, item: Item) -> Option<PayloadTool> {
        let entry = self.items.ranged.payloads.tools.get(&item)?;
        let cloud = match entry.cloud {
            Some(cloud) if cloud.max == 0 => Some(GasCloud {
                max: self.climate.fields.get(&cloud.kind)?.levels(),
                ..cloud
            }),
            cloud => cloud,
        };
        if cloud.is_some_and(|c| c.min > c.max) {
            return None;
        }
        Some(PayloadTool {
            payload: Payload {
                flash: entry.flash,
                cloud,
            },
            pressure: entry.pressure,
            fuse: entry.fuse,
        })
    }

    /// Whether `item` is a lit bomb with a payload, whose charges are its
    /// fuse.
    pub(crate) fn lit_payload(&self, item: Item) -> bool {
        self.payload_tool(item).is_some_and(|tool| tool.fuse == 0)
            && self
                .definition_for_item(item)
                .is_some_and(|def| def.turns_per_charge > 0)
    }

    /// Bombs whose cloud has no field in this game: item id and field id.
    pub fn unknown_clouds(&self) -> impl Iterator<Item = (&str, &str)> {
        self.items
            .ranged
            .payloads
            .unknown
            .iter()
            .map(|(item, field)| (item.as_str(), field.as_str()))
    }

    /// The `FLASH_PROTECTION` rows of an item and whether the type is its
    /// switched on form.
    pub(crate) fn item_flash_rows(&self, item: Item) -> (Vec<FlashRow>, bool) {
        self.items
            .passives
            .get(&item)
            .map_or_else(Default::default, |(effects, powered)| {
                let effects = Value::Array(effects.clone());
                (flash_rows(&effects), *powered)
            })
    }

    pub(crate) fn payload_rules(&self, before: u64) -> Result<u64> {
        let payloads = &self.items.ranged.payloads;
        if let Some(&rules) = payloads.rules.get() {
            let mut hash = Fingerprint::new();
            hash.record(&(before, rules))?;
            return Ok(hash.finish());
        }
        if let Some(reason) = &payloads.invalid {
            anyhow::bail!("{reason}");
        }
        let mut tools = BTreeMap::new();
        for (&item, entry) in &payloads.tools {
            let id = self.item_id(item);
            let tool = self
                .payload_tool(item)
                .ok_or_else(|| anyhow::anyhow!("{id}: invalid field intensity"))?;
            tools.insert(id, (tool, entry.capacity));
        }
        let guards: BTreeMap<_, _> = self
            .items
            .passives
            .keys()
            .map(|&item| (self.item_id(item), self.item_flash_rows(item).0))
            .filter(|(_, rows)| !rows.is_empty())
            .collect();
        let implants: BTreeMap<_, _> = self
            .bionics()
            .filter(|b| !b.flash.is_empty())
            .map(|b| (b.id.as_str(), &b.flash))
            .collect();
        let traits: BTreeMap<_, _> = self
            .mutations()
            .filter(|m| !m.flash.is_empty())
            .map(|m| (m.id.as_str(), &m.flash))
            .collect();
        let mut hash = Fingerprint::new();
        hash.record(&(
            "payloads",
            tools,
            &payloads.unknown,
            guards,
            implants,
            traits,
        ))?;
        let rules = *payloads.rules.get_or_init(|| hash.finish());
        let mut hash = Fingerprint::new();
        hash.record(&(before, rules))?;
        Ok(hash.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Checks: the fields of a cloud as BN reads them, with its defaults and
    /// the refused values. Why: a mod can write any number. How: parse rows.
    #[test]
    fn a_cloud_reads_bn_defaults_and_refuses_bad_numbers() {
        let row = |extra: Value| {
            let mut action = json!({"type":"explosion","fields_type":"fd_smoke"});
            action
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            cloud(&action)
        };
        assert_eq!(
            row(json!({"fields_radius":2})),
            Ok(Some(("fd_smoke".into(), 2, 1, 0)))
        );
        assert_eq!(row(json!({})), Ok(None));
        assert_eq!(row(json!({"fields_radius":-3})), Ok(None));
        assert!(row(json!({"fields_radius":2,"fields_min_intensity":-1})).is_err());
        assert!(row(json!({"fields_radius":70000})).is_err());
        assert!(cloud(&json!({"fields_radius":2})).is_err());
        assert_eq!(cloud(&json!({"fields_radius":0})), Ok(None));
    }

    /// Checks: `FLASH_PROTECTION` keeps its `max` and conditions. Why: an
    /// item that needs to be switched on must not count while it is off.
    /// How: parse the shapes of the data.
    #[test]
    fn flash_protection_keeps_its_conditions() {
        let rows = flash_rows(&json!([
            {"values":[{"value":"FLASH_PROTECTION","max":6}]},
            {"conditions":["WORN","ACTIVE"],"values":[{"value":"FLASH_PROTECTION","max":20}]},
            {"condition":"UNDERGROUND","values":[{"value":"FLASH_PROTECTION","max":9}]},
            {"values":[{"value":"SPEED","add":1}]}
        ]));
        let row = |max, on| FlashRow {
            max,
            worn: on,
            active: on,
        };
        assert_eq!(rows, [row(6, false), row(20, true)]);
    }
}
