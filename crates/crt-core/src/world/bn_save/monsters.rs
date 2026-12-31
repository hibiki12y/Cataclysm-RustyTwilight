//! BN keeps the live monster list in the avatar file. Keep initial values
//! separate from changing attack clocks so they also identify the source
//! creature after it leaves the imported floor.
mod clocks;
mod ecology;
mod flags;
pub(in crate::world) mod pursuit;
use super::super::conditions::ImportedConditions;
use super::super::survivor_effects::Dormant;
use super::{actors::effects, effects::Shared, Inventory, StartingItem};
use crate::world::death::{burn_moves, MAX_FIRE};
use crate::world::monster_guns::GunClock;
use crate::world::{chase::gait::ImportedGait, gates};
use crate::{attitude::Mood, Catalog, Monster, Point, SpecialAttack, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct RawAttack {
    /// An int in BN. Only an edited save has a negative one.
    cooldown: i32,
    enabled: bool,
}

impl RawAttack {
    /// A negative clock is over after BN's next turn.
    fn left(&self) -> u32 {
        u32::try_from(self.cooldown).unwrap_or(0)
    }
}

/// A clock of an attack that is not a [`SpecialAttack`].
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SavedAttack {
    /// Seconds.
    #[serde(skip_serializing_if = "no_wait")]
    cooldown: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    off: bool,
    /// CRT had a rule for it when it read the save. A later version with
    /// more rules must not start clocks that this campaign never had.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    played: bool,
}

fn no_wait(seconds: &u32) -> bool {
    *seconds == 0
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct RawMonster {
    underwater: bool,
    faction: Option<String>,
    fish_population: i32,
    /// BN writes null for every monster that has no young on the way.
    baby_timer: Option<i64>,
    pub(super) unique_name: String,
    training_level: u16,
    #[serde(deserialize_with = "flags::read")]
    monster_flags: BTreeSet<String>,
    pet_bond_level: u8,
    #[serde(deserialize_with = "crate::present")]
    bonded_character_id: Option<i32>,
    #[serde(deserialize_with = "crate::present")]
    upgrades: Option<bool>,
    #[serde(deserialize_with = "crate::present")]
    upgrade_time: Option<i32>,
    #[serde(deserialize_with = "crate::present")]
    last_updated: Option<i64>,
    speed: Option<u16>,
    moves: i32,
    move_credit_remainder: u16,
    anger: Option<i32>,
    morale: Option<i32>,
    aggro_character: Option<bool>,
    faction_anger: BTreeMap<String, i32>,
    effects: Value,
    special_attacks: BTreeMap<String, RawAttack>,
    no_extra_death_drops: bool,
    inv: Vec<Value>,
    tied_item: Option<Value>,
    tack_item: Option<Value>,
    armor_item: Option<Value>,
    storage_item: Option<Value>,
    battery_item: Option<Value>,
    ammo: Value,
    udder_timer: i64,
    wander_pos_abs: Option<[i32; 3]>,
    wandf: i32,
    summon_time_limit: Option<i64>,
    dragged_foe_id: Option<i32>,
}

/// The saved deadline is a day on BN's evolution or growth clock.
/// last_updated is a turn in seconds, including the -1 pre-game sentinel.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct MonsterEvolution {
    pub(in crate::world) upgrades: bool,
    pub(in crate::world) upgrade_time: i32,
    pub(in crate::world) last_updated: i64,
    // Friendly animals do not process active growth without the pet effect.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) effect_pet: bool,
}

impl MonsterEvolution {
    pub(super) fn valid(self, turn: u32) -> bool {
        self.upgrade_time >= -1 && (-1..=i64::from(turn)).contains(&self.last_updated)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct NativeMonster {
    pub(super) position: Point,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::world) name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) hallucination: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) spawn_center: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::world) mission: Option<(i32, [i32; 3])>,
    kind: String,
    speed: Option<u16>,
    credit: u32,
    /// Negative BN moves are a balance the animal has yet to earn back.
    /// Keep the original balance separate from the changing actor timer.
    #[serde(default, skip_serializing_if = "no_debt")]
    pub(in crate::world) move_debt: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::world) gait: Option<ImportedGait>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::world) ecology: Option<ecology::Ecology>,
    pub(in crate::world) mood: Mood,
    /// Anger towards a mount's faction can differ from anger towards the rider.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(in crate::world) mount_anger: BTreeMap<String, i32>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) dairy: Option<super::super::mounts::Udder>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) sheared: Option<u32>,
    /// battery_item is the final attachment, even when tied_item is absent.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) battery_index: Option<usize>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) mech_mode: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) archived: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) evolution: Option<MonsterEvolution>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) docile: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) stay: bool,
    /// Tying an animal in place and holding its lead are independent BN
    /// effects. A tether predating leashes may have neither a lead nor gear.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) tied: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) leashed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) led_by_leash: bool,
    /// Position of tied_item after loose inventory, tack, armor and bag.
    /// A spare rope in the bag is never the leash.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) tied_index: Option<usize>,
    /// A temporary pause while somebody handles the animal. The timer
    /// runs in BN seconds and does not change its combat orders.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) ai_waiting: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::world) pet: Option<super::super::mounts::Pet>,
    /// The original equipment slot, never inferred from loose inventory.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) tack_index: Option<usize>,
    /// BN stores loose inventory separately from tack, armor and the bag
    /// itself. These indices always refer to the unmodified source array.
    #[serde(default, skip_serializing_if = "empty_inventory")]
    pub(in crate::world) inventory_count: usize,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) armor_index: Option<usize>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) storage_index: Option<usize>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) has_bag: bool,
    /// A legacy armor effect can survive without a physical item. It
    /// occupies the slot but cannot supply protection or drop any gear.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) has_armor: bool,
    #[serde(default, skip_serializing_if = "untrained")]
    pub(in crate::world) training_level: u16,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(in crate::world) monster_flags: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "no_bond")]
    pub(in crate::world) pet_bond_level: u8,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) bonded_character_id: Option<i32>,
    /// Remaining seconds, including any accumulated eight-hour increases.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) pet_bonding: Option<u32>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) well_fed: Option<u32>,
    /// The BN `pet` effect never decays, but each payment to a grocery
    /// bot adds its minutes. Since v0.200.0, keep a total other than the
    /// single turn that taming or a card swipe records.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) pet_duration: Option<u32>,
    /// The remaining seconds of a grocery bot's BN `paid` effect.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) paid_duration: Option<u32>,
    /// A running PAID_BOT cooldown or a disabled PAID_BOT attack.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) paid_bot: Option<super::super::mounts::PaidBotClock>,
    /// Seconds of temporary allegiance. Only negative BN values grant
    /// lasting control, pet actions or ownership of a mount.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) temporary_friendship: Option<u32>,
    /// Imported firearm clocks, relative to the start of this campaign.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(in crate::world) guns: BTreeMap<String, GunClock>,
    /// Since v0.200.0, the rounds and tools left in a robot's BN `ammo`
    /// map. Deactivation drops them beside the revert item. Empty entries
    /// and INTERIOR_AMMO payloads are left out.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(in crate::world) robot_ammo: BTreeMap<String, u32>,
    /// A sealed payload such as the grenade in a grenade hack. It cannot
    /// be recovered through the reload or shutdown menus.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(in crate::world) robot_payload: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::world) effects: Option<Shared>,
    /// States of the rules of combat conditions that the save brought.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) conditions: Option<ImportedConditions>,
    /// Unsupported effects kept as records with remaining time from the import.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::world) dormant: Vec<Dormant>,
    bleeding: u16,
    bleed_seconds: u32,
    /// Remaining seconds of whole-body fire on the original actor. BN
    /// still burns it once more after the last of them.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) burning: Option<u8>,
    stunned: u8,
    downed: u8,
    #[serde(default, skip_serializing_if = "untrained")]
    sap: u16,
    cooldowns: BTreeMap<SpecialAttack, u32>,
    pub(in crate::world) disabled: BTreeSet<SpecialAttack>,
    /// Named attacks, also those without a rule, which stay as a record.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    named: BTreeMap<String, SavedAttack>,
    no_extra_death_drops: bool,
    pub(in crate::world) items: Vec<StartingItem>,
    /// BN releases ropes and batteries as loot but omits both from
    /// monster::get_carried_weight when an animal goes into a cage.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    unweighed_attachments: Option<u8>,
    /// Where it walks without quarry, whom it drags and when a summon ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::world) pursuit: Option<pursuit::Pursuit>,
}

