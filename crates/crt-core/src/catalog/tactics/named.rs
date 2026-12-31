//! The special attacks of a species as BN declares them. An attack without a
//! [`SpecialAttack`](super::SpecialAttack) has its rule in the table of
//! `world/tactics/named.rs`.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::Tactics;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct AttackDeclaration {
    /// Unique in the species. An object without an id has its type for one,
    /// so most spells are `spell`. Saves name the attack by it.
    pub(crate) id: String,
    /// The type of an attack that BN builds from data, such as `spell` or
    /// `deployer`. None for a function in C++.
    pub(crate) actor: Option<String>,
    /// Seconds until the next use.
    pub(crate) cooldown: u32,
    /// The JSON object after `monster_attack` and the changes of the monster.
    pub(crate) settings: Value,
}

impl AttackDeclaration {
    /// The settings as the type of one attack. BN rows have more fields than
    /// one rule reads, so that type must allow unknown ones.
    #[cfg_attr(not(test), allow(dead_code))] // Until an attack reads its settings.
    pub(crate) fn read<'t, T: Deserialize<'t>>(&'t self) -> Result<T> {
        T::deserialize(&self.settings).with_context(|| format!("settings of attack {}", self.id))
    }
}

fn key(entry: &Value) -> Option<&str> {
    if entry.is_array() {
        entry[0].as_str()
    } else {
        entry
            .as_str()
            .or_else(|| entry["id"].as_str())
            .or_else(|| entry["type"].as_str())
    }
}

/// The type of an attack that BN builds from data. None for a C++ function.
fn actor(row: &Value) -> Option<&str> {
    row["attack_type"]
        .as_str()
        .or_else(|| row["type"].as_str())
        .filter(|kind| *kind != "monster_attack")
}

/// `mattack_actor::load` onto a clone of a table row. A melee actor appends
/// its effects and replaces body parts by name. BN `assign` also lets the
/// cooldown be relative or proportional. Every other member is replaced.
fn overlay(base: &mut Map<String, Value>, entry: &Map<String, Value>, melee: bool) {
    let cooldown = base.get("cooldown").and_then(Value::as_f64).unwrap_or(0.0);
    for (key, value) in entry {
        let merged = match (key.as_str(), base.get(key), value) {
            ("relative" | "proportional", _, _) => continue,
            ("effects", Some(Value::Array(old)), Value::Array(new)) if melee => {
                Value::Array(old.iter().chain(new).cloned().collect())
            }
            ("body_parts", Some(Value::Array(old)), Value::Array(new)) if melee => {
                let mut parts = old.clone();
                for part in new {
                    match parts.iter_mut().find(|p| p[0] == part[0]) {
                        Some(slot) => slot.clone_from(part),
                        None => parts.push(part.clone()),
                    }
                }
                Value::Array(parts)
            }
            _ => value.clone(),
        };
        base.insert(key.clone(), merged);
    }
    if !entry.contains_key("cooldown") {
        let relative = entry.get("relative").and_then(|v| v["cooldown"].as_f64());
        let factor = entry
            .get("proportional")
            .and_then(|v| v["cooldown"].as_f64());
        let edited = match (relative, factor) {
            (Some(add), _) => Some(cooldown + add),
            (None, Some(factor)) if factor > 0.0 && factor != 1.0 => Some(cooldown * factor),
            _ => None,
        };
        if let Some(edited) = edited {
            base.insert("cooldown".into(), json!(edited.trunc() as i64));
        }
    }
}

/// BN keeps the cooldown in an int. CRT reads a negative one as none.
fn seconds(value: &Value) -> u32 {
    let n = value.as_f64().unwrap_or(0.0);
    n.trunc().clamp(0.0, f64::from(i32::MAX)) as u32
}

/// MonsterGenerator::create_actor. A catalog that loaded before these rules
/// still loads: an id without a table row or an unknown type is kept, and the
/// attack then counts as unsupported.
fn create(id: &str, entry: &Value, table: &BTreeMap<String, Value>) -> AttackDeclaration {
    let row = table.get(id).and_then(Value::as_object);
    let inherited = table.get(id).and_then(actor);
    let kind = actor(entry);
    let (mut settings, kind) = match entry {
        Value::Object(members) if kind.is_some() => (members.clone(), kind),
        Value::Object(members) => {
            let mut settings = row.cloned().unwrap_or_default();
            let melee = matches!(inherited, Some("melee" | "bite"));
            overlay(&mut settings, members, melee);
            (settings, inherited)
        }
        _ => {
            let mut settings = row.cloned().unwrap_or_default();
            if let Some(cooldown) = entry.get(1) {
                settings.insert("cooldown".into(), cooldown.clone());
            }
            (settings, inherited)
        }
    };
    let kind = kind.map(str::to_owned);
    let cooldown = settings.get("cooldown").map_or(0, seconds);
    settings.insert("id".into(), id.into());
    AttackDeclaration {
        id: id.to_owned(),
        actor: kind,
        cooldown,
        settings: Value::Object(settings),
    }
}

