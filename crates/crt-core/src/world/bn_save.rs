//! Import one living survivor from the UTF-8 save written by game::serialize.
//! The optional nearby importer reads a separate set of local world files.
mod actors;
mod addictions;
mod cages;
pub(super) use cages::{CarrierPlace, PendingCage, PendingCarrier};
mod climate;
pub(super) mod effects;
mod evolution;
pub(super) use evolution::NativeEvolution;
pub(super) use options::NativeOptions;
mod item_state;
mod items;
pub(super) use items::IN_HAND;
use items::{children, count, read_shield_side, Inventory};
mod lua_state;
pub(super) use lua_state::LuaState;
pub(super) mod modifiers;
pub(super) use actors::BODY;

/// The calorie limit of the inborn and gained mutations of an import.
fn trait_limit(
    data: &Catalog,
    traits: &std::collections::BTreeSet<String>,
    progress: Option<&progress::Progress>,
) -> i32 {
    super::sleep::capacity(
        traits
            .iter()
            .map(String::as_str)
            .chain(progress.into_iter().flat_map(|p| p.mutation_ids()))
            .filter_map(|id| data.mutation(id))
            .map(|m| m.traits.values.kcal_scale),
    )
}

/// Seconds left of the cough that halves the recovery in sleep.
fn coughing(effects: &Value) -> Result<Option<u64>> {
    let mut left = None;
    actors::read_effects(effects, true, |id, _, seconds, _, _| {
        if id == "recently_coughed" && seconds > 0 {
            left = Some(u64::from(seconds).min(super::sleep::COUGH_LONGEST));
        }
        Ok(())
    })?;
    Ok(left)
}

