//! Import one living survivor from the UTF-8 save written by game::serialize.
//! The optional nearby importer reads a separate set of local world files.
mod actors;
mod cages;
pub(super) use cages::PendingCage;
pub(super) mod effects;
mod evolution;
pub(super) use evolution::NativeEvolution;
pub(super) mod modifiers;
pub use modifiers::NativeModifier;
pub(super) mod monsters;
mod nearby;
pub(super) use nearby::{choose_spawn, Boarding, Journal, MAX_AREAS};
pub use nearby::{NativeLesson, NativeSpellPractice, NativeSpellStudy, NativeStairPush};
mod progress;
use super::World;
use crate::{
    character::{Attributes, CharacterProfile, Points, StartingEquipment, StartingItem},
    BodyPart, Calendar, Catalog, Side,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

const LIMIT: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BnSave {
    version: u8,
    /// The release that read the save chose these rules. Imports from
    /// 0.206.0 and earlier have only the flags below.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) wave: Option<super::rules::Wave>,
    turn: u32,
    name: String,
    position: Option<[i32; 3]>,
    profile: CharacterProfile,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    styles: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selected_style: Option<String>,
    health: [(u16, u16); 6],
    stamina: u32,
    pain: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    radiation: Option<u16>,
    stored_kcal: i32,
    stomach_kcal: i32,
    thirst: i32,
    fatigue: i32,
    sleep_deprivation: i32,
    stimulant: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nearby: Option<nearby::Nearby>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wiring: Option<super::settlement::Wiring>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    floors: Option<Vec<nearby::Nearby>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    actors: Option<actors::Actors>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    progress: Option<progress::Progress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    missions: Option<Journal>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    native_lesson: Option<NativeLesson>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    spell_study: Option<NativeSpellStudy>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pet_play_activity: Option<super::dogs::NativePlay>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_inventory: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    caged_animals: Option<Vec<cages::Occupied>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_pet_leashes: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_pet_bags: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_pet_armor: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_pet_feeding: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_pet_play: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_pet_training: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_mount_fear: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_mount_stairs: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_pet_stash_activity: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_mounted_combat: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_pet_push: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_companions: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_companion_actions: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_robot_controls: bool,
    /// Since v0.201.0, robots can be deployed, reloaded and unloaded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_robot_items: bool,
    /// New world imports retain monster firearm clocks and ammunition.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    monster_guns: bool,
    /// New imports retain positive BN friendliness as a countdown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    robot_pulses: bool,
    /// Exact chassis damage can be present before a map starts ticking.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    death_effects: bool,
    /// Native ignition, and ammunition left only in a destroyed chassis.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    death_blasts: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pet_stash_activity: Option<nearby::NativeStash>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    animal_work: Option<nearby::NativeWork>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_records: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_provision: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_height: Option<u16>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    base_speed: Option<u16>,
    warnings: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Player {
    base_height: Option<u16>,
    // Creature::serialize writes the unmodified speed here. speed_bonus
    // is a transient sum rebuilt each turn from load, health and weather.
    #[serde(default, deserialize_with = "crate::present")]
    speed: Option<u16>,
    name: String,
    abs_pos: Option<[i32; 3]>,
    str_max: u8,
    dex_max: u8,
    int_max: u8,
    per_max: u8,
    profession: Option<String>,
    scenario: Option<String>,
    male: Option<bool>,
    base_age: Option<u8>,
    cash: Option<i32>,
    stamina: u32,
    #[serde(default)]
    pain: u16,
    #[serde(default)]
    radiation: u16,
    #[serde(default)]
    thirst: i32,
    #[serde(default)]
    fatigue: i32,
    #[serde(default)]
    stim: i32,
    #[serde(default)]
    healthy: f32,
    #[serde(default)]
    healthy_mod: f32,
    #[serde(default)]
    pkill: u16,
    #[serde(default)]
    sleep_deprivation: i32,
    stored_calories: Option<i32>,
    #[serde(default)]
    traits: BTreeSet<String>,
    #[serde(default)]
    skills: BTreeMap<String, Value>,
    #[serde(default)]
    body: BTreeMap<String, Health>,
    #[serde(default)]
    items_identified: BTreeSet<String>,
    #[serde(default)]
    worn: Vec<Value>,
    #[serde(default)]
    inv: Vec<Value>,
    weapon: Option<Value>,
    #[serde(default)]
    stomach: Value,
    #[serde(default)]
    mutations: BTreeMap<String, Value>,
    #[serde(flatten)]
    progress: progress::Native,
    #[serde(default)]
    effects: Value,
    #[serde(default)]
    morale: Value,
    focus_pool: Option<i32>,
    #[serde(default)]
    martial_arts_data: MartialArts,
    ma_styles: Option<BTreeSet<String>>,
    style_selected: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct MartialArts {
    ma_styles: BTreeSet<String>,
    style_selected: Option<String>,
    keep_hands_free: bool,
}
#[derive(Deserialize)]
struct Health {
    hp_cur: u16,
    hp_max: u16,
}

fn children(item: &Value) -> Result<&[Value]> {
    match item.get("contents") {
        None => Ok(&[]),
        Some(v) => v
            .as_array()
            .or_else(|| v["items"].as_array())
            .map(Vec::as_slice)
            .context("unsupported BN contents"),
    }
}
fn count(item: &Value) -> Result<Option<u32>> {
    item.get("charges")
        .map(|v| serde_json::from_value(v.clone()).context("invalid BN item charges"))
        .transpose()
}
struct Inventory<'a> {
    turn: u32,
    native_world: bool,
    data: &'a Catalog,
    warnings: &'a mut BTreeSet<String>,
    remaining: usize,
}
fn mission_tag(value: Option<&Value>) -> Result<Option<i32>> {
    match value.map(i32::deserialize).transpose()?.unwrap_or(-1) {
        -1 => Ok(None),
        n if n > 0 => Ok(Some(n)),
        _ => anyhow::bail!("invalid BN mission tag"),
    }
}

impl StartingItem {
    pub(in crate::world) fn valid_water_poison(&self, strength: u8) -> bool {
        (1..=super::items::max_water_poison(&self.id)).contains(&strength)
            && self.count == 1
            && self.container.is_some()
            && self
                .charges
                .is_some_and(|n| n > 0 && n <= u32::from(u16::MAX))
            && self.rot_seconds.is_none()
            && self.contents.is_empty()
            && self.ammo.is_none()
            && self.magazine.is_none()
            && self.gun_mods.is_empty()
    }

    fn contains_poisoned_water(&self) -> bool {
        self.water_poison.is_some() || self.contents.iter().any(Self::contains_poisoned_water)
    }
}

fn mask_state(
    row: &Value,
    active: bool,
    filter: u16,
    charged_or_primed: bool,
) -> Result<Option<crate::GasMask>> {
    ensure!(
        row.get("item_vars").map_or(true, Value::is_object),
        "invalid BN mask variables"
    );
    let read = |name: &str| -> Result<Option<u16>> {
        match row["item_vars"].get(name) {
            None => Ok(None),
            Some(Value::String(n)) => Ok(Some(n.parse().context("invalid BN mask variable")?)),
            Some(n) => Ok(Some(u16::deserialize(n)?)),
        }
    };
    let absorbed = read("gas_absorbed")?.unwrap_or(0);
    let expected = if active { filter } else { 0 };
    ensure!(
        read("overwrite_env_resist")?.unwrap_or(expected) == expected
            && absorbed < 100
            && (!active || charged_or_primed),
        "invalid BN gas mask state"
    );
    Ok((active || absorbed > 0).then_some(crate::GasMask {
        active,
        absorbed: absorbed as u8,
    }))
}

/// BN stores item variables as strings, including boolean flags. A cell
/// that has never been carried catches up from world turn zero instead.
fn relic_turn(row: &Value, now: u32) -> Result<Option<u64>> {
    let vars = &row["item_vars"];
    ensure!(
        vars.is_null() || vars.is_object(),
        "invalid BN battery variables"
    );
    let last = match vars.get("last_relic_process") {
        None => 0,
        Some(Value::String(n)) => n.parse::<u32>().context("invalid BN battery clock")?,
        Some(n) => u32::deserialize(n)?,
    };
    ensure!(last <= now, "future BN battery clock");
    let carried = match vars.get("relic_was_in_inventory") {
        None => false,
        Some(Value::Bool(flag)) => *flag,
        Some(v) if v == "1" || v == "true" || v == 1 => true,
        Some(v) if v == "0" || v == "false" || v == 0 => false,
        _ => anyhow::bail!("invalid BN battery inventory flag"),
    };
    Ok((last != 0 || carried).then_some(u64::from(last)))
}

impl Inventory<'_> {
    fn item(&mut self, row: &Value, flag: Option<&str>, depth: u8) -> Result<StartingItem> {
        self.remaining = self.remaining.checked_sub(1).context("too many BN items")?;
        ensure!(depth < 24, "BN item nesting too deep");
        ensure!(
            row["item_vars"].get("contained_json").is_none()
                && row["item_vars"].get("contained_name").is_none(),
            "occupied BN carriers require a top-level player slot and world import"
        );
        let name = row["typeid"].as_str().context("missing BN item typeid")?;
        let def = self
            .data
            .item_definition(name)
            .with_context(|| format!("unknown BN item {name}"))?;
        let mut gear = StartingItem {
            id: name.to_owned(),
            count: 1,
            charges: count(row)?,
            mission_uid: mission_tag(row.get("mission_id"))?,
            ..Default::default()
        };
        if let Some(flag) = flag {
            gear.flags.insert(flag.to_owned());
        }
        // monster::to_item writes damage, a label and SPAWN_FRIENDLY on a
        // robot's item. The native robot item rules keep them on one loose
        // item without contents; any other loses them as before. Damage
        // past BN's limit, or a label CRT cannot show, is left out alone.
        let robot_kind = self.native_world
            && depth == 0
            && children(row)?.is_empty()
            && self
                .data
                .monster_definitions()
                .any(|d| d.revert_to_itype.as_deref() == Some(name));
        let mut robot = crate::character::RobotItemState::default();
        if let Some(raw) = row.get("damaged").or_else(|| row.get("damage")) {
            let n = serde_json::from_value::<i32>(raw.clone()).context("invalid BN item damage")?;
            if robot_kind && n > 0 && n as u32 <= crate::character::RobotItemState::MAX_DAMAGE {
                robot.damage = n as u32;
            } else if n != 0 {
                let kind = self.data.item_kind(name).context("missing BN item")?;
                let max = self
                    .data
                    .combat_durability(kind)
                    .or_else(|| def.fist_weapon.map(|(_, d)| d))
                    .map_or(0, |d| d.max_damage)
                    .max(self.data.armor_profile(kind).map_or(0, |d| d.max_damage))
                    .max(def.gun_durability.map_or(0, |d| d.max_damage))
                    .max(def.pet_armor.as_ref().map_or(0, |a| a.max_damage))
                    .max(
                        self.data
                            .respirator(kind)
                            .filter(|_| self.native_world && def.use_actions.contains("GASMASK"))
                            .map_or(0, |(_, d, _)| d.max_damage),
                    )
                    .max(
                        self.data
                            .blocking_armor(kind)
                            .map_or(0, |(_, d)| d.max_damage),
                    );
                if let Some(limit) = self
                    .data
                    .wreck_limit(name)
                    .filter(|_| self.native_world && n > 0)
                {
                    ensure!(n as u32 <= limit, "excessive BN wreck damage");
                    gear.damage = Some(n as u32);
                } else if let Some(part) = self
                    .data
                    .gun_mod_stats(kind)
                    .and_then(|p| p.wear)
                    .filter(|_| n > 0)
                {
                    ensure!(n as u32 <= part.max_damage, "excessive BN gunmod damage");
                    gear.damage = Some(n as u32);
                } else if n < 0 || max == 0 || def.count_by_charges || def.liquid {
                    self.warnings
                        .insert("Unsupported item wear or reinforcement was omitted.".into());
                } else {
                    let n = n as u32;
                    let limit = max.checked_mul(1000).context("invalid wear limit")?;
                    ensure!(n <= limit, "excessive BN item damage");
                    // Preserve the damage_level tier, then choose the nearest
                    // whole increment. A tiny nick must not become undamaged.
                    let level = (3 * u64::from(n - 1) / u64::from(limit - 1) + 1) as u8;
                    let low = (n / 1000).max(1);
                    let high = n.div_ceil(1000);
                    gear.damage = [low, high].into_iter().min_by_key(|&units| {
                        (
                            crate::catalog::damage_level(units, max).abs_diff(level),
                            (units * 1000).abs_diff(n),
                        )
                    });
                    if n % 1000 != 0 {
                        self.warnings.insert(
                            "Partial item wear was rounded to whole CRT increments.".into(),
                        );
                    }
                }
            }
        }
        let kind = self.data.item_kind(name).context("missing BN item")?;
        let food = self.data.food_stats(kind);
        let active = row
            .get("active")
            .map(bool::deserialize)
            .transpose()?
            .unwrap_or(false);
        let counter = row
            .get("item_counter")
            .map(i32::deserialize)
            .transpose()?
            .unwrap_or(0);
        if let Some(filter) = self.data.gas_mask_filter(kind) {
            gear.gas_mask = mask_state(
                row,
                active,
                filter,
                def.charges_per_use > 0 || gear.charges.is_some_and(|n| n > 0),
            )?;
        }
        if active || counter != 0 {
            ensure!(
                !def.flags.contains("BOMB")
                    && self.data.explosion_stats(kind).is_none()
                    && self.data.pulse_tool(kind).is_none(),
                "a live BN explosive cannot be imported safely: {name}"
            );
            if active && def.use_actions.contains("CABLE_ATTACH") {
                self.warnings
                    .insert("Loose active cables keep their charge but start disconnected.".into());
            } else if food.is_none() && (gear.gas_mask.is_none() || counter != 0) {
                self.warnings
                    .insert("Active tools and non-food item timers are not resumed.".into());
            }
        }
        let edible = def.kind == "COMESTIBLE" || food.is_some();
        let poison = row
            .get("poison")
            .map(i32::deserialize)
            .transpose()?
            .unwrap_or(0);
        let tags = row
            .get("item_tags")
            .map(Vec::<String>::deserialize)
            .transpose()?
            .unwrap_or_default();
        ensure!(
            tags.len() <= 256
                && tags
                    .iter()
                    .all(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)),
            "invalid BN item tags"
        );
        if robot_kind {
            robot.friendly = tags.iter().any(|s| s == "SPAWN_FRIENDLY");
            robot.hostile = tags.iter().any(|s| s == "SPAWN_HOSTILE");
            robot.unavailable = active
                || tags.iter().any(|s| s == "RADIO_MOD")
                || row["item_vars"].get("place_monster_override").is_some();
            if let Some(label) = row["item_vars"].get("item_label") {
                let label = label.as_str().context("invalid BN item label")?;
                // BN's rename_pet accepts a blank name. Keep the rest of
                // the state, as damage past the limit keeps the rest too.
                let named = crate::character::RobotItemState {
                    label: Some(label.to_owned()),
                    ..Default::default()
                };
                if named.valid() {
                    robot.label = named.label;
                } else {
                    self.warnings
                        .insert("A robot item name CRT cannot show was omitted.".into());
                }
            }
            gear.robot = robot.nonempty();
        }
        if matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR") && !def.count_by_charges {
            use crate::crafting::{Alterations, GarmentSize};
            let has = |tag: &str| tags.iter().any(|s| s == tag);
            let fitted = has("FIT") && def.flags.contains("VARSIZE") && !def.flags.contains("FIT");
            let size = if has("UNDERSIZE") {
                Some(GarmentSize::Undersize)
            } else if has("resized_small") {
                Some(GarmentSize::ResizedSmall)
            } else if has("OVERSIZE") {
                Some(GarmentSize::Oversize)
            } else if has("resized_large") {
                Some(GarmentSize::ResizedLarge)
            } else {
                None
            };
            if fitted || size.is_some() {
                gear.alterations = Some(Alterations {
                    fitted,
                    size,
                    reinforced: false,
                });
            }
        }
        ensure!(
            (def.medicine.is_none()
                && !def.use_actions.contains("ANTIFUNGAL")
                && !def.use_actions.contains("FUNGICIDE"))
                || !tags
                    .iter()
                    .any(|s| matches!(s.as_str(), "NO_INGEST" | "INEDIBLE")),
            "unsafe BN medicine cannot be imported: {name}"
        );
        let inner = children(row)?;
        let hazard = tags.iter().any(|s| {
            matches!(
                s.as_str(),
                "DIRTY" | "FILTHY" | "HIDDEN_POISON" | "HIDDEN_HALLU" | "RADIOACTIVE"
            )
        });
        let water_limit = super::items::max_water_poison(name);
        if water_limit > 0 {
            ensure!(
                !hazard
                    && !tags
                        .iter()
                        .any(|s| matches!(s.as_str(), "NO_INGEST" | "INEDIBLE"))
                    && (0..=i32::from(water_limit)).contains(&poison)
                    && (poison == 0
                        || depth > 0 && def.liquid && def.count_by_charges && inner.is_empty()),
                "invalid BN water contamination: {name}"
            );
            gear.water_poison = (poison > 0).then_some(poison as u8);
        } else {
            ensure!(
                (!edible && inner.is_empty()) || (poison == 0 && !hazard),
                "unsafe BN food or medicine cannot be imported: {name}"
            );
        }
        if hazard
            || tags
                .iter()
                .any(|s| matches!(s.as_str(), "FROZEN" | "COLD" | "HOT" | "WET"))
        {
            self.warnings.insert(
                "Temperature, moisture and non-food contamination tags are not simulated.".into(),
            );
        }
        if let Some(rot) = row.get("rot") {
            let n = i32::deserialize(rot).context("invalid BN accumulated rot")?;
            ensure!(n >= 0, "negative BN accumulated rot");
            if n > 0 && food.is_some_and(|f| f.spoils_seconds > 0) {
                gear.rot_seconds = Some(n as u32);
            }
        }
        if let Some(cell) = def.battery {
            if let [child] = inner {
                ensure!(
                    child["typeid"] == "battery",
                    "unsupported nested battery ammo"
                );
                gear.charges = Some(count(child)?.context("missing battery charge")?);
            } else {
                ensure!(inner.is_empty(), "multiple nested battery stacks");
            }
            let charges = gear.charges.unwrap_or(0);
            ensure!(charges <= cell.capacity, "battery over capacity");
            if self.native_world && def.self_charge.is_some() {
                gear.relic_turn = relic_turn(row, self.turn)?;
            }
            gear.charges = Some(charges);
            return Ok(gear);
        }
        let gun = self.data.gun_stats(kind);
        let mag = self.data.magazine_stats(kind);
        if gun.is_some() || mag.is_some() {
            // Resolve conversions before validating the magazine. Native BN
            // contents may put the magazine before or after a fitted part.
            let mut mods = Vec::new();
            for child in inner {
                let Some(k) = child["typeid"]
                    .as_str()
                    .and_then(|s| self.data.item_kind(s))
                else {
                    continue;
                };
                if self.data.integral_mods(kind).any(|part| part == k) {
                    ensure!(
                        children(child)?.is_empty() && count(child)?.unwrap_or_default() == 0,
                        "unsupported loaded integral gunmod"
                    );
                    continue;
                }
                if gun.is_some()
                    && self.data.gun_mod_stats(k).is_some_and(|m| {
                        m.supported
                            || m.difficult
                            || m.adds_firing_modes()
                            || m.waterproof
                            || m.wear.is_some()
                    })
                {
                    let part = self.item(child, None, depth + 1)?;
                    ensure!(
                        part.contents.is_empty() && part.charges.unwrap_or_default() == 0,
                        "unsupported BN gunmod contents"
                    );
                    mods.push(k);
                    gear.gun_mods.push(part);
                }
            }
            let configured =
                self.data
                    .assembled_gun(kind, &mods, crate::catalog::GunModRules::Wear);
            ensure!(
                mods.is_empty() || configured.is_ok(),
                "incompatible BN gun modifications"
            );
            let gun = configured.as_deref().ok();
            if let Some(mode) = row
                .get("mode")
                .or_else(|| row["item_vars"].get("item::mode"))
            {
                let id = mode.as_str().context("invalid BN firing mode")?;
                if id != "DEFAULT" && gun.is_some() {
                    if gun.is_some_and(|g| g.modes.contains_key(id)) {
                        gear.fire_mode = Some(id.to_owned());
                    } else {
                        self.warnings
                            .insert("Unavailable BN firing mode was reset.".into());
                    }
                }
            }
            if let Some(gun) = gun {
                let faults = row
                    .get("faults")
                    .map(BTreeSet::<String>::deserialize)
                    .transpose()?
                    .unwrap_or_default();
                let dirt = match row["item_vars"].get("dirt") {
                    None => 0,
                    Some(Value::String(n)) => n.parse::<u16>().context("invalid BN gun dirt")?,
                    Some(n) => u16::deserialize(n)?,
                };
                let state = crate::GunCondition {
                    dirt,
                    blackpowder: faults.contains("fault_gun_blackpowder"),
                    unlubricated: faults.contains("fault_gun_unlubricated"),
                    spent: faults.contains("fault_gun_chamber_spent"),
                };
                if state != crate::GunCondition::default() {
                    state.validate(gun.reliability)?;
                    gear.gun_condition = Some(state);
                }
            }
            // Integral guns use curammo and charges. Detachable magazines
            // are physical items and can themselves contain a round stack.
            let mut loaded = None;
            if let Some(ammo) = row.get("curammo").and_then(Value::as_str) {
                if ammo != "null" && gear.charges.unwrap_or_default() > 0 {
                    loaded = Some((ammo.to_owned(), gear.charges));
                }
            }
            for child in inner {
                let id = child["typeid"].as_str().context("missing BN gun content")?;
                let k = self.data.item_kind(id).context("unknown BN gun content")?;
                if mods.contains(&k) || self.data.integral_mods(kind).any(|part| part == k) {
                    continue;
                }
                if self.data.ammo_stats(k).is_some() {
                    ensure!(
                        children(child)?.is_empty() && loaded.is_none() && gear.magazine.is_none(),
                        "ambiguous BN ammunition"
                    );
                    loaded = Some((id.to_owned(), count(child)?));
                } else if self.data.magazine_stats(k).is_some() {
                    ensure!(
                        gun.is_some_and(|g| g.accepts_magazine(id))
                            && gear.magazine.is_none()
                            && loaded.is_none(),
                        "incompatible BN magazine"
                    );
                    let m = self.item(child, None, depth + 1)?;
                    ensure!(m.contents.is_empty(), "unsupported BN magazine contents");
                    if m.damage.is_some() {
                        self.warnings
                            .insert("Installed magazine wear was omitted.".into());
                    }
                    gear.magazine = Some(m.id);
                    gear.ammo = m.ammo;
                    gear.charges = m.charges;
                } else {
                    self.warnings
                        .insert(format!("{name}: nested solid items separated"));
                    gear.contents
                        .push(self.item(child, Some("no_auto_equip"), depth + 1)?);
                }
            }
            if let Some((ammo, amount)) = loaded {
                let round = self
                    .data
                    .item_kind(&ammo)
                    .and_then(|k| self.data.ammo_stats(k))
                    .context("unknown BN ammunition")?;
                let capacity = if let Some(holder) = mag {
                    ensure!(holder.accepts_ammo(round), "incompatible BN ammunition");
                    holder.capacity
                } else {
                    let gun = gun.context("missing BN gun")?;
                    ensure!(
                        gun.integral() && gun.accepts_ammo(round),
                        "missing BN magazine or incompatible round"
                    );
                    gun.clip_size
                };
                let amount = amount.context("missing BN round count")?;
                ensure!(
                    (1..=u32::from(capacity)).contains(&amount),
                    "invalid BN round count"
                );
                gear.ammo = Some(ammo);
                gear.charges = Some(amount);
            } else if gear.magazine.is_none() {
                ensure!(gear.charges.unwrap_or(0) == 0, "missing BN ammunition type");
                gear.charges = None;
            }
            return Ok(gear);
        }
        if let [child] = inner {
            let inner_id = child["typeid"]
                .as_str()
                .context("missing contained item typeid")?;
            let content = self
                .data
                .item_definition(inner_id)
                .with_context(|| format!("unknown BN item {inner_id}"))?;
            if let Some(slot) = def
                .container
                .filter(|_| content.liquid && content.count_by_charges)
            {
                let mut item = self.item(child, flag, depth + 1)?;
                let n = u16::try_from(item.charges.context("missing liquid count")?)?;
                ensure!(
                    n > 0
                        && (slot.seals || def.unseals_into.is_some() || def.opened_package)
                        && slot.watertight
                        && content.volume_for(n) <= slot.capacity_ml,
                    "invalid liquid stack"
                );
                if gear.damage.is_some() {
                    self.warnings
                        .insert("Liquid container wear was omitted.".into());
                }
                if !slot.seals && def.unseals_into.is_none() {
                    item.flags.insert("bn_opened".into());
                } else if !slot.seals {
                    item.flags.insert("bn_sealed".into());
                    let opened = def
                        .unseals_into
                        .as_deref()
                        .and_then(|id| self.data.item_definition(id))
                        .context("unknown BN opened vessel")?;
                    ensure!(
                        opened
                            .container
                            .is_some_and(|s| s.watertight && content.volume_for(n) <= s.capacity_ml)
                            && opened.unseals_into.is_none(),
                        "invalid opened BN vessel"
                    );
                }
                item.container = Some(name.into());
                return Ok(item);
            }
        }
        // Empty sealed packages migrate in BN on load. Separating solid
        // contents also opens the package, leaving the real reusable vessel.
        if let Some(opened) = &def.unseals_into {
            ensure!(
                self.data.item_kind(opened).is_some(),
                "unknown BN opened vessel"
            );
            gear.id.clone_from(opened);
        }
        if inner.iter().any(|it| {
            !def.flags.contains("DIGITAL_STORAGE")
                || !(it["mission_id"].as_i64().is_some_and(|n| n > 0)
                    || self.native_world && it["typeid"] == crate::community::ANALYSIS_FILE)
                || !it["typeid"]
                    .as_str()
                    .and_then(|id| self.data.item_definition(id))
                    .is_some_and(|d| d.flags.contains("DIGITAL"))
        }) {
            self.warnings
                .insert(format!("{name}: nested solid items separated"));
        }
        for child in inner {
            gear.contents
                .push(self.item(child, Some("no_auto_equip"), depth + 1)?);
        }
        if def.count_by_charges {
            let n = gear.charges.unwrap_or(u32::from(def.default_charges));
            ensure!((1..=u32::from(u16::MAX)).contains(&n), "invalid BN stack");
        } else if def.tool_capacity > 0 {
            // BN omits a zero charge count. The catalog initial_charges
            // apply to a newly spawned tool, not to a depleted saved one.
            let fuel = gear.charges.unwrap_or(0);
            ensure!(fuel <= def.tool_capacity, "tool over capacity");
            gear.charges = Some(fuel);
        }
        Ok(gear)
    }
}

