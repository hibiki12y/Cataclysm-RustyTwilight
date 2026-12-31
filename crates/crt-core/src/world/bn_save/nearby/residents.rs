//! A merchant's abstract stock cannot represent wear, a specific load, a
//! half-empty tool or a label. Such objects stay with the resident as
//! physical gear.

pub(super) mod profile;

use super::{
    super::items::{children, IN_HAND},
    Inventory, StartingItem,
};
use crate::world::community::{InstructorRecord, ResidentState};
use crate::world::items::standing_vessel;
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawResident {
    stored_calories: Option<i32>,
    stomach: Stomach,
    op_of_u: Opinion,
    personality: Personality,
    thirst: i32,
    fatigue: i32,
    sleep_deprivation: i32,
    healthy: f64,
    stim: i32,
    worn: Vec<Value>,
    weapon: Option<Value>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Opinion {
    owed: i32,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Personality {
    // BN stores this field as a signed char. Older imports omit personality.
    aggression: Option<i8>,
    // Larger numbers of an edited save wrap, as in BN.
    bravery: Option<i64>,
    collector: Option<i64>,
    altruism: Option<i64>,
}
impl Personality {
    /// BN reads all four members or none of them.
    fn bravery(&self) -> i8 {
        let complete =
            self.aggression.is_some() && self.collector.is_some() && self.altruism.is_some();
        self.bravery.filter(|_| complete).map_or(0, |v| v as i8)
    }

    fn altruism(&self) -> Result<i8> {
        self.altruism
            .map(i8::try_from)
            .transpose()
            .context("invalid BN resident altruism")
            .map(|v| v.unwrap_or(0))
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Stomach {
    calories: i32,
}

impl Inventory<'_> {
    fn resident_item(
        &mut self,
        row: &Value,
        held: bool,
        into: &mut Vec<StartingItem>,
    ) -> Result<()> {
        let name = row["typeid"]
            .as_str()
            .context("missing BN resident item id")?;
        let name = super::super::items::current_id(self.data, name);
        let Some(def) = self.data.item_definition(name) else {
            self.charge_item()?;
            self.warnings
                .insert("Unknown NPC equipment was omitted.".into());
            return Ok(());
        };
        // Only a hand keeps an open vessel upright.
        let upright = held && standing_vessel(def) && !children(row)?.is_empty();
        let flag = if upright { IN_HAND } else { "no_auto_equip" };
        into.extend(self.lasting_item(row, Some(flag))?);
        Ok(())
    }
}

/// BN writes the current level separately from the old peak and exercise.
/// Older saves may provide just the numeric level. Absence is not a reroll.
fn resident_skills(row: &Value, instructor: &mut InstructorRecord) -> Result<BTreeMap<String, u8>> {
    let mut skills = BTreeMap::new();
    if let Some(raw) = row.get("skills") {
        let values = raw.as_object().context("invalid BN resident skills")?;
        ensure!(values.len() <= 4096, "too many BN resident skills");
        for (id, item) in values {
            ensure!(
                !id.is_empty() && id.len() <= 128 && !id.chars().any(char::is_control),
                "invalid BN resident skill id"
            );
            let level: u8 = serde_json::from_value(item.get("level").unwrap_or(item).clone())
                .context("invalid BN resident skill level")?;
            if let Some(points) = item.get("exercise").and_then(Value::as_u64) {
                // Exercise does not increase the teacher's current skill.
                if points > 0 && points < 100 * (1 + u64::from(level)).pow(2) {
                    instructor.exercise.insert(id.clone(), points as u32);
                }
            }
            if level > 0 {
                skills.insert(id.to_owned(), level);
            }
        }
    }
    Ok(skills)
}

/// The legacy array wins even when empty. Keep the teacher's order and
/// omit the two built-in stances that are already available to everyone.
fn resident_styles(row: &Value, inventory: &mut Inventory<'_>) -> Result<Vec<String>> {
    let Some(raw) = row
        .get("ma_styles")
        .or_else(|| row["martial_arts_data"].get("ma_styles"))
    else {
        return Ok(Vec::new());
    };
    let rows = raw.as_array().context("invalid BN resident martial arts")?;
    ensure!(rows.len() <= 4096, "too many BN resident martial arts");
    let mut seen = std::collections::BTreeSet::new();
    let mut styles = Vec::new();
    for entry in rows {
        let id = entry.as_str().context("invalid BN resident martial art")?;
        ensure!(
            !id.is_empty() && id.len() <= 128 && !id.chars().any(char::is_control),
            "invalid BN resident martial art id"
        );
        if matches!(id, "style_none" | "style_kicks") || !seen.insert(id) {
            continue;
        }
        if inventory.data.martial_style(id).is_some() {
            styles.push(id.to_owned());
        } else {
            inventory
                .warnings
                .insert("Unknown NPC martial arts were omitted.".into());
        }
    }
    Ok(styles)
}

impl ResidentState {
    pub(super) fn read(
        n: &Value,
        inventory: &mut Inventory<'_>,
        stock: &mut BTreeMap<String, u16>,
        health: &profile::Health,
    ) -> Result<Self> {
        let raw = RawResident::deserialize(n)
            .context("invalid BN resident needs, personality or gear")?;
        let kcal = raw.stored_calories.unwrap_or(17400);
        ensure!(raw.healthy.is_finite(), "invalid BN resident health");
        if kcal > 17500
            || raw.thirst < -100
            || raw.fatigue < 0
            || !(0..=8640).contains(&raw.sleep_deprivation)
            || !(-200.0..=200.0).contains(&raw.healthy)
        {
            inventory
                .warnings
                .insert("Some NPC needs were limited to the CRT range.".into());
        }
        let stat = |current: &str, maximum: &str| {
            [current, maximum]
                .into_iter()
                .find_map(|key| u8::try_from(n[key].as_u64()?).ok())
        };
        let mut instructor = InstructorRecord {
            intelligence: stat("int_cur", "int_max"),
            perception: stat("per_cur", "per_max"),
            aggression: i16::from(raw.personality.aggression.unwrap_or(0)),
            altruism: raw.personality.altruism()?,
            shopkeeper: n["mission"] == 3,
            spells: super::super::progress::resident_spells(n, inventory.data, inventory.warnings)?,
            ..Default::default()
        };
        let body = profile::read(n, health, inventory)?;
        instructor.asked_until = body.asked_until;
        let web_walker = n["traits"]
            .as_array()
            .is_some_and(|traits| traits.iter().any(|t| t == "WEB_WALKER"))
            || n["mutations"].get("WEB_WALKER").is_some();
        let recoil = if inventory.shooting {
            match n.get("recoil") {
                None => None,
                Some(v) => {
                    let value = v
                        .as_f64()
                        .filter(|x| x.is_finite())
                        .context("invalid BN resident recoil")?;
                    let aimed = 3_000_000_u32
                        .saturating_sub((value.clamp(0.0, 3000.0) * 1000.0).round() as u32);
                    (aimed > 0).then_some(aimed)
                }
            }
        } else {
            None
        };
        let mut state = Self {
            webbed: body.webbed,
            flee_seconds: body.flee_seconds,
            fire_seconds: body.fire_seconds,
            recoil,
            profile: body.profile,
            web_walker,
            // A plain int in BN. Temporary changes are kept apart.
            dexterity: Some(n["dex_max"].as_f64().unwrap_or(8.0).clamp(0.0, 255.0) as u8),
            bravery: Some(raw.personality.bravery()),
            stored_kcal: kcal.min(17500),
            stomach_kcal: raw.stomach.calories,
            thirst: raw.thirst.max(-100),
            fatigue: raw.fatigue.max(0),
            sleep_deprivation: raw.sleep_deprivation.clamp(0, 8640),
            health: raw.healthy.round().clamp(-200., 200.) as i32,
            stimulant: raw.stim,
            owed: raw.op_of_u.owed,
            skills: resident_skills(n, &mut instructor)?,
            instructor: (instructor != InstructorRecord::default()).then_some(instructor),
            styles: resident_styles(n, inventory)?,
            worn: vec![],
            weapon: vec![],
            carried: vec![],
        };
        if let Some(item) = raw.weapon.filter(|it| it["typeid"] != "null") {
            inventory.resident_item(&item, true, &mut state.weapon)?;
        }
        for item in &raw.worn {
            inventory.resident_item(item, false, &mut state.worn)?;
        }
        // BN sells the whole inventory of a shopkeeper (`npc::is_shopkeeper`).
        let shopkeeper = n["mission"] == 3
            || n["myclass"]
                .as_str()
                .and_then(|class| inventory.data.npc_class_gear(class))
                .is_some_and(|class| class.shop.is_some());
        let keeps_gear = inventory.keep_resident_gear && !shopkeeper;
        for item in n["inv"]
            .as_array()
            .context("invalid BN resident inventory")?
        {
            let name = item["typeid"]
                .as_str()
                .context("missing BN resident item id")?;
            if inventory.data.item_definition(name).is_some_and(|def| {
                !def.liquid
                    && def.tool_capacity == 0
                    && def.battery.is_none()
                    && def.price_postapoc.unwrap_or(def.price) > 0
                    && !def.flags.contains("NO_DROP")
                    && !def.flags.contains("TRADER_AVOID")
                    && !(keeps_gear
                        && crate::world::community::outfit::is_resident_gear(def))
            }) && [
                "contents",
                "charges",
                "damage",
                "damaged",
                "curammo",
                "rot",
                "item_tags",
                "poison",
                "active",
                "item_counter",
            ]
            .iter()
            .all(|k| item.get(k).is_none())
                && !inventory.keeps_state(item)?
                // Goods that the stock cannot hold are carried instead.
                && stock.get(name).map_or(stock.len() < 256, |&n| n < u16::MAX)
            {
                inventory.charge_item()?;
                *stock.entry(name.into()).or_default() += 1;
            } else {
                inventory.resident_item(item, false, &mut state.carried)?;
            }
        }
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::bn_save::nearby::{Budget, ImportLimit};
    use serde_json::json;

    fn read_recoil(raw: Value, shooting: bool) -> Result<Option<u32>> {
        let data = crate::Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2}
            ])
            .to_string(),
        )?;
        let mut warnings = std::collections::BTreeSet::new();
        let mut inv = Inventory {
            turn: 0,
            native_world: true,
            runs_enabled: false,
            bags_enabled: false,
            traps_enabled: false,
            cataclysm: 0,
            data: &data,
            warnings: &mut warnings,
            items: Budget::new(ImportLimit::WorldItems),
            read: Budget::new(ImportLimit::ReadRecords),
            state_bytes: usize::MAX,
            parts: Inventory::part_room(),
            owner: None,
            shooting,
            keep_resident_gear: false,
            vehicle_contents_enabled: false,
            flight_enabled: false,
            active_tools_enabled: false,
            emitters_enabled: false,
            suits_enabled: false,
            rebreathers_run: false,
            tailoring_enabled: false,
            carriers_enabled: false,
            import_state: false,
            ownership: false,
            carrier_scope: None,
            carrier_path: Vec::new(),
            carried: Vec::new(),
        };
        let mut stock = BTreeMap::new();
        let health = profile::health(
            &json!({"hp_cur":[100,100,100,100,100,100],"hp_max":[100,100,100,100,100,100]}),
        )?
        .expect("alive");
        let state = ResidentState::read(&raw, &mut inv, &mut stock, &health)?;
        Ok(state.recoil)
    }

    /// Checks BN `recoil` import clamping and conversion to `aimed` under
    /// `NPC_COMBAT_SHOOTING`, plus omission on earlier waves and rejection of
    /// non-numeric values (#22, #23).
    #[test]
    fn imports_bn_recoil_only_in_shooting_wave() {
        let base = |extra: Value| {
            let mut v = json!({"stored_calories":17000,"inv":[]});
            if let Some(obj) = extra.as_object() {
                for (k, val) in obj {
                    v[k] = val.clone();
                }
            }
            v
        };
        assert_eq!(read_recoil(base(json!({})), true).unwrap(), None);
        assert_eq!(
            read_recoil(base(json!({"recoil": 0})), true).unwrap(),
            Some(3_000_000)
        );
        assert_eq!(
            read_recoil(base(json!({"recoil": 269.0891})), true).unwrap(),
            Some(2_730_911)
        );
        assert_eq!(
            read_recoil(base(json!({"recoil": 5000})), true).unwrap(),
            None
        );
        assert_eq!(
            read_recoil(base(json!({"recoil": -3})), true).unwrap(),
            Some(3_000_000)
        );
        // Earlier wave ignores recoil completely.
        assert_eq!(
            read_recoil(base(json!({"recoil": 100})), false).unwrap(),
            None
        );
        // Non-numeric recoil is rejected.
        assert!(read_recoil(base(json!({"recoil": "bad"})), true).is_err());
    }
}
