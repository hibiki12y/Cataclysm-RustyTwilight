//! Monster weapons and the ammunition accepted by their reload slots.
mod fire;
use anyhow::{Context, Result};
pub(crate) use fire::{Firearm, GunPayload, MonsterGuns, Round};
use serde::Deserialize;
use serde_json::Value;

use super::MonsterDefinition;
use crate::Catalog;

/// The BN `special_attacks` key that monster::ammo_slot_items reads.
const GUN_KEY: &str = "gun";

/// gun_actor::load_internal. `ammo` keeps BN's order without duplicates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GunAttack {
    /// The special attack key: `id`, or `type` when the entry has no id.
    pub(crate) id: String,
    pub(crate) gun_type: String,
    /// Explicit `ammo_type` item ids, not calibers.
    pub(crate) ammo: Vec<String>,
    /// Parse only the fields used by the simulator. A legacy campaign
    /// can still use the reload slot if it cannot simulate this attack.
    firing: Result<fire::Definition, String>,
}

impl GunAttack {
    /// MonsterGenerator::create_actor builds a gun_actor when the attack
    /// type, or a `monster_attack` entry's `attack_type`, is `gun`.
    fn read(entry: &Value) -> Result<Option<Self>> {
        let kind = entry["type"].as_str().unwrap_or("monster_attack");
        let attack = entry["attack_type"].as_str().unwrap_or(kind);
        if attack != "gun" {
            return Ok(None);
        }
        // JsonObject::read leaves the id null when the member is missing,
        // and such a gun only takes its explicit `ammo_type` list.
        let gun_type = match &entry["gun_type"] {
            Value::Null => String::new(),
            id => id.as_str().context("invalid gun_type")?.to_owned(),
        };
        let mut ammo: Vec<String> = Vec::new();
        match &entry["ammo_type"] {
            Value::Array(rows) => {
                for row in rows {
                    let id = row.as_str().context("invalid gun ammo_type")?;
                    if !ammo.iter().any(|a| a == id) {
                        ammo.push(id.to_owned());
                    }
                }
            }
            Value::String(id) => ammo.push(id.clone()),
            _ => (),
        }
        Ok(Some(Self {
            id: entry["id"].as_str().unwrap_or(kind).to_owned(),
            gun_type,
            ammo,
            firing: fire::Definition::deserialize(entry).map_err(|err| err.to_string()),
        }))
    }
}

/// mtype::load replaces every special attack when `special_attacks` is
/// present, otherwise it extends and deletes by key, as difficulty_ids
/// does. An attack with an existing key replaces it and moves to the end.
pub(super) fn gun_attacks(row: &Value, guns: &mut Vec<GunAttack>) -> Result<()> {
    let replace = row["special_attacks"].is_array();
    if replace {
        guns.clear();
    }
    let source = if replace { row } else { &row["extend"] };
    for entry in source["special_attacks"].as_array().into_iter().flatten() {
        let (id, gun) = if entry.is_array() {
            (entry[0].as_str(), None)
        } else {
            let gun = GunAttack::read(entry).context("invalid gun attack")?;
            (entry["id"].as_str().or_else(|| entry["type"].as_str()), gun)
        };
        if let Some(id) = id {
            guns.retain(|g| g.id != id);
        }
        guns.extend(gun);
    }
    if !replace {
        let remove = &row["delete"]["special_attacks"];
        for id in remove.as_str().into_iter().chain(
            remove
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        ) {
            guns.retain(|g| g.id != id);
        }
    }
    Ok(())
}

impl Catalog {
    /// A gun that BN's code puts into the hands of `make_fake_npc( z, 16, 10,
    /// 8, 12 )`, with a skill of 8 in the weapon and 6 in guns. It fires the
    /// longest burst of the weapon.
    pub(crate) fn coded_gun(&self, gun: &str, round: &str) -> Option<Firearm> {
        let (_, stats) = self.mounted_gun(self.item_kind(gun)?)?;
        let mode = ["AUTO", "DEFAULT"]
            .into_iter()
            .find(|mode| stats.modes.contains_key(*mode))
            .unwrap_or("SINGLE");
        let entry = serde_json::json!({
            "type": "gun", "gun_type": gun, "ammo_type": [round],
            "ranges": [[0, 60, mode]],
            "fake_str": 16, "fake_dex": 10, "fake_per": 12,
            "fake_skills": [["gun", 6], [stats.skill, 8]],
        });
        GunAttack::read(&entry)
            .ok()??
            .resolve_with_payloads(self)
            .ok()?
    }