impl BnSave {
    pub fn load(path: &Path, data: &Catalog) -> Result<Self> {
        let mut text = String::new();
        std::fs::File::open(path)?
            .take(LIMIT as u64 + 1)
            .read_to_string(&mut text)?;
        Self::parse(&text, data).with_context(|| path.display().to_string())
    }
    pub fn parse(text: &str, data: &Catalog) -> Result<Self> {
        let save = Self::parse_source(text, data, false)?;
        save.validate()?;
        Ok(save)
    }

    /// World imports validate in load_world, once the native inventory,
    /// cages and actor records can be checked against the loaded areas.
    fn parse_source(text: &str, data: &Catalog, native_world: bool) -> Result<Self> {
        ensure!(text.len() <= LIMIT, "BN save exceeds 32 MiB");
        let (header, body) = text
            .trim_start_matches('\u{feff}')
            .split_once('\n')
            .context("missing BN save header")?;
        let version: u8 = header
            .trim_end()
            .strip_prefix("# version ")
            .context("missing BN version")?
            .parse()?;
        ensure!(
            (29..=30).contains(&version),
            "unsupported BN save version {version}"
        );
        let mut root: Value = serde_json::from_str(body)?;
        ensure!(root.is_object(), "BN save body must be a JSON object");
        let turn: u32 = serde_json::from_value(root["turn"].take()).context("invalid BN turn")?;
        let missions = Some(Journal::read(&root, turn)?);
        // BN spawns this gun only while mounted. Reconstruct it from
        // the mech, never as a second, detachable inventory item.
        let mech_weapon = root["player"]["mounted_creature"]
            .as_u64()
            .and_then(|id| root["active_monsters"].get(usize::try_from(id).ok()?))
            .and_then(|m| data.monster_definition(m["typeid"].as_str()?))
            .filter(|d| d.rideable_mech())
            .and_then(|d| d.mech_weapon.as_deref());
        let mut player: Player =
            serde_json::from_value(root["player"].take()).context("invalid BN player")?;
        ensure!(
            !player.name.trim().is_empty()
                && player.name.len() <= 256
                && !player.name.chars().any(char::is_control),
            "invalid BN player name"
        );
        let stats = Attributes {
            strength: player.str_max,
            dexterity: player.dex_max,
            intelligence: player.int_max,
            perception: player.per_max,
        };
        ensure!(
            [
                stats.strength,
                stats.dexterity,
                stats.intelligence,
                stats.perception
            ]
            .iter()
            .all(|n| (1..=20).contains(n)),
            "unsupported BN attributes"
        );
        let mut warnings = BTreeSet::from([
            "Only the survivor is transferred. Map, NPCs, quests and world history start fresh."
                .to_owned(),
        ]);
        let progress = Some(progress::Progress::read(&mut player, data, &mut warnings)?);
        let actors = Some(actors::Actors::read(
            &player,
            turn,
            data,
            native_world,
            &mut warnings,
        )?);
        // BN still reads legacy top-level styles ahead of martial_arts_data.
        let (mut styles, selected) = match player.ma_styles {
            Some(styles) => (styles, player.style_selected),
            None => {
                let arts = player.martial_arts_data;
                if arts.keep_hands_free {
                    warnings.insert("The hands-free combat preference is not imported.".into());
                }
                (arts.ma_styles, arts.style_selected)
            }
        };
        styles.remove("style_none");
        styles.retain(|id| {
            if data.martial_style(id).is_some() {
                true
            } else {
                warnings.insert("Unknown martial arts were omitted.".into());
                false
            }
        });
        let selected_style = selected.filter(|id| {
            if id == "style_none" {
                return false;
            }
            if styles.contains(id) {
                return true;
            }
            warnings.insert("Unavailable martial style was deselected.".into());
            false
        });
        let mut skills = BTreeMap::new();
        for (id, value) in player.skills {
            let n: u8 = serde_json::from_value(value.get("level").unwrap_or(&value).clone())?;
            if n > 0 {
                ensure!(n <= 10, "unsupported {id} level");
                skills.insert(id, n);
            }
        }
        let mut health = [(1, 1); 6];
        if player.body.is_empty() {
            warnings.insert("No BN body pools were supplied. Health starts at full.".into());
        } else {
            for part in BodyPart::MAIN {
                let h = player.body.get(part.id()).context("missing BN body part")?;
                ensure!(
                    h.hp_max > 0 && h.hp_cur <= h.hp_max && (!part.is_vital() || h.hp_cur > 0),
                    "invalid or dead BN survivor"
                );
                health[part.main_index()] = (h.hp_cur, h.hp_max);
            }
        }
        let mut inventory = Inventory {
            turn,
            native_world,
            data,
            warnings: &mut warnings,
            remaining: 4096,
        };
        let mut items = vec![];
        let mut cages = Vec::new();
        for row in &player.worn {
            let mut item = inventory.profile_item(row, None, items.len(), &mut cages)?;
            if data
                .item_kind(&item.id)
                .and_then(|kind| data.shield_gear(kind))
                .is_some()
            {
                // item::set_side stores the side enum as a decimal string
                // in data_vars and erases it when the side is unspecified.
                let vars = row
                    .get("item_vars")
                    .map(|v| v.as_object().context("invalid BN shield variables"))
                    .transpose()?;
                if let Some(side) = vars.and_then(|v| v.get("lateral")) {
                    item.shield_side = match side.as_str() {
                        Some("1") => Some(Side::Left),
                        Some("2") => Some(Side::Right),
                        Some("0") => None,
                        _ => anyhow::bail!("invalid BN shield side"),
                    };
                }
            }
            items.push(item);
        }
        if let Some(weapon) = player
            .weapon
            .filter(|w| w["typeid"] != "null" && !mech_weapon.is_some_and(|id| w["typeid"] == id))
        {
            items.push(inventory.profile_item(
                &weapon,
                Some("auto_wield"),
                items.len(),
                &mut cages,
            )?);
        }
        for row in &player.inv {
            items.push(inventory.profile_item(
                row,
                Some("no_auto_equip"),
                items.len(),
                &mut cages,
            )?);
        }
        let stamina = player.stamina.min(data.stamina_rules().maximum);
        if stamina != player.stamina {
            warnings.insert("Stamina limited to CRT maximum.".into());
        }
        let profession = player.profession.unwrap_or_else(|| "unemployed".into());
        let profile = CharacterProfile {
            scenario: player.scenario.unwrap_or_else(|| "evacuee".into()),
            title: profession.clone(),
            profession,
            female: !player.male.unwrap_or(true),
            age: player.base_age.unwrap_or(25),
            cash: player.cash.unwrap_or(0),
            start_day: u16::try_from(turn / 86400)?,
            location: "sloc_shelter".into(),
            stats,
            traits: player.traits,
            skills,
            items,
            known_books: player
                .items_identified
                .into_iter()
                .filter(|id| data.item_definition(id).is_some_and(|it| it.kind == "BOOK"))
                .collect(),
            points: Points {
                stats: 0,
                traits: 0,
                skills: 0,
            },
        };
        let stored = player.stored_calories.unwrap_or(17500);
        ensure!(
            stored > 0 && player.thirst < 1200 && (-200..=250).contains(&player.stim),
            "fatal BN needs"
        );
        let stomach = player
            .stomach
            .get("calories")
            .map(|v| serde_json::from_value::<i32>(v.clone()))
            .transpose()?
            .unwrap_or(0);
        ensure!(
            (0..=1_000_000).contains(&stomach),
            "invalid stomach calories"
        );
        if stored > 17500
            || player.fatigue < 0
            || player.thirst < -100
            || !(0..=8640).contains(&player.sleep_deprivation)
        {
            warnings.insert("Survival needs limited to CRT ranges.".into());
        }
        Ok(Self {
            version,
            wave: Some(super::rules::Wave::CURRENT),
            caged_animals: native_world.then_some(cages),
            native_pet_leashes: native_world,
            native_pet_bags: native_world,
            native_pet_armor: native_world,
            native_pet_feeding: native_world,
            native_pet_play: native_world,
            native_pet_training: native_world,
            native_mount_fear: native_world,
            native_mount_stairs: native_world,
            native_pet_stash_activity: native_world,
            native_mounted_combat: native_world,
            native_pet_push: native_world,
            native_companions: native_world,
            native_companion_actions: native_world,
            native_robot_controls: native_world,
            native_robot_items: native_world,
            monster_guns: native_world,
            robot_pulses: native_world,
            death_effects: native_world,
            death_blasts: native_world,
            pet_stash_activity: None,
            animal_work: None,
            native_inventory: true,
            native_records: false,
            native_provision: false,
            base_height: Some(player.base_height.unwrap_or(175)),
            base_speed: player
                .speed
                .filter(|&speed| u32::from(speed) != crate::MOVES_PER_TURN),
            nearby: None,
            wiring: None,
            floors: None,
            actors,
            missions,
            native_lesson: None,
            spell_study: None,
            pet_play_activity: None,
            turn,
            name: player.name,
            position: player.abs_pos,
            profile,
            styles,
            selected_style,
            progress,
            health,
            pain: player.pain,
            radiation: Some(player.radiation),
            stamina,
            stored_kcal: stored.min(17500),
            stomach_kcal: stomach,
            thirst: player.thirst.max(-100),
            fatigue: player.fatigue.max(0),
            sleep_deprivation: player.sleep_deprivation.clamp(0, 8640),
            stimulant: player.stim,
            warnings,
        })
    }