fn untrained(level: &u16) -> bool {
    *level == 0
}

fn no_debt(debt: &u64) -> bool {
    *debt == 0
}

fn no_bond(level: &u8) -> bool {
    *level == 0
}

fn empty_inventory(count: &usize) -> bool {
    *count == 0
}

/// Both the dog whistle and the individual order in the friendly
/// creature menu persist the same docile effect in BN.
fn accepts_docile(def: &crate::MonsterDefinition) -> bool {
    ["DOG_WHISTLE", "DOGFOOD", "CAN_BE_ORDERED"]
        .iter()
        .any(|flag| def.flags.contains(*flag))
}

impl RawMonster {
    pub(super) fn read(
        self,
        kind: &str,
        position: Point,
        friendly: i32,
        rider: bool,
        inventory: &mut Inventory<'_>,
    ) -> Result<NativeMonster> {
        let def = inventory
            .data
            .monster_definition(kind)
            .context("unknown BN monster")?;
        ensure!(
            self.move_credit_remainder < 10000
                && self.moves <= i32::from(u16::MAX)
                && self.special_attacks.len() <= 1024
                && self.faction_anger.len() <= 4096,
            "invalid BN monster clock or memory"
        );
        // BN adds a positive fractional remainder to the signed move count.
        // Convert before splitting credit from debt, including for i32::MIN.
        let balance = i64::from(self.moves) * i64::from(MOVES_PER_TURN)
            + i64::from(self.move_credit_remainder / 100);
        let credit = balance.max(0) as u32;
        let guns = if inventory.native_world
            && !def.guns.is_empty()
            && !def.flags.contains("INTERIOR_AMMO")
        {
            inventory.data.monster_guns()?.for_kind(kind)
        } else {
            &[]
        };
        // New imports are always read with the newest rules.
        let gait = crate::Wave::CURRENT.reaches(gates::COMBAT_MONSTER_GAIT);
        let clocks = crate::Wave::CURRENT.reaches(gates::B_MONSTER_CLOCKS);
        let move_debt = if balance < 0 && (clocks || gait || friendly != 0 || !guns.is_empty()) {
            balance.unsigned_abs()
        } else {
            if balance < 0 {
                inventory
                    .warnings
                    .insert("Negative moves of non-friendly monsters were omitted.".into());
            }
            0
        };
        if self.move_credit_remainder % 100 != 0 {
            inventory
                .warnings
                .insert("Fractions below a hundredth of a monster move were omitted.".into());
        }
        let movement = gait.then(|| {
            ImportedGait::read(&self.effects, self.underwater, |text| {
                inventory.warnings.insert(text.into());
            })
        });
        let ecology = if crate::Wave::CURRENT.reaches(gates::B_MONSTER_ECOLOGY) {
            ecology::Ecology::read(
                self.faction.as_deref(),
                self.underwater,
                self.fish_population,
                self.baby_timer,
                inventory.turn,
                &def.default_faction,
            )?
        } else {
            None
        };
        let mut evolution = MonsterEvolution {
            effect_pet: false,
            upgrades: self.upgrades.unwrap_or(def.life.upgrade.is_some()),
            upgrade_time: self.upgrade_time.unwrap_or(-1),
            last_updated: self.last_updated.unwrap_or(i64::from(inventory.turn)),
        };
        ensure!(
            evolution.valid(inventory.turn),
            "invalid BN monster evolution dates"
        );
        let attachments =
            u8::from(self.tied_item.is_some()) + u8::from(self.battery_item.is_some());
        let inventory_count = self.inv.len();
        let mut next = inventory_count;
        let mut slot = |item: &Option<Value>| {
            item.as_ref().map(|_| {
                let index = next;
                next += 1;
                index
            })
        };
        let tack_index = slot(&self.tack_item);
        let armor_index = slot(&self.armor_item);
        let storage_index = slot(&self.storage_item);
        let mut state = NativeMonster {
            hallucination: false,
            inventory_count,
            armor_index,
            storage_index,
            has_bag: false,
            has_armor: false,
            training_level: self.training_level,
            monster_flags: self.monster_flags,
            pet_bond_level: self.pet_bond_level,
            bonded_character_id: self.bonded_character_id.filter(|&id| id != -1),
            pet_bonding: None,
            unweighed_attachments: (attachments != 0).then_some(attachments),
            pursuit: None,
            tied_index: slot(&self.tied_item),
            mech_mode: None,
            battery_index: if def.rideable_mech() {
                slot(&self.battery_item)
            } else {
                None
            },
            dairy: def
                .milk_source()
                .map(|(id, capacity)| {
                    let value = self
                        .ammo
                        .get(id)
                        .or_else(|| (id == "milk_raw").then(|| self.ammo.get("milk")).flatten())
                        .or_else(|| self.ammo.is_number().then_some(&self.ammo));
                    let charges = match value {
                        Some(n) => u16::deserialize(n).context("invalid BN milk charges")?,
                        None if self.ammo.is_null()
                            || self.ammo.as_object().is_some_and(|a| a.is_empty()) =>
                        {
                            capacity
                        }
                        None => anyhow::bail!("missing BN milk type"),
                    };
                    let state = super::super::mounts::Udder {
                        charges,
                        last: self.udder_timer,
                    };
                    ensure!(
                        state.valid(capacity, u64::from(inventory.turn)),
                        "invalid BN udder timer or amount"
                    );
                    Ok::<_, anyhow::Error>(state)
                })
                .transpose()?,
            sheared: None,
            tied: false,
            leashed: false,
            led_by_leash: false,
            evolution: None,
            mission: None,
            spawn_center: None,
            name: (!self.unique_name.is_empty()).then_some(self.unique_name),
            position,
            kind: kind.into(),
            speed: self.speed,
            credit,
            move_debt,
            gait: movement,
            ecology,
            archived: false,
            docile: false,
            stay: false,
            ai_waiting: None,
            mood: Mood {
                anger: self.anger,
                morale: self.morale,
                aggro_character: self.aggro_character,
                player_anger: self.faction_anger.get("player").copied().unwrap_or(0),
                friendly: friendly < 0,
            },
            mount_anger: self
                .faction_anger
                .into_iter()
                .filter(|(id, _)| id != "player")
                .collect(),
            pet: None,
            tack_index,
            well_fed: None,
            pet_duration: None,
            paid_duration: None,
            paid_bot: None,
            robot_payload: if inventory.native_world
                && def.revert_to_itype.is_some()
                && def.flags.contains("INTERIOR_AMMO")
            {
                robot_ammo(&self.ammo, def, inventory)?
            } else {
                BTreeMap::new()
            },
            temporary_friendship: (friendly > 0).then_some(friendly as u32),
            guns: BTreeMap::new(),
            robot_ammo: if inventory.native_world
                && (def.revert_to_itype.is_some()
                    || !guns.is_empty()
                    || def.flags.contains("DROPS_AMMO"))
                && !def.flags.contains("INTERIOR_AMMO")
            {
                robot_ammo(&self.ammo, def, inventory)?
            } else {
                BTreeMap::new()
            },
            effects: None,
            conditions: None,
            dormant: Vec::new(),
            bleeding: 0,
            bleed_seconds: 0,
            burning: None,
            stunned: 0,
            downed: 0,
            sap: 0,
            cooldowns: BTreeMap::new(),
            disabled: BTreeSet::new(),
            named: BTreeMap::new(),
            no_extra_death_drops: self.no_extra_death_drops,
            items: vec![],
        };
        // monster::set_tack_item restores the effect even when it was
        // not serialized alongside the actual piece of equipment.
        let mut saddled = self.tack_item.is_some();
        let mut ridden = false;
        let mut imported = Shared::default();
        let mut targeted = 0;
        let mut states = ImportedConditions::default();
        let tied_item = self.tied_item.as_ref().and_then(|i| i["typeid"].as_str());
        effects(&self.effects, |id, bp, seconds, intensity, permanent| {
            if imported.read(id, bp, seconds, intensity, permanent)? {
                return Ok(());
            }
            match id {
                // Read above, with the rows that are in their last turn.
                "run" | "pushed" if gait && !permanent => {}
                "targeted" if !guns.is_empty() => {
                    ensure!(
                        bp == "num_bp" && !permanent && intensity == 1 && targeted == 0,
                        "invalid BN firearm targeting effect"
                    );
                    targeted = seconds;
                }
                "pet" | "paid" if friendly > 0 => {
                    inventory.warnings.insert(
                        "Temporary allies do not acquire pet or payment permissions.".into(),
                    );
                }
                "pet" => {
                    ensure!(
                        bp == "num_bp" && intensity == 1 && !evolution.effect_pet,
                        "invalid BN pet effect"
                    );
                    evolution.effect_pet = true;
                    if inventory.native_world && seconds != 1 {
                        state.pet_duration = Some(seconds);
                    }
                }
                "paid" if inventory.native_world && def.flags.contains("PAY_BOT") && !permanent => {
                    ensure!(
                        bp == "num_bp" && intensity == 1 && state.paid_duration.is_none(),
                        "invalid BN paid effect"
                    );
                    state.paid_duration = Some(seconds);
                }
                "monster_armor" => {
                    ensure!(
                        bp == "num_bp" && intensity == 1 && !state.has_armor,
                        "invalid BN pet armor effect"
                    );
                    state.has_armor = true;
                }
                "has_bag" => {
                    ensure!(
                        bp == "num_bp" && intensity == 1 && !state.has_bag,
                        "invalid BN bag effect"
                    );
                    state.has_bag = true;
                }
                "docile" if friendly < 0 && accepts_docile(def) => {
                    ensure!(
                        bp == "num_bp" && intensity == 1 && !state.docile,
                        "invalid BN docile effect"
                    );
                    state.docile = true;
                }
                "ai_waiting" if friendly < 0 => {
                    ensure!(
                        bp == "num_bp" && intensity == 1 && state.ai_waiting.is_none(),
                        "invalid BN animal wait"
                    );
                    if permanent {
                        state.stay = true;
                    } else {
                        state.ai_waiting = Some(seconds);
                    }
                }
                "pet_wont_follow" if friendly < 0 => {
                    ensure!(bp == "num_bp" && intensity == 1, "invalid BN animal stay");
                    state.stay = true;
                }
                "tied" | "leashed" | "led_by_leash" if friendly < 0 => {
                    let value = match id {
                        "tied" => &mut state.tied,
                        "leashed" => &mut state.leashed,
                        _ => &mut state.led_by_leash,
                    };
                    ensure!(
                        bp == "num_bp" && intensity == 1 && !*value,
                        "invalid BN leash effect"
                    );
                    *value = true;
                }
                "tied" if friendly >= 0 && !permanent => states.bind(tied_item)?,
                "deaf" | "paralyzepoison" | "slimed" | "corroding"
                    if !permanent
                        && states.read(inventory.data, id, (bp, seconds, intensity))? => {}
                "monster_saddled" | "saddled" | "ridden" => {
                    ensure!(bp == "num_bp" && intensity == 1, "invalid BN mount effect");
                    if id != "ridden" {
                        saddled = true;
                    } else {
                        ridden = true;
                    }
                }
                "pet_bonding" => {
                    ensure!(
                        bp == "num_bp"
                            && intensity == 1
                            && !permanent
                            && state.pet_bonding.is_none(),
                        "invalid BN pet bonding effect"
                    );
                    state.pet_bonding = Some(seconds);
                }
                "sheared" if !permanent => {
                    ensure!(
                        bp == "num_bp"
                            && intensity == 1
                            && state.sheared.is_none()
                            && def.flags.contains("SHEARABLE")
                            && (1..=127 * 86400).contains(&seconds),
                        "invalid BN shearing cooldown"
                    );
                    state.sheared = Some(seconds);
                }
                "well_fed" if !permanent => {
                    ensure!(
                        bp == "num_bp"
                            && intensity == 1
                            && state.well_fed.is_none()
                            && (1..=86400).contains(&seconds),
                        "invalid BN well-fed animal"
                    );
                    state.well_fed = Some(seconds);
                }
                "bleed" if !permanent => {
                    ensure!(state.bleeding == 0, "duplicate BN monster bleeding");
                    state.bleeding = intensity;
                    state.bleed_seconds = seconds;
                }
                "onfire" if !permanent && inventory.native_world => {
                    ensure!(
                        bp == "num_bp"
                            && (1..=3).contains(&intensity)
                            && u64::from(seconds) <= MAX_FIRE
                            && state.burning.is_none(),
                        "invalid BN monster fire"
                    );
                    if def.flammable() {
                        state.burning = Some(seconds as u8);
                    }
                }
                "sap" if !permanent => {
                    ensure!(
                        bp == "num_bp" && (1..=1800).contains(&seconds),
                        "invalid BN sap duration"
                    );
                    state.sap = seconds as u16;
                }
                "downed" | "stunned" if !permanent => {
                    if seconds > 255 {
                        inventory.warnings.insert(
                            "Long monster stuns and knockdowns were limited to 255 seconds.".into(),
                        );
                    }
                    let time = if id == "stunned" {
                        &mut state.stunned
                    } else {
                        &mut state.downed
                    };
                    *time = (*time).max(seconds.min(255) as u8);
                }
                _ => {
                    clocks::record_dormant(
                        &mut state.dormant,
                        inventory.data,
                        (id, bp, seconds, intensity, permanent),
                        clocks,
                        inventory.warnings,
                    );
                }
            }
            Ok(())
        })?;
        state
            .dormant
            .sort_by(|a, b| (&a.id, &a.part).cmp(&(&b.id, &b.part)));
        // A TANGLE projectile uses tied_item on wild creatures too.
        // Keep that object as ordinary loot. Only a pet or an explicit
        // leash effect gives this slot a removable leash identity.
        if friendly >= 0 || !(evolution.effect_pet || state.leashed) {
            state.tied_index = None;
        }
        // set_storage_item restores the effect even when the save omitted
        // it. A legacy effect without a bag must not create an item.
        state.has_bag |= storage_index.is_some();
        // monster::set_armor_item also restores a missing effect.
        state.has_armor |= armor_index.is_some();
        state.evolution = Some(evolution);
        if friendly == -1 && (def.animal_mount() || def.rideable_mech()) && (!ridden || rider) {
            state.pet = Some(super::super::mounts::Pet { saddled, rider });
        }
        ensure!(
            !rider || (ridden && state.pet.is_some()),
            "invalid BN ridden animal"
        );
        state.effects = Some(imported);
        state.conditions = (!states.is_empty()).then_some(states);
        // BN has one targeting effect per shooter. Split it only across
        // attacks that can acquire a target. Expired rows were dropped by
        // the shared effect reader.
        let mut attacks = self.special_attacks;
        for gun in guns {
            let raw = attacks.remove(&gun.id);
            let remaining = raw.as_ref().map_or(0, RawAttack::left);
            let aim = if gun.aim.player || gun.aim.monster {
                targeted
            } else {
                0
            };
            if remaining > u32::from(gun.cooldown) || aim > u32::from(gun.aim.duration) {
                inventory.warnings.insert(
                    "Some firearm timers were shortened to the current weapon limits.".into(),
                );
            }
            let clock = GunClock::imported(gun, remaining, aim, raw.map_or(true, |a| a.enabled));
            if clock != GunClock::default() {
                state.guns.insert(gun.id.clone(), clock);
            }
        }
        let mut seen = BTreeSet::new();
        for (id, attack) in attacks {
            // Only the two grocery bots have PAID_BOT, and both are PAY_BOT.
            // Its shipped period is one turn.
            if id == "PAID_BOT" && inventory.native_world && def.flags.contains("PAY_BOT") {
                if attack.left() > 1 {
                    inventory.warnings.insert(
                        "Some monster attack timers were shortened to the current attack period."
                            .into(),
                    );
                }
                let clock = super::super::mounts::PaidBotClock {
                    cooldown: attack.left().min(1),
                    enabled: attack.enabled,
                };
                state.paid_bot = (clock.cooldown > 0 || !clock.enabled).then_some(clock);
                continue;
            }
            let Some((kind, timing)) = SpecialAttack::from_bn_id(&id)
                .and_then(|k| def.tactics.timing(k, true, true).map(|t| (k, t)))
            else {
                state.read_named(inventory, def, id, &attack);
                continue;
            };
            ensure!(seen.insert(kind), "duplicate BN monster attack");
            if !attack.enabled {
                state.disabled.insert(kind);
            }
            if attack.left() > 0 {
                if attack.left() > timing.cooldown {
                    inventory.warnings.insert(
                        "Some monster attack timers were shortened to the current attack period."
                            .into(),
                    );
                }
                state
                    .cooldowns
                    .insert(kind, attack.left().min(timing.cooldown));
            }
        }
        // monster::die first returns equipment to inv, then drops the
        // inventory even when generated death drops are disabled.
        for row in self.inv.iter().chain(
            [
                self.tack_item,
                self.armor_item,
                self.storage_item,
                self.tied_item,
                self.battery_item,
            ]
            .iter()
            .flatten(),
        ) {
            state
                .items
                .push(inventory.item(row, Some("no_auto_equip"), 0)?);
        }
        if let Some(cell) = state.battery_index.and_then(|i| state.items.get_mut(i)) {
            inventory.keep_mech_battery(cell);
        }
        state.validate_rope(inventory.data)?;
        state.validate_bag(inventory.data)?;
        state.validate_armor(inventory.data)?;
        ensure!(state.valid_bond(true), "invalid BN pet bond");
        Ok(state)
    }
}