    /// BN compatible_ammo_for_gun. An explicit `ammo_type` list is kept as
    /// it is. Otherwise the gun's default round comes first, then every
    /// AMMO item of the gun's calibers. BN lists those in unordered_map
    /// order, which depends on the build, so CRT sorts them by item id.
    fn compatible_ammo(&self, gun: &GunAttack) -> Vec<String> {
        if !gun.ammo.is_empty() {
            return gun.ammo.clone();
        }
        let Some(stats) = self
            .item_kind(&gun.gun_type)
            .and_then(|kind| self.gun_stats(kind))
        else {
            return Vec::new();
        };
        let mut ammo: Vec<String> = stats
            .default_ammo
            .iter()
            .filter(|id| self.has_item(id))
            .cloned()
            .collect();
        let mut rest: Vec<&str> = stats
            .ammo_types
            .iter()
            .flat_map(|caliber| self.caliber_ammo(caliber))
            .collect();
        rest.sort_unstable();
        rest.dedup();
        ammo.extend(
            rest.into_iter()
                .filter(|id| stats.default_ammo.as_deref() != Some(*id))
                .map(str::to_owned),
        );
        ammo
    }

    /// BN monster::ammo_slot_items: the `starting_ammo` id, then every id
    /// that the monster's `gun` attack accepts beside it.
    pub fn ammo_slot_items(&self, monster: &MonsterDefinition, slot: &str) -> Vec<String> {
        let mut items = vec![slot.to_owned()];
        for gun in monster.guns.iter().filter(|g| g.id == GUN_KEY) {
            let compatible = self.compatible_ammo(gun);
            if !compatible.iter().any(|id| id == slot) {
                continue;
            }
            for id in compatible {
                if !items.contains(&id) {
                    items.push(id);
                }
            }
        }
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Apply each record of a copy-from chain to the same list, as
    /// MonsterDefinition::apply does, and return the gun keys and lists.
    fn chain(rows: &[Value]) -> Vec<(String, String, Vec<String>)> {
        let mut guns = Vec::new();
        for row in rows {
            gun_attacks(row, &mut guns).unwrap();
        }
        guns.into_iter()
            .map(|g| (g.id, g.gun_type, g.ammo))
            .collect()
    }

    /// BN's gun_actor keeps the first copy of each `ammo_type` id, a new
    /// `special_attacks` array replaces the parent's attacks, `extend`
    /// replaces an attack with the same key and moves it last, and
    /// `delete` removes one by key. A bare id refers to a global attack
    /// and is never a gun. A gun without `gun_type` loads with an empty id,
    /// as BN's JsonObject::read leaves it, but a non-string id is an error.
    #[test]
    fn gun_attacks_follow_bn_replace_extend_and_delete() {
        let base = json!({"special_attacks":[
            {"type":"gun","gun_type":"m16a4","ammo_type":["556","556","223"]},
            {"id":"spare","type":"gun","gun_type":"m249","ammo_type":"556"},
            ["SMASH", 5]
        ]});
        assert_eq!(
            chain(std::slice::from_ref(&base)),
            [
                (
                    "gun".into(),
                    "m16a4".into(),
                    vec!["556".into(), "223".into()]
                ),
                ("spare".into(), "m249".into(), vec!["556".into()]),
            ]
        );
        let extended = json!({"extend":{"special_attacks":[
            {"type":"monster_attack","attack_type":"gun","id":"gun","gun_type":"m14ebr"}
        ]},"delete":{"special_attacks":["spare"]}});
        assert_eq!(
            chain(&[base.clone(), extended]),
            [("gun".into(), "m14ebr".into(), vec![])]
        );
        let replaced = json!({"special_attacks":[["gun", 3]]});
        assert!(chain(&[base.clone(), replaced]).is_empty());
        let unchanged = json!({"hp": 5});
        assert_eq!(chain(&[base.clone(), unchanged]).len(), 2);
        let mut guns = Vec::new();
        let bare = json!({"special_attacks":[{"type":"gun","ammo_type":"9mm"}]});
        assert_eq!(
            chain(&[bare]),
            [("gun".into(), String::new(), vec!["9mm".into()])]
        );
        let broken = json!({"special_attacks":[{"type":"gun","gun_type":5}]});
        assert!(gun_attacks(&broken, &mut guns).is_err());
    }
}