    pub fn includes_robot_pulses(&self) -> bool {
        self.robot_pulses
    }

    pub fn includes_death_blasts(&self) -> bool {
        self.death_blasts
    }

    pub fn includes_death_effects(&self) -> bool {
        self.death_effects
    }

    pub fn includes_monster_guns(&self) -> bool {
        self.monster_guns
    }

    pub fn includes_native_robot_items(&self) -> bool {
        self.native_robot_items
    }

    pub fn includes_native_robot_controls(&self) -> bool {
        self.native_robot_controls
    }

    pub fn includes_native_companion_actions(&self) -> bool {
        self.native_companion_actions
    }
    pub fn includes_native_companions(&self) -> bool {
        self.native_companions
    }

    pub fn includes_native_pet_push(&self) -> bool {
        self.native_pet_push
    }

    pub fn includes_native_mounted_combat(&self) -> bool {
        self.native_mounted_combat
    }

    pub fn includes_native_pet_stash_activity(&self) -> bool {
        self.native_pet_stash_activity
    }

    pub fn includes_native_mount_stairs(&self) -> bool {
        self.native_mount_stairs
    }

    pub fn includes_native_mount_fear(&self) -> bool {
        self.native_mount_fear
    }

    pub fn includes_native_pet_training(&self) -> bool {
        self.native_pet_training
    }