/// monster::load reads the `ammo` map, or splits a legacy round count by
/// the starting proportions. A non-AMMO tool, such as a dispatch bot's
/// grenade hack, counts whole items, so both kinds share one bound.
fn robot_ammo(
    raw: &Value,
    def: &crate::MonsterDefinition,
    inventory: &mut Inventory<'_>,
) -> Result<BTreeMap<String, u32>> {
    let rows: BTreeMap<String, i64> = match raw {
        Value::Null => BTreeMap::new(),
        Value::Number(n) => {
            let old = i128::from(n.as_i64().context("invalid BN robot ammo")?);
            let total: i128 = def.starting_ammo.values().map(|&n| i128::from(n)).sum();
            if total == 0 {
                BTreeMap::new()
            } else {
                def.starting_ammo
                    .iter()
                    // Each share is at most one hundredth of the original
                    // i64. Only the product can exceed that type.
                    .map(|(id, &n)| (id.clone(), (old * i128::from(n) / (100 * total)) as i64))
                    .collect()
            }
        }
        _ => BTreeMap::deserialize(raw).context("invalid BN robot ammo")?,
    };
    let mut ammo = BTreeMap::new();
    for (id, count) in rows {
        if count <= 0 {
            continue;
        }
        if inventory.data.item_definition(&id).is_none() {
            inventory
                .warnings
                .insert("Unknown robot ammunition was omitted.".into());
            continue;
        }
        ensure!(count <= i64::from(u16::MAX), "invalid BN robot ammo");
        ammo.insert(id, count as u32);
    }
    Ok(ammo)
}

