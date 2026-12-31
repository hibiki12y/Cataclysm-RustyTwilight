//! BN firearm faults use the same physical materials, alternatives and tool
//! qualities as recipes, but change the original item instead of creating one.
//!
//! From this package's wave the faults and their methods come from data, so
//! a mod may add both. Earlier campaigns keep the six methods of `gun_methods`.
use super::{recipe, RecipeCatalog, Requirements};
use crate::GunCondition;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum GunMaintenance {
    #[serde(rename = "mend_fault_gun_chamber_spent_eject")]
    Eject,
    #[serde(rename = "mend_fault_gun_dirt_clean")]
    Clean,
    #[serde(rename = "mend_fault_gun_dirt_clean_and_lube")]
    CleanAndLube,
    #[serde(rename = "mend_fault_gun_blackpowder_clean")]
    CleanBlackpowder,
    #[serde(rename = "mend_fault_gun_blackpowder_clean_and_lube")]
    CleanBlackpowderAndLube,
    #[serde(rename = "mend_fault_gun_unlubricated")]
    Lubricate,
    /// Any other method of any fault. Method ids belong to their fault.
    #[serde(untagged)]
    Other { fault: String, method: String },
}

/// The six methods that campaigns of earlier waves know, with their ids.
const RELEASED: [(GunMaintenance, &str); 6] = [
    (GunMaintenance::Eject, "mend_fault_gun_chamber_spent_eject"),
    (GunMaintenance::Clean, "mend_fault_gun_dirt_clean"),
    (
        GunMaintenance::CleanAndLube,
        "mend_fault_gun_dirt_clean_and_lube",
    ),
    (
        GunMaintenance::CleanBlackpowder,
        "mend_fault_gun_blackpowder_clean",
    ),
    (
        GunMaintenance::CleanBlackpowderAndLube,
        "mend_fault_gun_blackpowder_clean_and_lube",
    ),
    (GunMaintenance::Lubricate, "mend_fault_gun_unlubricated"),
];

impl GunMaintenance {
    /// One of the released six only if both ids match.
    pub fn of(fault: &str, method: &str) -> Self {
        Self::released(method)
            .filter(|m| m.fault() == fault)
            .unwrap_or_else(|| Self::Other {
                fault: fault.to_owned(),
                method: method.to_owned(),
            })
    }

    fn released(method: &str) -> Option<Self> {
        RELEASED
            .iter()
            .find(|(_, id)| *id == method)
            .map(|(m, _)| m.clone())
    }

    pub fn method_id(&self) -> &str {
        match self {
            Self::Other { method, .. } => method,
            _ => RELEASED
                .iter()
                .find(|(m, _)| m == self)
                .map_or("", |(_, id)| id),
        }
    }

    pub fn fault(&self) -> &str {
        match self {
            Self::Eject => "fault_gun_chamber_spent",
            Self::Clean | Self::CleanAndLube => "fault_gun_dirt",
            Self::CleanBlackpowder | Self::CleanBlackpowderAndLube => "fault_gun_blackpowder",
            Self::Lubricate => "fault_gun_unlubricated",
            Self::Other { fault, .. } => fault,
        }
    }