/// BN rolls again 30 minutes after the last try. Elapsed seconds start at 0.
fn next_try(turn: u32, last: Option<i64>) -> Option<u64> {
    let since = i64::from(turn).saturating_sub(last.unwrap_or(0));
    (0..1800).contains(&since).then_some((1800 - since) as u64)
}
pub(super) mod monsters;
mod nearby;
use nearby::{check_values, Budget};
pub(super) use nearby::{choose_spawn, Absent, Boarding, Journal, MAX_AREAS, MAX_NEW_OBJECTS};
pub use nearby::{ImportLimit, LimitExceeded};
pub use nearby::{LiftFloor, NativeLesson, NativeSpellPractice, NativeSpellStudy, NativeStairPush};
pub(super) use nearby::{Unsaved, UnsavedState};
mod options;
pub(in crate::world) mod progress;
pub(super) mod underwater;
mod version;
mod vitamins;
use super::{loot_zones::LootZones, Ability, World};
use crate::Side;
use crate::{
    character::{Attributes, CharacterProfile, Points, StartingEquipment, StartingItem},
    BodyPart, Calendar, Catalog,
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
    /// BN `calendar_start`. Imports before 0.209.0 did not keep it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cataclysm: Option<i64>,
    /// The initial setting belongs to the imported world. Earlier CRT imports omitted it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    safe_mode: bool,
    /// BN `manual_combat_mode`: the player chooses each technique. Imports before
    /// 0.220.0 did not keep it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    manual_combat: bool,
    /// BN's counters and times. Imports before their wave have none.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    statistics: Option<super::statistics::Statistics>,
    #[serde(default, skip_serializing_if = "LootZones::is_empty")]
    loot_zones: LootZones,
    /// The records of `artifacts.gsav`. A game that resumes adds these item
    /// types to its catalog with `Catalog::add_artifacts`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    artifacts: Vec<Value>,
    /// The squares, notes and traps that the survivor remembered.
    #[serde(default, skip_serializing_if = "nearby::Memory::is_empty")]
    memory: nearby::Memory,
    #[serde(default, skip_serializing_if = "super::vitamins::Vitamins::is_empty")]
    vitamins: super::vitamins::Vitamins,
    /// Who goes back to an upper deck of a vehicle in the new game.
    #[serde(skip)]
    pub(super) waiting: Vec<super::vehicles::Waiting>,
    turn: u32,
    name: String,
    position: Option<[i32; 3]>,
    profile: CharacterProfile,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    styles: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selected_style: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    keep_hands_free: bool,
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
    /// The calorie limit of the traits, where it is not 17,500.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kcal_limit: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_try: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cough_until: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nearby: Option<nearby::Nearby>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wiring: Option<super::settlement::Wiring>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fluids: Option<super::settlement::NativeFluids>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    floors: Option<Vec<nearby::Nearby>>,
    /// The overmap terrain of the imported world, for the ground that BN never saved.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    atlas: Option<Box<nearby::Atlas>>,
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
    craft: Option<nearby::NativeCraft>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    carried_animals: Vec<cages::Carried>,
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
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    item_task: Option<nearby::ItemTask>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    body_task: Option<nearby::BodyTask>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    multi_task: Option<nearby::MultiTask>,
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
    /// Saved values of the Lua mods and variables of the character.
    #[serde(default, skip_serializing_if = "LuaState::is_empty")]
    lua_state: LuaState,
    /// The body parts of a survivor who is not at the normal values.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    climate: Option<climate::Parts>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    addictions: Vec<super::addiction::AddictionEntry>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    stat_growth: Option<crate::character::StatGrowth>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    underwater: Option<underwater::Underwater>,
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
    // Wider than an ability, so that a value out of range is refused by name.
    str_max: i64,
    dex_max: i64,
    int_max: i64,
    per_max: i64,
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
    last_sleep_check: Option<i64>,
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
    #[serde(default)]
    consumption_history: Value,
    focus_pool: Option<i32>,
    #[serde(default)]
    martial_arts_data: MartialArts,
    ma_styles: Option<BTreeSet<String>>,
    #[serde(default)]
    keep_hands_free: bool,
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
    damage_bandaged: Option<i64>,
    damage_disinfected: Option<i64>,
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
        let (save, _) = Self::parse_source(text, data, false)?;
        save.validate()?;
        Ok(save)
    }

    /// World imports validate in load_world, once the native inventory,
    /// cages and actor records can be checked against the loaded areas.
    /// Returns the already-migrated JSON root when `native_world` is true so
    /// `load_world` never re-parses the full save body.
    fn parse_source(
        text: &str,
        data: &Catalog,
        native_world: bool,
    ) -> Result<(Self, Option<Value>)> {
        if text.len() > LIMIT {
            return Err(Budget::new(ImportLimit::SaveBytes).exceeded().into());
        }
        let (header, body) = text
            .trim_start_matches('\u{feff}')
            .split_once('\n')
            .context("missing BN save header")?;
        let version = version::header(header, "save")?;
        // Bound the memory of decoding before serde sees the text.
        check_values(body.as_bytes())?;
        let mut root: Value = serde_json::from_str(body)?;
        ensure!(root.is_object(), "BN save body must be a JSON object");
        version::save(&mut root, version)?;
        let turn: u32 = if native_world {
            Deserialize::deserialize(&root["turn"])
        } else {
            serde_json::from_value(root["turn"].take())
        }
        .context("invalid BN turn")?;
        let missions = Some(Journal::read(&root, turn)?);
        // A world import reads them in load_world, once the map is known.
        let omitted = if native_world {
            BTreeSet::new()
        } else {
            nearby::omitted(&root["player"], data)
        };
        // BN spawns this gun only while mounted. Reconstruct it from
        // the mech, never as a second, detachable inventory item.
        let mech_weapon = root["player"]["mounted_creature"]
            .as_u64()
            .and_then(|id| root["active_monsters"].get(usize::try_from(id).ok()?))
            .and_then(|m| data.monster_definition(m["typeid"].as_str()?))
            .filter(|d| d.rideable_mech())
            .and_then(|d| d.mech_weapon.as_deref());
        let avatar = root["player"]["id"].as_i64();
        let climate = climate::read(&root["player"])?;
        let addictions = addictions::read(&root["player"]["addictions"])?;
        let raw_stat_growth = {
            let p = &root["player"];
            let u = |k: &str| -> Result<u16> {
                match p.get(k).and_then(Value::as_i64) {
                    Some(n) => u16::try_from(n.unsigned_abs())
                        .with_context(|| format!("invalid BN {k} {n}")),
                    None => Ok(0),
                }
            };
            let str_upgrade = u("str_upgrade")?;
            let dex_upgrade = u("dex_upgrade")?;
            let int_upgrade = u("int_upgrade")?;
            let per_upgrade = u("per_upgrade")?;
            let spent = u32::from(str_upgrade)
                + u32::from(dex_upgrade)
                + u32::from(int_upgrade)
                + u32::from(per_upgrade);
            let mut kill_xp = 0_u64;
            if let Some(kt) = root.get("kill_tracker") {
                if let Some(kills) = kt.get("kills").and_then(Value::as_object) {
                    for (id, count) in kills {
                        let count = count.as_i64().unwrap_or(0).max(0) as u64;
                        let gain = data.monster_definition(id).map_or(0_i64, |m| {
                            (i64::from(m.difficulty) + i64::from(m.difficulty_base)).max(0)
                        });
                        kill_xp = kill_xp.saturating_add((gain as u64).saturating_mul(count));
                    }
                }
                if let Some(npcs) = kt.get("npc_kills").and_then(Value::as_array) {
                    kill_xp = kill_xp.saturating_add((npcs.len() as u64).saturating_mul(10));
                }
            }
            let has_stk = root
                .get("mods")
                .and_then(Value::as_array)
                .is_some_and(|mods| {
                    mods.iter()
                        .any(|v| v.as_str() == Some("stats_through_kills"))
                })
                || root
                    .get("options")
                    .and_then(|o| o.get("STATS_THROUGH_KILLS"))
                    .and_then(Value::as_bool)
                    == Some(true);
            (spent > 0 || (has_stk && kill_xp > 0)).then_some(crate::character::StatGrowth {
                enabled: true,
                kill_xp,
                xp_coeff: 0,
                str_upgrade,
                dex_upgrade,
                int_upgrade,
                per_upgrade,
            })
        };
        let raw_vitamins = vitamins::read(&root["player"])?;
        let raw_underwater = root["player"]
            .get("underwater")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let raw_oxygen = root["player"]
            .get("oxygen")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let mut player: Player = if native_world {
            Player::deserialize(&root["player"])
        } else {
            serde_json::from_value(root["player"].take())
        }
        .context("invalid BN player")?;
        ensure!(
            !player.name.trim().is_empty()
                && player.name.len() <= 256
                && !player.name.chars().any(char::is_control),
            "invalid BN player name"
        );
        let ability =
            |ability, value| super::survivor::check_ability(ability, value, &super::STATS);
        let stats = Attributes {
            strength: ability(Ability::Strength, player.str_max)?,
            dexterity: ability(Ability::Dexterity, player.dex_max)?,
            intelligence: ability(Ability::Intelligence, player.int_max)?,
            perception: ability(Ability::Perception, player.per_max)?,
        };
        let underwater = underwater::read_for(raw_underwater, raw_oxygen, stats.strength);
        let mut warnings = BTreeSet::from([
            "Only the survivor is transferred. Map, NPCs, quests and world history start fresh."
                .to_owned(),
        ]);
        warnings.extend(omitted);
        let wave = super::rules::Wave::CURRENT;
        let lua_state = if wave.reaches(super::gates::B_LUA_STATE) {
            LuaState::read_variables(player.progress.values())?
        } else {
            LuaState::default()
        };
        // Also for an import of the character alone: the deeds are his.
        let statistics = wave
            .reaches(super::gates::MISC_STATISTICS_EVENTS)
            .then(|| super::statistics::read_bn(&root, turn, avatar, &mut warnings));
        let climate = climate.filter(|_| wave.reaches(super::gates::B_BODY_CLIMATE));
        let addictions = if wave.reaches(super::gates::SM_ADDICTION) {
            addictions
        } else {
            Vec::new()
        };
        let vitamins = if wave.reaches(super::gates::SM_VITAMINS) {
            raw_vitamins
        } else {
            Default::default()
        };
        let stat_growth = raw_stat_growth.filter(|_| wave.reaches(super::gates::SM_STAT_GROWTH));
        if climate.as_ref().is_some_and(|c| c.limited) {
            warnings.insert("Body temperature was limited to the CRT range.".into());
        }
        let underwater = underwater.filter(|_| wave.reaches(super::gates::SM_DIVING));
        let progress = Some(progress::Progress::read(
            &mut player,
            data,
            wave,
            &mut warnings,
        )?);
        let actors = Some(actors::Actors::read(
            &player,
            turn,
            data,
            native_world,
            &mut warnings,
        )?);
        // BN still reads legacy top-level styles ahead of martial_arts_data.
        let (mut styles, selected, keep_hands_free) = match player.ma_styles {
            Some(styles) => (styles, player.style_selected, player.keep_hands_free),
            None => {
                let arts = player.martial_arts_data;
                (arts.ma_styles, arts.style_selected, arts.keep_hands_free)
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
            carriers_enabled: native_world && wave.reaches(super::gates::ANIMAL_CARRIER_IMPORT),
            keep_resident_gear: native_world && wave.reaches(super::gates::NPC_STARTING_GEAR),
            vehicle_contents_enabled: native_world
                && wave.reaches(super::gates::B_VEHICLE_CONTENTS),
            flight_enabled: native_world && wave.reaches(super::gates::V_FLIGHT),
            active_tools_enabled: native_world && wave.reaches(super::gates::B_ACTIVE_TOOLS),
            emitters_enabled: native_world && wave.reaches(super::gates::ITEMS_RUNNING_EFFECTS),
            suits_enabled: native_world && wave.reaches(super::gates::ITEMS_POWER_ARMOR),
            rebreathers_run: native_world && wave.reaches(super::gates::SM_REBREATHER),
            tailoring_enabled: native_world && wave.reaches(super::gates::ITEMS_CLOTHING_MODS),
            import_state: native_world && wave.reaches(super::gates::ITEMS_IMPORT_STATE),
            runs_enabled: false,
            bags_enabled: false,
            ownership: native_world && wave.reaches(super::gates::ITEMS_OWNERSHIP),
            traps_enabled: false,
            cataclysm: root["calendar_start"].as_i64().unwrap_or(0),
            data,
            warnings: &mut warnings,
            items: Budget::new(ImportLimit::CarriedItems),
            read: Budget::new(ImportLimit::ReadRecords),
            state_bytes: items::MAX_STATE_BYTES,
            parts: Inventory::part_room(),
            owner: wave
                .reaches(super::gates::UI_LOOT_SORTING)
                .then_some(player.name.as_str()),
            shooting: wave.reaches(super::gates::NPC_COMBAT_SHOOTING),
            carrier_scope: None,
            carrier_path: Vec::new(),
            carried: Vec::new(),
        };
        let mut items = vec![];
        let mut cages = Vec::new();
        for row in &player.worn {
            let mut item = inventory.profile_item(row, None, items.len(), &mut cages)?;
            read_shield_side(row, data, &mut item)?;
            items.push(item);
        }
        if let Some(weapon) = player
            .weapon
            .filter(|w| w["typeid"] != "null" && !mech_weapon.is_some_and(|id| w["typeid"] == id))
        {
            items.push(inventory.profile_item(&weapon, Some(IN_HAND), items.len(), &mut cages)?);
        }
        for row in &player.inv {
            items.push(inventory.profile_item(
                row,
                Some("no_auto_equip"),
                items.len(),
                &mut cages,
            )?);
        }
        let carried_animals = inventory.carried;
        place_splints(&mut items, data, &health, &player.effects);
        if items::any_corpse(&items) {
            warnings.insert("A carried corpse stays an object and does not rise.".into());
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
        let limit = trait_limit(data, &profile.traits, progress.as_ref());
        let cough_until = coughing(&player.effects)?;
        if stored > limit
            || player.fatigue < 0
            || player.thirst < -100
            || !(0..=8640).contains(&player.sleep_deprivation)
        {
            warnings.insert("Survival needs limited to CRT ranges.".into());
        }
        let save = Self {
            artifacts: if wave.reaches(super::gates::ITEMS_RELIC_ACTIVE) {
                data.artifact_records().to_vec()
            } else {
                Vec::new()
            },
            version,
            wave: Some(wave),
            cataclysm: Some(root["calendar_start"].as_i64().unwrap_or(0)),
            // BN's ON (1) and STOP (2) both check threats before the next step.
            // `game::unserialize` turns OFF (0) on when the option SAFEMODE is
            // on, as it is by default. A world has no copy of that option.
            safe_mode: native_world && matches!(root["run_mode"].as_i64(), Some(0..=2)),
            manual_combat: root["manual_combat_mode"].as_bool().unwrap_or(false),
            statistics,
            loot_zones: LootZones::default(),
            memory: nearby::Memory::default(),
            atlas: None,
            vitamins,
            caged_animals: native_world.then_some(cages),
            carried_animals,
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
            item_task: None,
            body_task: None,
            multi_task: None,
            native_inventory: true,
            waiting: Vec::new(),
            native_records: false,
            native_provision: false,
            base_height: Some(player.base_height.unwrap_or(175)),
            base_speed: player
                .speed
                .filter(|&speed| u32::from(speed) != crate::MOVES_PER_TURN),
            lua_state,
            climate: climate.map(|c| c.parts),
            addictions,
            stat_growth,
            underwater,
            nearby: None,
            wiring: None,
            fluids: None,
            floors: None,
            actors,
            missions,
            native_lesson: None,
            spell_study: None,
            craft: None,
            pet_play_activity: None,
            turn,
            name: player.name,
            position: player.abs_pos,
            profile,
            styles,
            selected_style,
            keep_hands_free,
            progress,
            health,
            pain: player.pain,
            radiation: Some(player.radiation),
            stamina,
            stored_kcal: stored.min(limit),
            kcal_limit: (limit != super::needs::CAPACITY).then_some(limit),
            next_try: next_try(turn, player.last_sleep_check),
            cough_until,
            stomach_kcal: stomach,
            thirst: player.thirst.max(-100),
            fatigue: player.fatigue.max(0),
            sleep_deprivation: player.sleep_deprivation.clamp(0, 8640),
            stimulant: player.stim,
            warnings,
        };
        Ok((save, native_world.then_some(root)))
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
        self.lua_state
            .validate(self.in_wave(super::gates::B_LUA_STATE))?;
        ensure!(
            self.artifacts.is_empty()
                || (self.in_wave(super::gates::ITEMS_RELIC_ACTIVE)
                    && self.artifacts.len() <= crate::catalog::ARTIFACT_LIMIT),
            "invalid BN artifacts"
        );
        if let Some(statistics) = &self.statistics {
            statistics.check()?;
        }
        ensure!(
            self.climate
                .as_ref()
                .map_or(true, |parts| self.in_wave(super::gates::B_BODY_CLIMATE)
                    && parts
                        .iter()
                        .zip(super::ThermalPart::ALL)
                        .all(|(state, part)| state.valid(part))),
            "invalid BN body temperature"
        );
        ensure!(
            self.underwater.map_or(true, |u| u.valid(
                self.in_wave(super::gates::SM_DIVING),
                self.profile.stats.strength,
            )),
            "invalid BN underwater state"
        );
        fn text(value: &str) -> bool {
            !value.trim().is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
        }
        fn gear(
            items: &[StartingItem],
            budget: &mut Budget,
            depth: u8,
            save: &BnSave,
        ) -> Result<()> {
            let native = save.includes_actors();
            let inventory = save.native_inventory;
            for item in items {
                budget.take(1)?;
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
                            .map_or(true, |n| native
                                && inventory
                                && item.valid_water_poison(
                                    n,
                                    save.in_wave(super::gates::B_TAINTED_FOOD)
                                ))
                        && (item.water_marks.is_none()
                            && !item.native.as_ref().is_some_and(|s| s.tainted())
                            || save.in_wave(super::gates::B_TAINTED_FOOD))
                        && item
                            .rot_seconds
                            .map_or(true, |n| inventory && n != 0)
                        && item
                            .damage
                            .map_or(true, |n| native && n > 0 && item.container.is_none())
                        && item.robot.as_ref().map_or(true, |r| save.native_robot_items
                            && (depth == 0 || save.in_wave(super::gates::ROBOT_CONTAINED_ITEMS))
                            && r.valid()
                            && item.damage.is_none()
                            && item.container.is_none()
                            && item.contents.is_empty())
                        && item.alterations.map_or(true, |a| inventory
                            && (item.container.is_none() || a.reinforced)
                            // An accurized gun or a reinforced weapon. The type
                            // is checked at the start.
                            && if a.reinforced {
                                (save.in_wave(super::gates::ITEMS_GUN_UPKEEP_REPAIR)
                                    || save.in_wave(super::gates::ITEMS_GUN_UPKEEP_WEAPONS))
                                    && !a.fitted
                                    && a.size.is_none()
                                    && item.damage.is_none()
                            } else {
                                a.fitted || a.size.is_some()
                            })
                        // A fitted mod has no fine adjustment.
                        && !item
                            .gun_mods
                            .iter()
                            .any(|part| part.alterations.is_some_and(|a| a.reinforced))
                        && item.native.as_ref().map_or(true, |s| save.in_wave(1)
                            && (s.craft.is_none() || valid_craft_item(item, save))
                            && (s.fuse.is_none() || save.in_wave(2))
                            && (s.cuffs.is_none()
                                || save.in_wave(super::gates::COMBAT_TOOLS))
                            && (s.rounds.is_none()
                                || save.in_wave(super::gates::COMBAT_INCENDIARIES))
                            && s.valid()
                            && (s.running.is_none()
                                || save.in_wave(super::gates::B_ACTIVE_TOOLS))
                            && (s.counter.is_none()
                                || save.in_wave(super::gates::B_ACTIVE_TOOLS))
                            && (s.toolmods.is_empty()
                                || save.in_wave(crate::world::gates::ITEMS_TOOLMODS))
                            && (s.corpse.is_none() || save.in_wave(2))
                            && (!s.singed() || save.in_wave(super::gates::W_FIRE_FUEL))
                            && (s.dropped.is_none() || save.in_wave(super::gates::BAG_GROUPS))
                            && (!s.heats_food
                                || save.in_wave(super::gates::ITEMS_FOOD_HEATING))
                            && (s.magazine.is_none() || item.magazine.is_some())
                            && (!s.carries_wear()
                                || save.in_wave(super::gates::B_EXACT_WEAR))
                            && (s.faults.is_empty()
                                || save.in_wave(super::gates::ITEMS_GUN_UPKEEP_REPAIR))
                            && (s.radio_channel.is_none()
                                || save.in_wave(super::gates::ITEMS_RADIO_CONTROL))
                            && ((s.owner.is_none() && s.old_owner.is_none())
                                || save.in_wave(super::gates::ITEMS_OWNERSHIP)))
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
                gear(&item.gun_mods, budget, depth + 1, save)?;
                gear(&item.contents, budget, depth + 1, save)?;
                if let Some(craft) = item.native.as_ref().and_then(|s| s.craft.as_ref()) {
                    // Ingredients have a room of their own, as when BN is read.
                    let mut room = Inventory::part_room();
                    ensure!(
                        craft
                            .parts
                            .iter()
                            .all(|p| p.shield_side.is_none() && p.water_poison.is_none()),
                        "invalid imported BN ingredient"
                    );
                    gear(&craft.parts, &mut room, depth + 1, save)?;
                }
            }
            Ok(())
        }
        fn valid_craft_item(item: &StartingItem, save: &BnSave) -> bool {
            save.in_wave(super::gates::B_CRAFT_IN_PROGRESS_IMPORT)
                && item.id == "craft"
                && item.charges.is_none()
                && item.ammo.is_none()
                && item.magazine.is_none()
                && item.container.is_none()
        }
        let p = &self.profile;
        let stats = &p.stats;
        ensure!(
            version::readable(self.wave, self.version)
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
                .all(|n| self.stat_range().contains(n))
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
            (1..=self.kcal_limit.unwrap_or(super::needs::CAPACITY)).contains(&self.stored_kcal)
                && self.kcal_limit.map_or(true, |n| (1..=100_000).contains(&n))
                && self.next_try.map_or(true, |at| at <= 1800)
                && self.cough_until.map_or(true, |at| at <= 10_000_000)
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
            !self.safe_mode || (self.has_world() && self.in_wave(super::gates::UI_SAFE_MODE)),
            "invalid BN safe mode"
        );
        ensure!(
            !self.native_records
                || (self.has_world() && self.native_inventory && self.includes_floors()),
            "invalid BN item records"
        );
        self.validate_floor_set()?;
        self.validate_extras()?;
        self.validate_wiring()?;
        self.validate_fluids()?;
        ensure!(
            self.in_wave(super::gates::ITEMS_FERMENTERS_MILL)
                || self.native_areas().all(|area| area.runs.is_empty()),
            "BN mill or smoking runs need newer rules"
        );
        if let Some(journal) = &self.missions {
            journal.validate(self)?;
        }
        if let Some(lesson) = &self.native_lesson {
            lesson.validate(self)?;
        }
        if let Some(study) = &self.spell_study {
            study.validate(self)?;
        }
        if let Some(craft) = self.craft {
            self.validate_native_craft(craft)?;
        }
        let mut remaining = Budget::new(ImportLimit::WorldItems);
        for area in self.native_areas() {
            remaining.take(area.crop_count())?;
            if self.includes_actors() {
                for count in area.stock_counts() {
                    remaining.take(usize::from(count))?;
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
        let mut profile_budget = Budget::new(ImportLimit::CarriedItems);
        self.validate_cages()?;
        self.validate_carried_structure()?;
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
        let named = self.in_wave(crate::world::gates::COMBAT_ATTACK_REGISTRY);
        ensure!(
            self.native_monster_records()
                .all(|state| state.valid_named(named)),
            "invalid BN named attack revision"
        );
        self.loot_zones.validate(self.in_wave(2))?;
        self.memory.validate(self)?;
        ensure!(
            self.vitamins.is_empty() || self.in_wave(super::gates::SM_VITAMINS),
            "BN vitamins from a newer rule"
        );
        if let Some(atlas) = &self.atlas {
            ensure!(
                self.in_wave(super::gates::B_UNSAVED_AREAS),
                "BN overmap from a newer rule"
            );
            atlas.validate()?;
        }
        ensure!(
            self.has_known_fields(),
            "BN fields need the rules of wave 1"
        );
        ensure!(
            self.in_wave(crate::world::gates::B_OVERMAP_HORDES)
                || self
                    .nearby
                    .iter()
                    .chain(self.floors.iter().flatten())
                    .all(|area| !area.has_hordes()),
            "BN hordes need the rules of their wave"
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
            self.in_wave(super::gates::B_MONSTER_PURSUIT)
                || self.native_monster_records().all(|m| m.pursuit.is_none()),
            "invalid BN monster pursuit revision"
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
                self.native_monster_records().all(|m| {
                    m.guns.is_empty()
                        && (m.move_debt == 0
                            || m.mood.friendly
                            || m.gait.is_some()
                            || self.in_wave(crate::world::gates::B_MONSTER_CLOCKS))
                })
            },
            "invalid BN monster gun revision"
        );
        ensure!(
            self.in_wave(crate::world::gates::B_MONSTER_CLOCKS)
                || self.native_monster_records().all(|m| m.dormant.is_empty()),
            "invalid BN monster clock revision"
        );
        ensure!(
            self.in_wave(crate::world::gates::B_MONSTER_ECOLOGY)
                || self.native_monster_records().all(|m| m.ecology.is_none()),
            "invalid BN monster ecology revision"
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
        self.validate_tasks()?;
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
        for entry in &self.carried_animals {
            gear(&entry.animal.state.items, &mut profile_budget, 0, self)?;
        }
        gear(&p.items, &mut profile_budget, 0, self)
    }
    /// Refuse, before anything is built, an import that needs more item packs
    /// or item variables than a save may hold. Reads the records only.
    fn validate_expansion(&self, data: &Catalog) -> Result<()> {
        if !self.in_wave(super::gates::B_IMPORT_LIMITS) {
            return Ok(());
        }
        let survivor = std::iter::once(self.profile.items.as_slice())
            .chain(
                self.caged_animals
                    .iter()
                    .flatten()
                    .map(|entry| entry.cat.state.items.as_slice()),
            )
            .chain(
                self.carried_animals
                    .iter()
                    .map(|entry| entry.animal.state.items.as_slice()),
            );
        let world = self.native_areas().flat_map(|area| {
            area.carried_stacks()
                .chain(area.fleet.iter().map(|v| v.cargo.as_slice()))
                .chain(
                    area.fleet
                        .iter()
                        .flat_map(|v| v.cable_items().map(std::slice::from_ref)),
                )
                .chain(area.ground.iter().map(|(_, items)| items.as_slice()))
        });
        let mut objects = 0u64;
        let mut objects_of = |items: &[StartingItem]| {
            objects = items.iter().fold(objects, |sum, item| {
                sum.saturating_add(super::items::least_objects(data, item))
            });
        };
        let text_of = |items: &[StartingItem]| {
            items.iter().fold(0u64, |sum, item| {
                sum.saturating_add(super::items::state_text(data, item))
            })
        };
        let mut carried_text = 0u64;
        for items in survivor {
            objects_of(items);
            carried_text = carried_text.saturating_add(text_of(items));
        }
        let mut world_text = 0u64;
        for items in world {
            objects_of(items);
            world_text = world_text.saturating_add(text_of(items));
        }
        if objects > MAX_NEW_OBJECTS {
            return Err(Budget::new(ImportLimit::Objects).exceeded().into());
        }
        if carried_text.max(world_text) > items::MAX_STATE_BYTES as u64 {
            return Err(Budget::new(ImportLimit::ItemState).exceeded().into());
        }
        Ok(())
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
            || self
                .carried_animals
                .iter()
                .any(|entry| tainted(&entry.animal.state.items))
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
                    || item
                        .native
                        .as_ref()
                        .and_then(|s| s.craft.as_ref())
                        .is_some_and(|c| contains_mask(&c.parts))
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
            || self
                .carried_animals
                .iter()
                .any(|entry| contains_mask(&entry.animal.state.items))
            || self.native_areas().any(|area| {
                area.carried_stacks().any(contains_mask)
                    || area.fleet.iter().any(|v| contains_mask(&v.cargo))
                    || area.ground.iter().any(|(_, items)| contains_mask(items))
            })
    }

    pub fn includes_native_inventory(&self) -> bool {
        self.native_inventory
    }
    /// Whether the imported world started with safe mode enabled.
    pub fn safe_mode_enabled(&self) -> bool {
        self.safe_mode
    }
    /// Whether BN let the player choose the technique of each attack.
    pub fn manual_combat(&self) -> bool {
        self.manual_combat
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
    pub fn artifacts(&self) -> &[Value] {
        &self.artifacts
    }
    pub fn martial_styles(&self) -> impl Iterator<Item = &str> {
        self.styles.iter().map(String::as_str)
    }
    pub fn selected_style(&self) -> Option<&str> {
        self.selected_style.as_deref()
    }

    /// Whether the imported survivor opts out of automatic wielding.
    pub fn keep_hands_free(&self) -> bool {
        self.keep_hands_free
    }
    pub fn calendar(&self) -> Calendar {
        let calendar = Calendar::from_bn_turn(self.turn);
        match self
            .native_evolution()
            .filter(|_| self.in_wave(super::gates::B_WORLD_OPTIONS))
        {
            Some(clock) => calendar.with_world(clock.season_days, clock.options.eternal),
            None => calendar,
        }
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
        save.validate()?;
        save.validate_expansion(self.map.catalog())?;
        self.import_bn_unchecked_already_validated(save, extras)
    }

    /// Internal path for callers inside `world` that just validated `save` and
    /// `save.validate_expansion(catalog)` with no intervening mutation.
    pub(in crate::world) fn import_bn_unchecked_already_validated(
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
        let mut next = self.clone();
        next.adopt_wave(save)?;
        next.cataclysm = save.cataclysm;
        next.lua_import = (!save.lua_state.is_empty()).then(|| save.lua_state.clone());
        next.import_loot_zones(&save.loot_zones);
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
        save.validate_carried_animals(next.map.catalog())?;
        next.prepare_profile_cages(save)?;
        next.import_survivor(save)?;
        next.enable_injuries()?;
        let carrier_targets = save.profile_carrier_targets();
        let need_ids = save.pet_stash_activity.is_some()
            || save.animal_work.is_some()
            || save
                .item_task
                .as_ref()
                .is_some_and(|t| t.carried().is_some())
            || !carrier_targets.is_empty();
        let mut carried_ids = Vec::new();
        let equipment = if need_ids {
            carried_ids.reserve(save.profile.items.len());
            let equipment =
                next.equip_indexed_profile_with_carriers(&save.profile, carrier_targets, |id| {
                    carried_ids.push(id)
                })?;
            if let Some(stash) = &save.pet_stash_activity {
                next.bind_native_stash(stash, &carried_ids)?;
            }
            if let Some(job) = &save.animal_work {
                next.bind_native_work(job, &carried_ids)?;
            }
            equipment
        } else {
            next.equip_saved_profile(&save.profile)?
        };
        next.enable_needs()?;
        if let Some(actors) = &save.actors {
            actors.apply(&mut next, save)?;
        }
        let care = next.dressing_care();
        let survivor = next.survivor.as_mut().expect("equipped");
        survivor.stamina = save.stamina;
        survivor.validate_with_max(next.map.catalog().stamina_rules().maximum)?;
        let rules = *next.map.catalog().injury_rules();
        let injuries = next.injuries.as_mut().expect("equipped");
        injuries.import_health(save.health, save.pain);
        next.hp = injuries.restore_health(survivor.strength, &rules, care.as_ref())?;
        // A normalized import may have been edited: never repair it silently.
        if next.in_wave(crate::world::gates::SM_SLEEP) {
            let limit = trait_limit(
                next.map.catalog(),
                &save.profile.traits,
                save.progress.as_ref(),
            );
            ensure!(
                save.kcal_limit.unwrap_or(super::needs::CAPACITY) == limit,
                "invalid imported BN calorie limit"
            );
        } else {
            ensure!(
                save.kcal_limit.is_none() && save.next_try.is_none() && save.cough_until.is_none(),
                "BN sleep state from a newer rule"
            );
        }
        let needs = next.needs.as_mut().expect("enabled");
        // The limit of the traits follows once they are there.
        needs.healthy_kcal = save.kcal_limit.unwrap_or(super::needs::CAPACITY);
        needs.stored_kcal = save.stored_kcal.min(needs.healthy_kcal);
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
        if let Some(parts) = save.climate {
            next.import_body_climate(parts);
        }
        if !save.addictions.is_empty() {
            next.set_addictions(save.addictions.clone());
        }
        next.import_vitamins(&save.vitamins);
        if let Some(growth) = &save.stat_growth {
            if let Some(training) = next.training.as_mut() {
                training.stat_growth = Some(growth.clone());
            }
        }
        if let Some(u) = save.underwater {
            next.restore_underwater(u.oxygen);
        }
        if let Some(actors) = &save.actors {
            actors.dressing_counters(&mut next, save);
        }
        next.settle_imported_sleep(save.stored_kcal, save.next_try, save.cough_until);
        if let Some(task) = &save.item_task {
            let id = match task.carried() {
                Some(slot) => *carried_ids
                    .get(slot)
                    .context("missing carried BN work item")?,
                None => next
                    .items
                    .imported_targets
                    .item
                    .take()
                    .context("missing ground BN work item")?,
            };
            next.bind_item_work(id, task.progress())?;
        }
        next.items.imported_targets.item = None;
        if !save.has_world() {
            next.tend_fuses();
        }
        if next.in_wave(super::gates::UI_OVERMAP_OVERLAYS) {
            next.overmap_hordes = save
                .native_areas()
                .flat_map(nearby::Nearby::horde_summaries)
                .collect();
        }
        // Last, so that the starting skills do not count twice.
        let counted = save.in_wave(super::gates::MISC_STATISTICS_EVENTS);
        next.import_statistics(save.statistics.as_ref().filter(|_| counted));
        *self = next;
        Ok(equipment)
    }
}

/// BN stores the side of a worn splint in `lateral`. One without it goes to
/// the left limb, or to the right one if that is broken and still free.
fn place_splints(
    worn: &mut [StartingItem],
    data: &Catalog,
    health: &[(u16, u16); 6],
    effects: &Value,
) {
    let disabled = |part: BodyPart| {
        let index = actors::BODY.iter().position(|&id| id == part.id());
        health[part.main_index()].0 == 0
            || index.is_some_and(|i| effects["disabled"].get(i.to_string()).is_some())
    };
    let splint = |gear: &StartingItem| {
        data.item_kind(&gear.id)
            .and_then(|kind| data.splint(kind))
            // Only a worn row has a side: not the pack, not the wielded one.
            .filter(|_| gear.flags.is_empty())
    };
    let mut taken = Vec::new();
    for gear in worn.iter() {
        if let (Some(s), Some(side)) = (splint(gear), gear.shield_side) {
            taken.push((s.arm, side));
        }
    }
    for gear in worn.iter_mut() {
        let Some(s) = splint(gear).filter(|_| gear.shield_side.is_none()) else {
            continue;
        };
        let right = if s.arm {
            BodyPart::ArmR
        } else {
            BodyPart::LegR
        };
        let free = |side| !taken.contains(&(s.arm, side));
        // item::on_wear: left, but right for a broken right limb.
        let side = if free(Side::Right) && (disabled(right) || !free(Side::Left)) {
            Side::Right
        } else {
            Side::Left
        };
        gear.shield_side = Some(side);
        taken.push((s.arm, side));
    }
}

#[cfg(test)]
mod batch_b1_tests {
    use super::*;

    /// What: `str_upgrade = i64::MIN` in a BN save returns `Err` without
    /// panicking. Why: `i64::MIN.abs()` panicked in debug builds. How: parse a
    /// minimal version-30 BN save with `str_upgrade: i64::MIN`.
    #[test]
    fn min_i64_stat_upgrade_is_rejected() {
        let data = Catalog::from_json(
            r#"[{"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2}]"#,
        )
        .unwrap();
        let body = serde_json::json!({
            "turn": 0,
            "player": { "str_upgrade": i64::MIN }
        });
        let text = format!("# version 30\n{body}");
        let err = BnSave::parse(&text, &data).unwrap_err();
        assert!(
            format!("{err:#}").contains("invalid BN str_upgrade"),
            "{err:#}"
        );
    }
}