impl NativeMonster {
    /// An attack that the species declares keeps its clock, also without a
    /// rule. Another id is not an attack of this creature.
    fn read_named(
        &mut self,
        inventory: &mut Inventory<'_>,
        def: &crate::MonsterDefinition,
        id: String,
        raw: &RawAttack,
    ) {
        let Some(attack) = def.tactics.declared.get(&id) else {
            inventory
                .warnings
                .insert("Unsupported monster attack timers were omitted.".into());
            return;
        };
        let rule = crate::world::tactics::import_limit(inventory.data, def, attack, None);
        let longest = rule.unwrap_or(attack.cooldown).max(1);
        if raw.left() > longest {
            inventory.warnings.insert(
                "Some monster attack timers were shortened to the current attack period.".into(),
            );
        }
        let row = SavedAttack {
            cooldown: raw.left().min(longest),
            off: !raw.enabled,
            played: rule.is_some(),
        };
        if row.cooldown == 0 && !row.off {
            return;
        }
        if !row.played {
            inventory.warnings.insert(
                "Timers of monster attacks without a CRT rule are kept as a record only.".into(),
            );
        }
        self.named.insert(id, row);
    }

    /// Whether the save switched off an attack that has a rule.
    pub(in crate::world) fn named_off(&self, id: &str) -> bool {
        self.named.get(id).is_some_and(|row| row.played && row.off)
    }