    pub fn includes_native_pet_play(&self) -> bool {
        self.native_pet_play
    }

    pub fn includes_native_pet_feeding(&self) -> bool {
        self.native_pet_feeding
    }

    pub fn includes_native_pet_armor(&self) -> bool {
        self.native_pet_armor
    }

    pub fn includes_native_pet_bags(&self) -> bool {
        self.native_pet_bags
    }

    pub fn includes_native_pet_leashes(&self) -> bool {
        self.native_pet_leashes
    }

    /// BN stores unmutated height in centimeters. Older CRT imports omitted it.
    pub fn base_height(&self) -> Option<u16> {
        self.base_height
    }

    /// A nonstandard base speed is the only extra state needed by a new import.
    pub fn base_speed(&self) -> Option<u16> {
        self.base_speed
    }

    /// A normalized import in a CRT checkpoint has not passed through the
    /// original BN parser. Recheck its ranges before using it as a new start.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.base_height.map_or(true, |n| (1..=500).contains(&n)),
            "invalid BN base height"
        );
        ensure!(
            self.base_speed.map_or(true, |speed| speed != 0
                && u32::from(speed) != crate::MOVES_PER_TURN),
            "invalid BN base speed"
        );
        fn text(value: &str) -> bool {
            !value.trim().is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
        }
        fn gear(
            items: &[StartingItem],
            remaining: &mut usize,
            depth: u8,
            save: &BnSave,
        ) -> Result<()> {
            let native = save.includes_actors();
            let inventory = save.native_inventory;
            for item in items {
                *remaining = remaining.checked_sub(1).context("too many BN items")?;
                ensure!(
                    depth < 24
                        && item.count == 1
                        && item
                            .relic_turn
                            .map_or(true, |last| save.native_companion_actions
                                && item.container.is_none()
                                && item.charges.is_some()
                                && last <= u64::from(save.turn))
                        && item.mission_uid.map_or(true, |uid| native && uid > 0)
                        && item.gas_mask.map_or(true, |mask| inventory
                            && item.container.is_none()
                            && item.charges.is_some()
                            && mask.valid())
                        && item
                            .water_poison
                            .map_or(true, |n| native && inventory && item.valid_water_poison(n))
                        && item
                            .rot_seconds
                            .map_or(true, |n| inventory && (1..=i32::MAX as u32).contains(&n))
                        && item
                            .damage
                            .map_or(true, |n| native && n > 0 && item.container.is_none())
                        && item.robot.as_ref().map_or(true, |r| save.native_robot_items
                            && depth == 0
                            && r.valid()
                            && item.damage.is_none()
                            && item.container.is_none()
                            && item.contents.is_empty())
                        && item.alterations.map_or(true, |a| inventory
                            && !a.reinforced
                            && (a.fitted || a.size.is_some())
                            && item.container.is_none())
                        && (item.shield_side.is_none()
                            || (native
                                && depth == 0
                                && item.flags.is_empty()
                                && item.container.is_none()))
                        && text(&item.id)
                        && item
                            .ammo
                            .iter()
                            .chain(&item.container)
                            .chain(&item.magazine)
                            .chain(&item.fire_mode)
                            .all(|id| text(id))
                        && (item.magazine.is_none() || item.container.is_none())
                        && (item.ammo.is_none() || item.charges.is_some_and(|n| n > 0))
                        && item.flags.iter().all(|id| matches!(
                            id.as_str(),
                            "auto_wield" | "no_auto_equip"
                        ) || (native
                            && (id == "bn_sealed" || inventory && id == "bn_opened")
                            && item.container.is_some())),
                    "invalid imported BN equipment"
                );
                gear(&item.gun_mods, remaining, depth + 1, save)?;
                gear(&item.contents, remaining, depth + 1, save)?;
            }
            Ok(())
        }
        let p = &self.profile;
        let stats = &p.stats;
        ensure!(
            (29..=30).contains(&self.version)
                && text(&self.name)
                && self.styles.iter().all(|id| text(id) && id != "style_none")
                && self
                    .selected_style
                    .as_ref()
                    .map_or(true, |id| self.styles.contains(id))
                && u32::from(p.start_day) == self.turn / 86400
                && p.location == "sloc_shelter"
                && p.title == p.profession
                && text(&p.profession)
                && text(&p.scenario)
                && p.traits.iter().chain(&p.known_books).all(|id| text(id))
                && p.skills
                    .iter()
                    .all(|(id, n)| text(id) && (1..=10).contains(n))
                && [
                    stats.strength,
                    stats.dexterity,
                    stats.intelligence,
                    stats.perception
                ]
                .iter()
                .all(|n| (1..=20).contains(n))
                && self
                    .warnings
                    .iter()
                    .all(|s| !s.chars().any(char::is_control)),
            "invalid imported BN profile"
        );
        for part in BodyPart::MAIN {
            let (hp, max) = self.health[part.main_index()];
            ensure!(
                max > 0 && hp <= max && (!part.is_vital() || hp > 0),
                "invalid imported BN health"
            );
        }
        ensure!(
            (1..=17500).contains(&self.stored_kcal)
                && (0..=1_000_000).contains(&self.stomach_kcal)
                && (-100..1200).contains(&self.thirst)
                && (0..=1_000_000).contains(&self.fatigue)
                && (0..=8640).contains(&self.sleep_deprivation)
                && (-200..=250).contains(&self.stimulant),
            "invalid imported BN needs"
        );
        if let Some(actors) = &self.actors {
            actors.validate(self)?;
        }
        ensure!(
            !self.native_provision || self.native_records,
            "invalid BN mission provision rules"
        );
        ensure!(
            !self.native_records
                || (self.has_world() && self.native_inventory && self.includes_floors()),
            "invalid BN item records"
        );
        self.validate_floor_set()?;
        self.validate_wiring()?;
        if let Some(journal) = &self.missions {
            journal.validate(self)?;
        }
        if let Some(lesson) = &self.native_lesson {
            lesson.validate(self)?;
        }
        if let Some(study) = &self.spell_study {
            study.validate(self)?;
        }
        let mut remaining = nearby::MAX_ITEMS;
        for area in self.native_areas() {
            if self.includes_actors() {
                for count in area.stock_counts() {
                    remaining = remaining
                        .checked_sub(usize::from(count))
                        .context("too many BN items")?;
                }
            }
            for stack in area.carried_stacks() {
                gear(stack, &mut remaining, 0, self)?;
            }
            for vehicle in &area.fleet {
                for spool in vehicle.cable_items() {
                    gear(std::slice::from_ref(spool), &mut remaining, 0, self)?;
                }
                gear(&vehicle.cargo, &mut remaining, 0, self)?;
            }
            for (_, items) in &area.ground {
                gear(items, &mut remaining, 0, self)?;
            }
        }
        if let Some(progress) = &self.progress {
            progress.validate(self)?;
        }
        let mut profile_budget = 4096;
        self.validate_cages()?;
        ensure!(
            !self.native_pet_play || self.native_pet_feeding,
            "invalid BN pet play revision"
        );
        ensure!(
            (!self.native_pet_training || self.native_pet_play)
                && self
                    .native_monster_records()
                    .all(|m| m.valid_training(self.native_pet_training)),
            "invalid BN pet training revision"
        );
        ensure!(
            !self.native_mount_fear || self.native_pet_training,
            "invalid BN mount fear revision"
        );
        ensure!(
            !self.native_mount_stairs || self.native_mount_fear,
            "invalid BN mounted stair revision"
        );
        ensure!(
            !self.native_pet_stash_activity || self.native_mount_stairs,
            "invalid BN pet stash revision"
        );
        ensure!(
            !self.native_mounted_combat || self.native_pet_stash_activity,
            "invalid BN mounted combat revision"
        );
        ensure!(
            if self.native_pet_push {
                self.native_mounted_combat
            } else {
                self.native_monster_records().all(|m| m.move_debt == 0)
            },
            "invalid BN pet push revision"
        );
        ensure!(
            !self.native_robot_items || self.native_robot_controls,
            "invalid BN robot item revision"
        );
        ensure!(
            self.wave.is_none() || self.nearby.is_none() || self.death_blasts,
            "invalid BN wave revision"
        );
        ensure!(
            self.has_known_fields(),
            "BN fields need the rules of wave 1"
        );
        ensure!(
            if self.death_blasts {
                self.death_effects
            } else {
                self.native_monster_records().all(|m| m.burning.is_none())
            },
            "invalid BN death blast revision"
        );
        ensure!(
            !self.death_effects || self.robot_pulses,
            "invalid BN death rules"
        );
        ensure!(
            if self.robot_pulses {
                self.monster_guns
            } else {
                self.native_monster_records()
                    .all(|m| m.temporary_friendship.is_none())
            },
            "invalid BN robot pulse revision"
        );
        ensure!(
            if self.monster_guns {
                self.native_robot_items
            } else {
                self.native_monster_records()
                    .all(|m| m.guns.is_empty() && (m.move_debt == 0 || m.mood.friendly))
            },
            "invalid BN monster gun revision"
        );
        ensure!(
            (!self.native_robot_controls || self.native_companion_actions)
                && self
                    .native_monster_records()
                    .all(|m| m
                        .valid_robot_controls(self.native_robot_controls, self.native_robot_items)),
            "invalid BN robot control revision"
        );
        ensure!(
            (!self.native_companion_actions || self.native_companions)
                && (self.native_companion_actions || !self.has_sap())
                && self
                    .native_monster_records()
                    .all(|m| m.valid_projectiles(self.native_companion_actions)),
            "invalid BN companion action revision"
        );
        ensure!(
            !self.native_companions || self.native_pet_push,
            "invalid BN companion revision"
        );
        ensure!(
            self.native_monster_records().all(|m| {
                if self.native_companions {
                    m.mount_anger.len() <= 4096
                        && !m.mount_anger.contains_key("player")
                        && m.dairy
                            .map_or(true, |u| (-1..=i64::from(self.turn)).contains(&u.last))
                } else {
                    m.dairy.is_none()
                        && m.sheared.is_none()
                        && m.battery_index.is_none()
                        && m.mech_mode.is_none()
                        && m.mount_anger.is_empty()
                }
            }),
            "invalid BN companion state"
        );
        if let Some(activity) = &self.animal_work {
            self.validate_native_work(activity)?;
        }
        if let Some(activity) = &self.pet_stash_activity {
            self.validate_native_stash(activity)?;
        }
        if let Some(activity) = self.pet_play_activity {
            self.validate_native_play(activity)?;
        }
        ensure!(
            if self.native_pet_leashes {
                self.includes_native_cages()
            } else {
                !self
                    .native_monster_records()
                    .any(monsters::NativeMonster::has_leash_record)
            },
            "invalid BN pet leash revision"
        );
        ensure!(
            (!self.native_pet_bags || self.native_pet_leashes)
                && self
                    .native_monster_records()
                    .all(|state| state.valid_bag_layout(self.native_pet_bags)),
            "invalid BN pet bag revision or equipment layout"
        );
        ensure!(
            if self.native_pet_armor {
                self.native_pet_bags
                    && self
                        .native_monster_records()
                        .all(|s| s.armor_index.is_none() || s.has_armor)
            } else {
                self.native_monster_records().all(|s| !s.has_armor)
            },
            "invalid BN pet armor revision or equipment slot"
        );
        ensure!(
            (!self.native_pet_feeding || self.native_pet_armor)
                && self
                    .native_monster_records()
                    .all(|s| s.valid_bond(self.native_pet_feeding)),
            "invalid BN pet feeding revision or bond"
        );
        for entry in self.caged_animals.iter().flatten() {
            gear(&entry.cat.state.items, &mut profile_budget, 0, self)?;
        }
        gear(&p.items, &mut profile_budget, 0, self)
    }
    pub fn has_bottled_poison(&self) -> bool {
        let tainted =
            |items: &[StartingItem]| items.iter().any(StartingItem::contains_poisoned_water);
        tainted(&self.profile.items)
            || self
                .caged_animals
                .iter()
                .flatten()
                .any(|entry| tainted(&entry.cat.state.items))
            || self.native_areas().any(|area| {
                area.carried_stacks().any(tainted)
                    || area.fleet.iter().any(|v| tainted(&v.cargo))
                    || area.ground.iter().any(|(_, items)| tainted(items))
            })
    }

    /// Older campaigns had no way to activate or resume a partially spent mask.
    pub fn has_gas_mask_state(&self) -> bool {
        fn contains_mask(items: &[StartingItem]) -> bool {
            items.iter().any(|item| {
                item.gas_mask.is_some()
                    || contains_mask(&item.contents)
                    || contains_mask(&item.gun_mods)
            })
        }
        contains_mask(&self.profile.items)
            || self
                .caged_animals
                .iter()
                .flatten()
                .any(|entry| contains_mask(&entry.cat.state.items))
            || self.native_areas().any(|area| {
                area.carried_stacks().any(contains_mask)
                    || area.fleet.iter().any(|v| contains_mask(&v.cargo))
                    || area.ground.iter().any(|(_, items)| contains_mask(items))
            })
    }

    pub fn includes_native_inventory(&self) -> bool {
        self.native_inventory
    }
    /// Older CRT imports lack both the initial dose and map readings.
    pub fn radiation(&self) -> Option<u16> {
        self.radiation
    }
    pub fn version(&self) -> u8 {
        self.version
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn profile(&self) -> &CharacterProfile {
        &self.profile
    }
    pub fn martial_styles(&self) -> impl Iterator<Item = &str> {
        self.styles.iter().map(String::as_str)
    }
    pub fn selected_style(&self) -> Option<&str> {
        self.selected_style.as_deref()
    }
    pub fn calendar(&self) -> Calendar {
        Calendar::from_bn_turn(self.turn)
    }
    pub fn position(&self) -> Option<[i32; 3]> {
        self.position
    }
    pub fn warnings(&self) -> &BTreeSet<String> {
        &self.warnings
    }
}