impl Tactics {
    /// mtype::load of `special_attacks` for one row. Entries stay raw until
    /// the table of `monster_attack` rows is complete.
    pub(in crate::catalog) fn declare(&mut self, row: &Value) {
        let inherited = row.get("copy-from").is_some();
        let replace = row.get("special_attacks").is_some();
        if replace {
            self.undeclared.clear();
            self.declared.clear();
        }
        // Without a parent BN reads nothing from `extend` and `delete`.
        let source = if replace {
            row
        } else if inherited {
            &row["extend"]
        } else {
            return;
        };
        for entry in source["special_attacks"].as_array().into_iter().flatten() {
            if let Some(id) = key(entry) {
                self.undeclared.insert(id.to_owned(), entry.clone());
            }
        }
        if replace {
            return;
        }
        let remove = &row["delete"]["special_attacks"];
        let rows = remove.as_array().into_iter().flatten();
        for id in remove
            .as_str()
            .into_iter()
            .chain(rows.filter_map(Value::as_str))
        {
            self.undeclared.remove(id);
            self.declared.remove(id);
        }
    }

    /// Build every raw entry with the table of `monster_attack` rows.
    pub(in crate::catalog) fn resolve_declared(&mut self, table: &BTreeMap<String, Value>) {
        for (id, entry) in std::mem::take(&mut self.undeclared) {
            let attack = create(&id, &entry, table);
            self.declared.insert(id, attack);
        }
    }
}

#[cfg(test)]
impl crate::Catalog {
    /// Give a species an attack without a data file.
    pub(crate) fn declare_attack(&mut self, monster: &str, attack: AttackDeclaration) {
        let species = std::sync::Arc::make_mut(&mut self.monsters)
            .definitions
            .get_mut(monster)
            .expect("species");
        let declared = &mut species.tactics.declared;
        declared.insert(attack.id.clone(), attack);
    }
}

#[cfg(test)]
mod tests {
    use crate::Catalog;
    use serde_json::json;

    /// Load species that declare, extend, delete and replace attacks over
    /// one table row, and compare what BN's create_actor would build: the
    /// cooldown, the actor and the settings that the child changed.
    #[test]
    fn entries_become_declarations() {
        let rows = json!([
            {"type":"monster_attack","id":"jab","attack_type":"melee","cooldown":15,
             "move_cost":80,"effects":[{"id":"bleed"}],"body_parts":[["ARM_L",1],["LEG_L",2]]},
            {"type":"MONSTER","id":"a","hp":8,"special_attacks":
                [["jab",4],["PARROT",0],{"type":"spell","cooldown":6}]},
            {"type":"MONSTER","id":"b","copy-from":"a",
             "extend":{"special_attacks":[{"id":"jab","effects":[{"id":"poison"}],
                 "body_parts":[["ARM_L",9],["TORSO",3]],"relative":{"cooldown":2}}]},
             "delete":{"special_attacks":["PARROT"]}},
            {"type":"MONSTER","id":"c","copy-from":"a","special_attacks":[["PARROT",9]],
             "delete":{"special_attacks":[["jab",4]]}},
            {"type":"MONSTER","id":"d","copy-from":"a",
             "special_attacks":[{"type":"spell","id":"jab"}, "PARROT"]},
            {"type":"MONSTER","id":"e","copy-from":"a",
             "extend":{"special_attacks":[{"type":"spell","cooldown":8}]}},
            {"type":"MONSTER","id":"f","hp":8,"extend":{"special_attacks":[["jab",1]]}},
            {"type":"MONSTER","id":"g","copy-from":"a",
             "extend":{"special_attacks":[{"id":"jab","proportional":{"cooldown":0.5}},
                 ["PARROT",-3]]}}
        ]);
        let data = Catalog::from_json(&rows.to_string()).unwrap();
        let declared = |id: &str| {
            data.monster_definition(id)
                .unwrap()
                .tactics
                .declared
                .clone()
        };
        let a = declared("a");
        assert_eq!(a.keys().collect::<Vec<_>>(), ["PARROT", "jab", "spell"]);
        assert_eq!(
            (a["jab"].actor.as_deref(), a["jab"].cooldown),
            (Some("melee"), 4)
        );
        assert_eq!(a["jab"].settings["move_cost"], 80);
        assert_eq!(
            (a["PARROT"].actor.as_deref(), a["PARROT"].cooldown),
            (None, 0)
        );
        assert_eq!(
            (a["spell"].actor.as_deref(), a["spell"].cooldown),
            (Some("spell"), 6)
        );
        let b = declared("b");
        assert_eq!(b.keys().collect::<Vec<_>>(), ["jab", "spell"]);
        assert_eq!(b["jab"].cooldown, 17);
        assert_eq!(
            b["jab"].settings["effects"],
            json!([{"id":"bleed"},{"id":"poison"}])
        );
        assert_eq!(
            b["jab"].settings["body_parts"],
            json!([["ARM_L", 9], ["LEG_L", 2], ["TORSO", 3]])
        );
        let c = declared("c");
        assert_eq!((c.len(), c["PARROT"].cooldown), (1, 9));
        let d = declared("d");
        assert_eq!(
            (d["jab"].actor.as_deref(), d["jab"].cooldown),
            (Some("spell"), 0)
        );
        assert_eq!(d["jab"].settings.get("move_cost"), None);
        assert_eq!(d["PARROT"].cooldown, 0);
        let e = declared("e");
        assert_eq!((e.len(), e["spell"].cooldown), (3, 8));
        assert!(declared("f").is_empty());
        let g = declared("g");
        assert_eq!((g["jab"].cooldown, g["PARROT"].cooldown), (7, 0));
    }
}