    /// No older import has a clock of a named attack.
    pub(in crate::world) fn valid_named(&self, enabled: bool) -> bool {
        self.named.is_empty()
            || enabled && self.named.values().all(|row| row.cooldown > 0 || row.off)
    }

    /// Equipment follows loose items in monster::die order. Check each
    /// boundary before using saved indices, including on inactive floors.
    pub(super) fn valid_projectiles(&self, enabled: bool) -> bool {
        if enabled {
            self.sap <= 1800
        } else {
            self.sap == 0
                && !self
                    .disabled
                    .iter()
                    .chain(self.cooldowns.keys())
                    .any(|kind| kind.companion_projectile())
        }
    }

    /// Older revisions discarded the length of the permanent effect.
    pub(super) fn valid_robot_controls(&self, enabled: bool, items: bool) -> bool {
        let pet = match self.pet_duration {
            None => true,
            Some(seconds) => enabled && seconds > 1 && self.evolution.is_some_and(|e| e.effect_pet),
        };
        pet && (self.robot_payload.is_empty()
            || items
                && self.robot_ammo.is_empty()
                && self
                    .robot_payload
                    .values()
                    .all(|&n| (1..=u32::from(u16::MAX)).contains(&n)))
            && (enabled
                || self.paid_duration.is_none()
                    && self.paid_bot.is_none()
                    && self.robot_ammo.is_empty())
            && self
                .paid_bot
                .map_or(true, |c| c.cooldown <= 1 && (c.cooldown > 0 || !c.enabled))
    }

    pub(super) fn valid_bag_layout(&self, enabled: bool) -> bool {
        if !enabled {
            return self.inventory_count == 0
                && self.armor_index.is_none()
                && self.storage_index.is_none()
                && !self.has_bag
                && (self.unweighed_attachments.is_none()
                    || self.kind == "mon_cat"
                    || self.tied_index.is_some());
        }
        let mut next = self.inventory_count;
        for index in [self.tack_index, self.armor_index, self.storage_index]
            .into_iter()
            .flatten()
        {
            if index != next || index >= self.carried_items().len() {
                return false;
            }
            next += 1;
        }
        next == self.carried_items().len() && (self.storage_index.is_none() || self.has_bag)
    }