impl World<'_> {
    /// Import into an unused CRT map. Validate against the actual recipient
    /// catalog, and commit the character and inventory together.
    pub fn import_bn_save(&mut self, save: &BnSave) -> Result<StartingEquipment> {
        self.import_bn_with_implants(save, &[])
    }

    /// Only the explicitly requested CRT kit can add extra modules. Validate
    /// imported power and slots against the original set first.
    pub fn import_bn_with_implants(
        &mut self,
        save: &BnSave,
        extras: &[&str],
    ) -> Result<StartingEquipment> {
        ensure!(
            self.elapsed_moves == 0
                && self.visited_zones().count() == 1
                && self.needs.is_none()
                && self.injuries.is_none(),
            "BN import needs a fresh world"
        );
        save.validate()?;
        let mut next = self.clone();
        next.adopt_wave(save)?;
        next.base_speed = save.base_speed;
        if save.includes_native_pet_feeding() {
            next.native_avatar_id = save.avatar_id();
            next.native_pet_activity = save.pet_play_activity;
        }
        next.items.native_inventory = save.native_inventory;
        next.items.exact_wrecks = save.death_effects;
        for state in save.native_monster_records() {
            state.validate_rope(next.map.catalog())?;
            state.validate_bag(next.map.catalog())?;
            if save.includes_native_pet_armor() {
                state.validate_armor(next.map.catalog())?;
            }
        }
        next.prepare_profile_cages(save)?;
        let equipment = if save.pet_stash_activity.is_some() || save.animal_work.is_some() {
            let mut ids = Vec::with_capacity(save.profile.items.len());
            let equipment = next.equip_indexed_profile(&save.profile, |id| ids.push(id))?;
            if let Some(stash) = &save.pet_stash_activity {
                next.bind_native_stash(stash, &ids)?;
            }
            if let Some(job) = &save.animal_work {
                next.bind_native_work(job, &ids)?;
            }
            equipment
        } else {
            next.equip_profile(&save.profile)?
        };
        next.enable_needs()?;
        if let Some(actors) = &save.actors {
            actors.apply(&mut next, save)?;
        }
        let survivor = next.survivor.as_mut().expect("equipped");
        survivor.stamina = save.stamina;
        survivor.validate(next.map.catalog())?;
        let injuries = next.injuries.as_mut().expect("equipped");
        injuries.import_health(save.health, save.pain);
        next.hp = injuries.restore_health(survivor.strength, next.map.catalog().injury_rules())?;
        let needs = next.needs.as_mut().expect("enabled");
        needs.stored_kcal = save.stored_kcal;
        needs.stomach_kcal = save.stomach_kcal;
        needs.hunger = (needs.healthy_kcal - needs.stored_kcal - needs.stomach_kcal).max(0);
        needs.thirst = save.thirst;
        needs.fatigue = save.fatigue;
        needs.sleep_deprivation = save.sleep_deprivation;
        needs.stimulant = save.stimulant;
        needs.validate_patient(
            next.hp,
            save.includes_disease_progression(),
            save.includes_parasites(),
            0,
        )?;
        if let Some(abilities) = &save.progress {
            abilities.apply(save, &mut next, extras)?;
        }
        *self = next;
        Ok(equipment)
    }
}