    /// Whether an earlier campaign offers this method for the condition.
    pub fn applies(&self, condition: GunCondition) -> bool {
        match self {
            Self::Eject => condition.spent,
            Self::Clean | Self::CleanAndLube => condition.dirt > 0 && !condition.blackpowder,
            Self::CleanBlackpowder | Self::CleanBlackpowderAndLube => condition.blackpowder,
            Self::Lubricate => condition.unlubricated,
            Self::Other { .. } => false,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct GunService {
    pub moves: u32,
    pub skills: BTreeMap<String, u8>,
    pub requirements: Requirements,
    pub turns_unlubricated: bool,
    pub also_lubricates: bool,
}

/// A fault record with the methods that can mend it.
#[derive(Clone, Debug)]
pub struct Fault {
    pub name: String,
    pub description: String,
    /// BN's flag `SILENT`: no "faulty" in front of the name of the item.
    pub silent: bool,
    /// By method id. A bad method is absent, see `RecipeCatalog::fault_errors`.
    pub methods: BTreeMap<String, FaultMethod>,
}

#[derive(Clone, Debug)]
pub struct FaultMethod {
    pub name: String,
    pub description: String,
    /// BN's message. `%s` or `%1$s` stands for the name of the item.
    pub success: String,
    pub service: GunService,
    pub turns_into: Option<String>,
    pub also_mends: Option<String>,
}

impl FaultMethod {
    /// The message for the mended item. As in BN, the name may be left out.
    pub fn message(&self, item: &str) -> String {
        let parts = self.success.split("%%").map(|part| {
            let part = part.replace("%1$s", item);
            part.replacen("%s", item, 1)
        });
        parts.collect::<Vec<_>>().join("%")
    }
}

const UNLUBRICATED: &str = "fault_gun_unlubricated";

/// A translatable string of BN: plain, or an object with `str`.
fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .or_else(|| value["str"].as_str())
        .or_else(|| value["str_sp"].as_str())
        .map(str::to_owned)
}

/// BN reads a number as whole turns, not as moves like a recipe does.
fn fault_moves(value: &Value) -> Result<u32> {
    let moves = match value.as_u64() {
        Some(turns) => u32::try_from(turns)
            .ok()
            .and_then(|t| t.checked_mul(crate::MOVES_PER_TURN))
            .context("time out of range")?,
        None => recipe::moves(value)?,
    };
    // A job needs some work to do.
    Ok(moves.max(1))
}

fn levels(value: &Value) -> Result<BTreeMap<String, u8>> {
    let mut skills = BTreeMap::new();
    if value.is_null() {
        return Ok(skills);
    }
    for skill in value.as_array().context("invalid maintenance skills")? {
        let name = skill["id"].as_str().context("invalid maintenance skill")?;
        let level = serde_json::from_value(skill["level"].clone())?;
        ensure!(
            level > 0 && !name.is_empty(),
            "invalid maintenance skill level"
        );
        skills.insert(name.to_owned(), level);
    }
    Ok(skills)
}

impl RecipeCatalog {
    /// Fill the table of every fault. `inline` has the requirement objects
    /// that BN registers under their method ids: the last one wins.
    pub(super) fn load_faults(&mut self, rows: Vec<Value>, inline: &BTreeMap<String, Value>) {
        // BN registers an inline object with the other requirements, so a
        // `LIST` finds it too. Recipes keep the released tables.
        let released = (self.raw.clone(), self.requirements.clone());
        for (id, object) in inline {
            self.raw.insert(id.clone(), object.clone());
        }
        for (id, object) in inline {
            match self.resolve(object) {
                Ok(needs) => self.requirements.insert(id.clone(), needs),
                Err(_) => self.requirements.remove(id),
            };
        }
        // Only records that are kept can be named by a method.
        let ids: BTreeSet<String> = rows
            .iter()
            .filter(|r| text(&r["name"]).is_some() && text(&r["description"]).is_some())
            .filter_map(|r| r["id"].as_str().map(str::to_owned))
            .collect();
        for row in rows {
            let Some(id) = row["id"].as_str() else {
                continue;
            };
            let (Some(name), Some(description)) = (text(&row["name"]), text(&row["description"]))
            else {
                self.fault_errors
                    .insert(id.to_owned(), "missing name or description".into());
                continue;
            };
            if self.faults.contains_key(id) {
                self.fault_errors
                    .insert(id.to_owned(), "second record with this fault id".into());
                continue;
            }
            let mut fault = Fault {
                name,
                description,
                silent: crate::catalog::string_set(&row["flags"])
                    .is_ok_and(|flags| flags.contains("SILENT")),
                methods: BTreeMap::new(),
            };
            for method in row["mending_methods"].as_array().into_iter().flatten() {
                let key = method["id"].as_str().unwrap_or_default();
                // BN keeps the first method of an id.
                if fault.methods.contains_key(key) {
                    continue;
                }
                match self.read_method(&fault, method, &ids) {
                    Ok(read) => {
                        fault.methods.insert(key.to_owned(), read);
                    }
                    Err(error) => {
                        self.fault_errors
                            .insert(format!("{id}/{key}"), format!("{error:#}"));
                    }
                }
            }
            self.faults.insert(id.to_owned(), fault);
        }
        (self.raw, self.requirements) = released;
    }

    fn read_method(
        &self,
        fault: &Fault,
        row: &Value,
        faults: &BTreeSet<String>,
    ) -> Result<FaultMethod> {
        row["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .context("missing method id")?;
        let success = text(&row["success_msg"]).context("missing success message")?;
        let requirement = |id: &str| -> Result<Requirements> {
            self.requirements(id)
                .cloned()
                .context("unknown maintenance requirement")
        };
        let requirements = match &row["requirements"] {
            Value::Null => Requirements {
                tools: Vec::new(),
                qualities: Vec::new(),
                components: Vec::new(),
            },
            Value::String(id) => requirement(id)?,
            _ => requirement(row["id"].as_str().unwrap_or_default())?,
        };
        let effect = |key: &str| -> Result<Option<String>> {
            match &row[key] {
                Value::Null => Ok(None),
                value => {
                    let id = value.as_str().context("invalid maintenance effect")?;
                    ensure!(faults.contains(id), "unknown fault {id}");
                    Ok(Some(id.to_owned()))
                }
            }
        };
        let turns_into = effect("turns_into")?;
        let also_mends = effect("also_mends")?;
        Ok(FaultMethod {
            name: text(&row["name"]).unwrap_or_else(|| fault.name.clone()),
            description: text(&row["description"]).unwrap_or_else(|| fault.description.clone()),
            success,
            service: GunService {
                moves: fault_moves(&row["time"])?,
                skills: levels(&row["skills"])?,
                requirements,
                turns_unlubricated: turns_into.as_deref() == Some(UNLUBRICATED),
                also_lubricates: also_mends.as_deref() == Some(UNLUBRICATED),
            },
            turns_into,
            also_mends,
        })
    }

    /// The methods of released campaigns. A bad one is left out.
    pub(super) fn load_gun_methods(&mut self, fault: Value) {
        for row in fault["mending_methods"].as_array().into_iter().flatten() {
            let Some(method) = row["id"].as_str().and_then(GunMaintenance::released) else {
                continue;
            };
            if fault["id"] != method.fault() {
                continue;
            }
            if let Ok(service) = self.released_service(row) {
                self.gun_methods.insert(method, service);
            }
        }
    }

    fn released_service(&self, row: &Value) -> Result<GunService> {
        let moves = recipe::moves(&row["time"])?;
        ensure!(moves > 0, "empty maintenance duration");
        ensure!(!row["skills"].is_null(), "missing maintenance skills");
        let requirements = match &row["requirements"] {
            Value::String(id) => self
                .requirements(id)
                .context("unknown maintenance requirement")?
                .clone(),
            req => self.resolve(req)?,
        };
        let lube = |key: &str| -> Result<bool> {
            ensure!(
                row[key].is_null() || row[key] == UNLUBRICATED,
                "unknown maintenance effect"
            );
            Ok(!row[key].is_null())
        };
        Ok(GunService {
            moves,
            skills: levels(&row["skills"])?,
            requirements,
            turns_unlubricated: lube("turns_into")?,
            also_lubricates: lube("also_mends")?,
        })
    }

    pub fn gun_service(&self, method: &GunMaintenance) -> Option<&GunService> {
        self.gun_methods.get(method)
    }

    /// The method as the data of this wave defines it.
    pub fn fault_method(&self, method: &GunMaintenance) -> Option<&FaultMethod> {
        self.faults
            .get(method.fault())?
            .methods
            .get(method.method_id())
    }

    pub fn faults(&self) -> impl Iterator<Item = &Fault> {
        self.faults.values()
    }

    pub fn fault(&self, id: &str) -> Option<&Fault> {
        self.faults.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn method(id: &str, time: Value) -> Value {
        json!({"id":id,"success_msg":"You mend your %s.","time":time})
    }

    fn catalog(rows: Value) -> RecipeCatalog {
        RecipeCatalog::from_json(&rows.to_string()).unwrap()
    }

    /// A number is turns, a duration is text, 0 is one move, and a bad method
    /// is left out without failing the catalog or its neighbours.
    #[test]
    fn times_and_bad_methods() {
        let mut bad = method("bad_level", json!(1));
        bad["skills"] = json!([{"id":"mechanics","level":0}]);
        let mut unknown = method("unknown_need", json!(1));
        unknown["requirements"] = json!("nope");
        let data = catalog(json!([
            {"type":"fault","id":"test_fault","name":{"str":"Loose"},"description":"d",
             "mending_methods":[
                method("turns", json!(10)), method("text", json!("10 s")),
                method("instant", json!(0)), method("negative", json!(-1)),
                method("huge", json!(4_294_967_295_u64)), bad, unknown,
                {"id":"silent","time":1},
             ]},
            {"type":"fault","id":"fault_gun_dirt","name":"Dirt","description":"d",
             "mending_methods":[{"id":"mend_fault_gun_dirt_clean","time":"1 m"}]},
        ]));
        let fault = data.fault("test_fault").unwrap();
        let moves: Vec<_> = fault
            .methods
            .iter()
            .map(|(id, m)| (id.as_str(), m.service.moves))
            .collect();
        assert_eq!(moves, [("instant", 1), ("text", 1000), ("turns", 1000)]);
        assert!(data.gun_service(&GunMaintenance::Clean).is_none());
    }

    /// BN keeps one global requirement per id: the last inline object with a
    /// method id counts for every method that refers to that id.
    #[test]
    fn inline_requirements_are_global() {
        let need = |tool: &str| json!({"tools":[[[tool,-1]]]});
        let mut first = method("shared", json!(1));
        first["requirements"] = need("rag");
        let mut second = method("shared", json!(1));
        second["requirements"] = need("hammer");
        let mut refers = method("refers", json!(1));
        refers["requirements"] = json!("shared");
        let fault = |id: &str, m: Vec<Value>| json!({"type":"fault","id":id,"name":"n","description":"d","mending_methods":m});
        let data = catalog(json!([
            fault("test_a", vec![first]),
            fault("test_b", vec![second, refers]),
        ]));
        for (fault, method) in [
            ("test_a", "shared"),
            ("test_b", "shared"),
            ("test_b", "refers"),
        ] {
            let service = &data.fault(fault).unwrap().methods[method].service;
            assert_eq!(
                service.requirements.tools[0][0].id, "hammer",
                "{fault}/{method}"
            );
        }
    }

    /// The six serialized names stay, and an unknown pair is `Other`.
    #[test]
    fn released_names_are_stable() {
        let six = GunMaintenance::of("fault_gun_dirt", "mend_fault_gun_dirt_clean");
        assert_eq!(
            serde_json::to_string(&six).unwrap(),
            "\"mend_fault_gun_dirt_clean\""
        );
        let other = GunMaintenance::of("test_a", "mend_fault_gun_dirt_clean");
        let text = serde_json::to_string(&other).unwrap();
        assert_eq!(
            serde_json::from_str::<GunMaintenance>(&text).unwrap(),
            other
        );
        assert_ne!(other, six);
    }

    /// BN asks only for a message, and `%s` may be numbered or missing.
    /// `LIST` reaches the inline requirement of another method, and a method
    /// cannot name a fault that was left out.
    #[test]
    fn messages_lists_and_dropped_faults() {
        let message = |text: &str| {
            FaultMethod {
                name: String::new(),
                description: String::new(),
                success: text.into(),
                service: GunService {
                    moves: 1,
                    skills: BTreeMap::new(),
                    requirements: Requirements::default(),
                    turns_unlubricated: false,
                    also_lubricates: false,
                },
                turns_into: None,
                also_mends: None,
            }
            .message("gun")
        };
        assert_eq!(message("Done."), "Done.");
        assert_eq!(message("You fix the %1$s."), "You fix the gun.");
        assert_eq!(message("100%% fixed: %s"), "100% fixed: gun");
        let mut base = method("base", json!(1));
        base["requirements"] = json!({"components":[[["rag",2]]]});
        base["success_msg"] = json!("Tight.");
        let mut listed = method("listed", json!(1));
        listed["requirements"] = json!({"components":[[["base",1,"LIST"]]]});
        let mut into = method("into", json!(1));
        into["turns_into"] = json!("unnamed");
        let data = catalog(json!([
            {"type":"fault","id":"test_a","name":"n","description":"d",
             "mending_methods":[base, listed, into]},
            {"type":"fault","id":"unnamed"},
        ]));
        let methods = &data.fault("test_a").unwrap().methods;
        assert_eq!(methods.keys().collect::<Vec<_>>(), ["base", "listed"]);
        let need = &methods["listed"].service.requirements.components[0][0];
        assert_eq!((need.id.as_str(), need.count), ("rag", 2));
    }
}