    /// BN keeps the bond when the creature changes species. An owner
    /// is assigned only at the maximum level and need not be the avatar.
    pub(super) fn valid_training(&self, enabled: bool) -> bool {
        if !enabled {
            return self.training_level == 0 && self.monster_flags.is_empty();
        }
        self.monster_flags.len() <= 1024
            && self
                .monster_flags
                .iter()
                .all(|s| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control))
    }

    pub(super) fn valid_bond(&self, enabled: bool) -> bool {
        if !enabled {
            return self.pet_bond_level == 0
                && self.bonded_character_id.is_none()
                && self.pet_bonding.is_none();
        }
        self.pet_bond_level <= 10
            && self
                .bonded_character_id
                .map_or(true, |id| id > 0 && self.pet_bond_level == 10)
            && self
                .pet_bonding
                .map_or(true, |s| (1..=i32::MAX as u32).contains(&s))
    }

    pub(super) fn validate_armor(&self, data: &Catalog) -> Result<()> {
        if let Some(index) = self.armor_index {
            // The wearer may have grown or changed species since fitting.
            // Preserve older saves that attached ordinary clothing as well.
            let item = self.items.get(index).context("missing BN pet armor")?;
            ensure!(
                item.count == 1
                    && item.container.is_none()
                    && data.item_definition(&item.id).is_some_and(|d| {
                        !d.count_by_charges
                            && (d.pet_armor.is_some()
                                || matches!(d.kind.as_str(), "ARMOR" | "TOOL_ARMOR")
                                || d.flags.contains("IS_ARMOR"))
                    }),
                "invalid BN pet armor"
            );
        }
        Ok(())
    }

    pub(super) fn validate_bag(&self, data: &Catalog) -> Result<()> {
        if let Some(index) = self.storage_index {
            let item = self.items.get(index).context("missing BN pet bag")?;
            ensure!(
                item.count == 1
                    && item.container.is_none()
                    && data
                        .item_definition(&item.id)
                        .is_some_and(crate::ItemDefinition::can_equip_pet_bag),
                "invalid BN pet bag"
            );
        }
        Ok(())
    }

    pub(super) fn has_leash_record(&self) -> bool {
        self.tied || self.leashed || self.led_by_leash || self.tied_index.is_some()
    }

    fn valid_rope_slot(&self) -> bool {
        self.tied_index.map_or(true, |i| {
            i == self.carried_items().len()
                && self.items.get(i).is_some_and(|item| {
                    item.count == 1
                        && item.container.is_none()
                        && item.contents.is_empty()
                        && item.magazine.is_none()
                        && item.ammo.is_none()
                        && item.gun_mods.is_empty()
                        && item.charges.unwrap_or(0) <= 1
                })
        })
    }

    /// Ammunition that only a destroyed chassis gives back. Imports before
    /// v0.206 accepted rounds for a firearm or an item form alone.
    pub(super) fn has_dropped_ammo(&self, data: &Catalog) -> Result<bool> {
        Ok(!self.robot_ammo.is_empty()
            && data
                .monster_definition(&self.kind)
                .is_some_and(|def| def.revert_to_itype.is_none())
            && data.monster_guns()?.for_kind(&self.kind).is_empty())
    }

    pub(super) fn validate_companion_gear(
        &self,
        def: &crate::MonsterDefinition,
        data: &Catalog,
    ) -> Result<()> {
        ensure!(
            self.robot_ammo.is_empty()
                || !def.flags.contains("INTERIOR_AMMO")
                    && (def.revert_to_itype.is_some()
                        || def.flags.contains("DROPS_AMMO")
                        || !data.monster_guns()?.for_kind(&def.id).is_empty())
                    && self.robot_ammo.iter().all(|(id, &count)| {
                        (1..=u32::from(u16::MAX)).contains(&count)
                            && data.item_definition(id).is_some()
                    }),
            "invalid BN monster ammunition"
        );
        ensure!(
            self.robot_payload.is_empty()
                || def.flags.contains("INTERIOR_AMMO")
                    && def.revert_to_itype.is_some()
                    && self
                        .robot_payload
                        .keys()
                        .all(|id| data.item_definition(id).is_some()),
            "invalid BN robot payload"
        );
        if let Some(mode) = &self.mech_mode {
            ensure!(
                self.pet.is_some_and(|p| p.rider)
                    && mode != "DEFAULT"
                    && def
                        .mech_weapon
                        .as_deref()
                        .and_then(|id| data.mech_gun(id))
                        .is_some_and(|(_, gun)| gun.modes.contains_key(mode)),
                "invalid BN integrated gun mode"
            );
        }
        if let Some(i) = self.battery_index {
            let cell = self.items.get(i).context("missing BN mech battery")?;
            ensure!(
                def.rideable_mech()
                    && i + 1 == self.items.len()
                    && self.unweighed_attachments.is_some()
                    && self.tied_index != Some(i)
                    && i >= self.inventory_count
                    && cell.count == 1
                    && cell.container.is_none()
                    && cell.contents.is_empty()
                    && cell.ammo.is_none()
                    && cell.magazine.is_none()
                    && cell.gun_mods.is_empty()
                    && data
                        .item_definition(&cell.id)
                        .is_some_and(|d| d.flags.contains("MECH_BAT")
                            && d.battery
                                .zip(cell.charges)
                                .is_some_and(|(stats, c)| c <= stats.capacity)),
                "invalid BN mech battery"
            );
        }
        ensure!(
            self.dairy.map_or(true, |u| def
                .milk_source()
                .is_some_and(|(_, n)| u.valid(n, u64::from(u32::MAX))))
                && self
                    .sheared
                    .map_or(true, |s| def.flags.contains("SHEARABLE")
                        && (1..=127 * 86400).contains(&s)),
            "invalid BN animal yield"
        );
        Ok(())
    }

    pub(super) fn validate_rope(&self, data: &Catalog) -> Result<()> {
        ensure!(
            self.valid_rope_slot()
                && self.tied_index.map_or(true, |i| {
                    data.item_definition(&self.items[i].id)
                        .is_some_and(|d| d.flags.contains("TIE_UP"))
                }),
            "invalid BN tether equipment"
        );
        Ok(())
    }

    /// Validate portable gear through the same item loader as an actual
    /// drop. Its weight contributes to a carrier, with no change in volume.
    pub(in crate::world) fn carried_weight(&self, world: &super::World<'_>) -> Result<u64> {
        let gear = self.carried_items();
        Ok(if gear.is_empty() {
            0
        } else {
            let mut probe = world.navigation_copy();
            let ids = probe.place_bn_stack(world.player(), gear)?;
            ids.into_iter().try_fold(0u64, |sum, id| {
                let item = probe.instance(id).context("missing contained BN gear")?;
                sum.checked_add(probe.dimensions(item).0)
                    .context("excessive BN cat gear weight")
            })?
        })
    }

    pub(in crate::world) fn carried_items(&self) -> &[StartingItem] {
        let excluded = usize::from(self.unweighed_attachments.unwrap_or_default());
        &self.items[..self.items.len().saturating_sub(excluded)]
    }

    pub(super) fn apply_spawn_form(
        &mut self,
        def: &crate::MonsterDefinition,
        data: &Catalog,
        named: bool,
    ) {
        self.kind.clone_from(&def.id);
        self.transform();
        self.cooldowns = def
            .tactics
            .available_with_projectiles(true, true, true)
            .filter_map(|(kind, timing)| (timing.cooldown > 0).then_some((*kind, timing.cooldown)))
            .collect();
        // As the other attacks, each one with a rule starts on cooldown.
        if named {
            let rows = def.tactics.declared.iter().filter_map(|(id, attack)| {
                let cooldown = crate::world::tactics::import_limit(data, def, attack, None)?;
                let row = SavedAttack {
                    cooldown,
                    off: false,
                    played: true,
                };
                Some((id.clone(), row))
            });
            self.named = rows.collect();
        }
    }

    pub(in crate::world) fn started_at(&self, point: Point) -> bool {
        self.position == point && self.spawn_center.is_none()
    }

    /// BN assigns both speed and HP to fragments of a blob. A small
    /// fragment can exceed the species' 40 HP but must be slower than a
    /// regular blob. Never infer this exception from a default speed.
    pub(super) fn fragment_health(&self, actor: &Monster<'_>) -> Option<u16> {
        let def = actor.definition?;
        self.speed.filter(|&s| {
            def.id == "mon_blob_small" && s < 50 && def.life.death_functions.contains("BLOBSPLIT")
        })
    }

    pub(super) fn valid(&self, position: Point, kind: &str, imported_effects: bool) -> bool {
        self.name.as_ref().map_or(true, |name| {
            !name.trim().is_empty() && name.len() <= 256 && !name.chars().any(char::is_control)
        }) && (self.pet.is_none() || self.mood.friendly)
            && (!(self.stay
                || self.docile
                || self.ai_waiting.is_some()
                || self.tied
                || self.leashed
                || self.led_by_leash)
                || self.mood.friendly)
            && (!self.led_by_leash || self.leashed)
            && (self.tied_index.is_none()
                || (self.mood.friendly
                    && (self.leashed || self.evolution.is_some_and(|e| e.effect_pet))))
            && self.valid_rope_slot()
            && self
                .ai_waiting
                .map_or(true, |n| (1..=i32::MAX as u32).contains(&n))
            && (!self.archived || self.spawn_center.is_none())
            && self.effects.is_some() == imported_effects
            && self.well_fed.map_or(true, |n| (1..=86400).contains(&n))
            && self.unweighed_attachments.map_or(true, |n| {
                (1..=2).contains(&n) && usize::from(n) <= self.items.len()
            })
            && self
                .tack_index
                .map_or(true, |i| i < self.carried_items().len())
            && self.effects.map_or(true, Shared::valid)
            && self.ecology.as_ref().map_or(true, ecology::Ecology::valid)
            && self.position == position
            && self.kind == kind
            && self.temporary_friendship.map_or(true, |seconds| {
                (1..=i32::MAX as u32).contains(&seconds)
                    && !self.mood.friendly
                    && !self.evolution.is_some_and(|e| e.effect_pet)
                    && self.pet_duration.is_none()
                    && self.paid_duration.is_none()
            })
            && self.credit < (u32::from(u16::MAX) + 1) * MOVES_PER_TURN
            && (self.move_debt == 0
                || self.credit == 0
                    && self.move_debt
                        <= u64::from(i32::MIN.unsigned_abs()) * u64::from(MOVES_PER_TURN))
            && (self.bleeding == 0) == (self.bleed_seconds == 0)
            && self.bleeding <= u16::from(u8::MAX)
            && self.bleed_seconds <= i32::MAX as u32
            && self.pursuit.as_ref().map_or(true, pursuit::Pursuit::valid)
            && self.cooldowns.values().all(|&v| v > 0)
            && clocks::valid_dormant(&self.dormant)
    }

    pub(super) fn apply(
        &self,
        actor: &mut Monster<'_>,
        data: &Catalog,
        clocks: bool,
        wave: Option<crate::Wave>,
    ) -> Result<()> {
        let def = actor.definition.context("missing BN monster definition")?;
        ensure!(
            self.training_level == 0
                || def
                    .pet_training
                    .as_ref()
                    .is_some_and(|p| self.training_level <= p.max_level),
            "invalid BN pet training level"
        );
        ensure!(
            self.pet.is_none()
                || def.animal_mount()
                || def.rideable_mech()
                    && self
                        .pet
                        .is_some_and(|p| !p.saddled && (!p.rider || self.battery_index.is_some())),
            "invalid BN animal mount"
        );
        self.validate_rope(data)?;
        self.validate_companion_gear(def, data)?;
        if let Some(index) = self.tack_index {
            let item = self.items.get(index).context("missing BN tack item")?;
            ensure!(
                item.count == 1
                    && item.container.is_none()
                    && item.contents.is_empty()
                    && item.magazine.is_none()
                    && item.ammo.is_none()
                    && item.gun_mods.is_empty()
                    && self.pet.map_or(true, |p| p.saddled)
                    && data
                        .item_definition(&item.id)
                        .is_some_and(|d| d.flags.contains("TACK") && !d.count_by_charges),
                "invalid BN tack item"
            );
        }
        let rules = data.injury_rules();
        ensure!(
            self.bleeding <= u16::from(rules.bleed_max_intensity)
                && (rules.bleed_max_seconds == 0 || self.bleed_seconds <= rules.bleed_max_seconds),
            "invalid BN monster bleeding"
        );
        for &kind in self.disabled.iter().chain(self.cooldowns.keys()) {
            let timing = def
                .tactics
                .timing(kind, true, true)
                .context("unknown BN monster attack")?;
            ensure!(
                self.cooldowns
                    .get(&kind)
                    .map_or(true, |&n| n <= timing.cooldown),
                "invalid BN monster attack clock"
            );
        }
        if let Some(states) = &self.conditions {
            states.apply(actor, data)?;
        }
        for (&kind, &seconds) in &self.cooldowns {
            actor.timers.start_cooldown(kind, seconds);
        }
        for (id, row) in &self.named {
            let attack = def
                .tactics
                .declared
                .get(id)
                .context("unknown BN monster attack")?;
            let wave_limit = if row.played {
                crate::world::tactics::import_limit(data, def, attack, wave)
            } else {
                None
            };
            let longest = if row.played {
                wave_limit
                    .or_else(|| crate::world::tactics::import_limit(data, def, attack, None))
                    .context("invalid BN monster attack clock")?
            } else {
                attack.cooldown.max(1)
            };
            ensure!(row.cooldown <= longest, "invalid BN monster attack clock");
            if row.played && wave_limit.is_some() {
                let ready_at = u64::from(row.cooldown) * u64::from(MOVES_PER_TURN);
                actor.import_named_attack(id, ready_at);
            }
        }
        ensure!(
            self.burning
                .map_or(true, |t| u64::from(t) <= MAX_FIRE && def.flammable()),
            "invalid BN monster fire"
        );
        actor.timers.burning_until = self.burning.map_or(0, |t| burn_moves(u64::from(t)));
        actor.timers.stunned_until = u64::from(self.stunned) * u64::from(MOVES_PER_TURN);
        actor.timers.down_until = u64::from(self.downed) * u64::from(MOVES_PER_TURN);
        actor.timers.sap_until = u64::from(self.sap) * u64::from(MOVES_PER_TURN);
        if let Some(speed) = self.speed {
            actor.stats.speed = speed;
        }
        actor.credit = u64::from(self.credit);
        actor.timers.move_debt = self.move_debt;
        actor.timers.friendly_until = self
            .temporary_friendship
            .map(|n| u64::from(n) * u64::from(MOVES_PER_TURN));
        if !self.guns.is_empty()
            || (!clocks
                && self.move_debt > 0
                && self.gait.is_none()
                && !self.mood.friendly
                && self.temporary_friendship.is_none())
        {
            let guns = data.monster_guns()?.for_kind(&def.id);
            ensure!(
                !guns.is_empty()
                    && !def.flags.contains("INTERIOR_AMMO")
                    && self.guns.iter().all(|(id, clock)| {
                        *clock != GunClock::default()
                            && guns.iter().any(|gun| gun.id == *id && clock.valid(gun, 0))
                    }),
                "invalid imported monster gun clock"
            );
            actor.timers.guns.clone_from(&self.guns);
        }
        ensure!(
            !self.docile || (self.mood.friendly && accepts_docile(def)),
            "invalid native docile order"
        );
        actor.timers.docile = self.docile;
        actor.bleeding = self.bleeding;
        actor.bleed_seconds = self.bleed_seconds;
        if self.no_extra_death_drops {
            actor.loot.clear();
            actor.held.clear();
        }
        actor.native = Some(std::sync::Arc::new(self.clone()));
        // The individual flags of the record count, so it must be in place.
        if let Some(movement) = self.gait {
            let can_dig = actor.has_monster_flag("CAN_DIG");
            movement.apply(actor, can_dig);
        }
        if let Some(pursuit) = &self.pursuit {
            pursuit.apply(actor);
        }
        Ok(())
    }

    /// BN `no_extra_death_drops`: only what the monster carries is left.
    pub(in crate::world) fn drops_nothing_more(&self) -> bool {
        self.no_extra_death_drops
    }

    /// The BN type of the saved record. A later monster::poly changes the
    /// actor's type, not this record.
    pub(in crate::world) fn kind(&self) -> &str {
        &self.kind
    }

    /// monster::poly resets species-dependent mood and attacks, but not
    /// allegiance, faction memory or the physical inventory.
    pub(in crate::world) fn transform(&mut self) {
        self.named.clear();
        self.mood.anger = None;
        self.mood.morale = None;
        self.mood.aggro_character = None;
        self.disabled.clear();
        self.guns.clear();
    }
}

#[cfg(test)]
mod named_tests {
    use super::*;
    use crate::catalog::AttackDeclaration;
    use crate::world::bn_save::nearby::{Budget, ImportLimit};
    use serde_json::json;

    /// One species that declares an attack with a rule (the test fuse of
    /// `world/tactics/named.rs`, cooldown 5) and one without a rule.
    fn data() -> &'static Catalog {
        static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        DATA.get_or_init(|| {
            let rows = json!([{"type":"MONSTER","id":"bomber","hp":8,"speed":100}]);
            let mut data = Catalog::from_json(&rows.to_string()).unwrap();
            for id in ["TEST_FUSE", "UNKNOWN"] {
                data.declare_attack(
                    "bomber",
                    AttackDeclaration {
                        id: id.into(),
                        actor: None,
                        cooldown: 5,
                        settings: json!({"reach":2}),
                    },
                );
            }
            data
        })
    }

    fn read(attack: &str, cooldown: i64, enabled: bool) -> (NativeMonster, BTreeSet<String>) {
        read_raw(json!({"special_attacks":{attack:{"cooldown":cooldown,"enabled":enabled}}}))
    }

    fn read_raw(raw: Value) -> (NativeMonster, BTreeSet<String>) {
        let raw: RawMonster = serde_json::from_value(raw).unwrap();
        let mut warnings = BTreeSet::new();
        let mut inventory = Inventory {
            data: data(),
            native_world: true,
            carriers_enabled: false,
            keep_resident_gear: false,
            vehicle_contents_enabled: false,
            flight_enabled: false,
            active_tools_enabled: false,
            emitters_enabled: false,
            suits_enabled: false,
            rebreathers_run: false,
            tailoring_enabled: false,
            import_state: false,
            runs_enabled: false,
            bags_enabled: false,
            ownership: false,
            traps_enabled: false,
            cataclysm: 0,
            turn: 100_000,
            warnings: &mut warnings,
            items: Budget::of(ImportLimit::WorldItems, 16),
            read: Budget::new(ImportLimit::ReadRecords),
            state_bytes: usize::MAX,
            parts: Inventory::part_room(),
            owner: None,
            shooting: false,
            carrier_scope: None,
            carrier_path: Vec::new(),
            carried: Vec::new(),
        };
        let state = raw
            .read("bomber", Point { x: 1, y: 0 }, 0, false, &mut inventory)
            .unwrap();
        (state, warnings)
    }

    /// The clocks of the live monster after the import, and whether the
    /// fuse counts as switched off.
    fn play(state: &NativeMonster) -> (Value, bool) {
        let def = data().monster_definition("bomber").unwrap();
        let mut actor = Monster::from_definition(0, Point { x: 1, y: 0 }, def);
        state
            .apply(&mut actor, data(), false, Some(crate::Wave::CURRENT))
            .unwrap();
        actor.native = Some(std::sync::Arc::new(state.clone()));
        let timers = serde_json::to_value(&actor.timers).unwrap();
        (
            timers["state"]["attacks"].clone(),
            state.named_off("TEST_FUSE"),
        )
    }

    /// Each saved clock of a named attack is read as BN leaves it: cut to the
    /// cooldown, a negative one as none, switched off kept, without a rule as
    /// a record only and an id that the species lacks dropped.
    #[test]
    fn named_clocks_of_a_save() {
        const SHORTENED: &str =
            "Some monster attack timers were shortened to the current attack period.";
        const RECORD: &str =
            "Timers of monster attacks without a CRT rule are kept as a record only.";
        const OMITTED: &str = "Unsupported monster attack timers were omitted.";
        let row = |cooldown, off, played| SavedAttack {
            cooldown,
            off,
            played,
        };
        let cases = [
            (
                "TEST_FUSE",
                3,
                true,
                Some(row(3, false, true)),
                None,
                json!({"TEST_FUSE":{"ready_at":300}}),
                false,
            ),
            (
                "TEST_FUSE",
                9,
                true,
                Some(row(5, false, true)),
                Some(SHORTENED),
                json!({"TEST_FUSE":{"ready_at":500}}),
                false,
            ),
            ("TEST_FUSE", -4, true, None, None, Value::Null, false),
            (
                "TEST_FUSE",
                -4,
                false,
                Some(row(0, true, true)),
                None,
                Value::Null,
                true,
            ),
            (
                "UNKNOWN",
                3,
                true,
                Some(row(3, false, false)),
                Some(RECORD),
                Value::Null,
                false,
            ),
            (
                "NOT_ITS_OWN",
                3,
                true,
                None,
                Some(OMITTED),
                Value::Null,
                false,
            ),
        ];
        for (id, cooldown, enabled, saved, warning, clocks, off) in cases {
            let (state, warnings) = read(id, cooldown, enabled);
            assert_eq!(state.named.get(id), saved.as_ref(), "{id} {cooldown}");
            assert_eq!(
                warnings.iter().map(String::as_str).next(),
                warning,
                "{id} {cooldown}"
            );
            assert_eq!(play(&state), (clocks, off), "{id} {cooldown}");
            let copy: NativeMonster =
                serde_json::from_value(serde_json::to_value(&state).unwrap()).unwrap();
            assert_eq!(copy, state);
        }
        // A change of species forgets the clocks, as monster::poly does.
        let (mut state, _) = read("TEST_FUSE", 3, false);
        state.transform();
        assert!(state.named.is_empty());
        assert!(serde_json::to_value(&state).unwrap().get("named").is_none());
    }

    /// A stored record that play cannot write is refused: empty, too long or
    /// of an attack that the species or the table does not have.
    #[test]
    fn impossible_named_clocks_are_refused() {
        let (state, _) = read("TEST_FUSE", 3, true);
        assert!(state.valid_named(true));
        assert!(!state.valid_named(false));
        let def = data().monster_definition("bomber").unwrap();
        for (id, cooldown, played) in [
            ("TEST_FUSE", 6, true),
            ("UNKNOWN", 6, false),
            ("UNKNOWN", 3, true),
            ("NOT_ITS_OWN", 3, false),
        ] {
            let mut forged = state.clone();
            forged.named = BTreeMap::from([(
                id.to_owned(),
                SavedAttack {
                    cooldown,
                    off: false,
                    played,
                },
            )]);
            let mut actor = Monster::from_definition(0, Point { x: 1, y: 0 }, def);
            assert!(
                forged
                    .apply(&mut actor, data(), false, Some(crate::Wave::CURRENT))
                    .is_err(),
                "{id} {cooldown}"
            );
        }
        let mut empty = state.clone();
        empty.named.insert("UNKNOWN".into(), SavedAttack::default());
        assert!(!empty.valid_named(true));
    }

    /// A queued spawn that grew starts the attacks with a rule on cooldown,
    /// in a game of this wave only.
    #[test]
    fn a_grown_queued_spawn_waits_for_its_attacks() {
        let def = data().monster_definition("bomber").unwrap();
        let (mut state, _) = read("TEST_FUSE", -1, true);
        state.apply_spawn_form(def, data(), true);
        let rows: Vec<_> = state.named.iter().collect();
        let full = SavedAttack {
            cooldown: 5,
            off: false,
            played: true,
        };
        assert_eq!(rows, [(&"TEST_FUSE".to_owned(), &full)]);
        state.apply_spawn_form(def, data(), false);
        assert!(state.named.is_empty());
    }

    /// A monster can dig by a flag of its own only. Its saved `underwater`
    /// then still means underground: BN counts individual flags
    /// (monster.cpp 1591-1594, 1648-1650).
    #[test]
    fn an_individual_digger_stays_underground() {
        let (state, _) = read_raw(json!({"underwater":true,"monster_flags":["CAN_DIG"]}));
        let def = data().monster_definition("bomber").unwrap();
        let mut actor = Monster::from_definition(0, Point { x: 1, y: 0 }, def);
        state
            .apply(&mut actor, data(), false, Some(crate::Wave::CURRENT))
            .unwrap();
        assert!(actor.timers.state.buried.is_some());
    }

    /// What: `import_limit` passes `wave` through `rule_in_wave` and
    /// `NativeMonster::apply` skips importing named attack clocks for rules
    /// inactive in older waves. Why: `#200` follow-up (`bn_save/monsters.rs:1402`).
    /// How: compare `import_limit` on `Wave::of_release("0.209.0")` vs
    /// `Wave::CURRENT` and run `NativeMonster::apply` with the older wave.
    #[test]
    fn import_limit_and_apply_filter_by_wave() {
        let def = data().monster_definition("bomber").unwrap();
        let attack = def.tactics.declared.get("TEST_FUSE").unwrap();
        let old = crate::Wave::of_release("0.209.0").unwrap();
        assert_eq!(
            crate::world::tactics::import_limit(data(), def, attack, Some(old)),
            None
        );
        assert_eq!(
            crate::world::tactics::import_limit(data(), def, attack, Some(crate::Wave::CURRENT)),
            Some(5)
        );
        let (state, _) = read("TEST_FUSE", 3, true);
        let mut actor = Monster::from_definition(0, Point { x: 1, y: 0 }, def);
        state.apply(&mut actor, data(), false, Some(old)).unwrap();
        assert!(actor.timers.state.attacks.is_none());
    }
}
