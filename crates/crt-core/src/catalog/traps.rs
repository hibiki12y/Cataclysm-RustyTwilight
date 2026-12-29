//! BN trap definitions and the two distinct item lists used by disarm and trigger.
use super::{optional, Catalog};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// BN place_trap_actor loads a separate cost and reward for each placement mode.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct TrapSetup {
    pub trap: String,
    #[serde(default = "setup_moves")]
    pub moves: u32,
    #[serde(default)]
    pub practice: u32,
    /// What BN says when the trap is set. Not part of the rules.
    #[serde(default, skip_serializing)]
    pub done_message: String,
}

fn setup_moves() -> u32 {
    100
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct TrapTool {
    #[serde(flatten)]
    pub surface: TrapSetup,
    pub bury: Option<TrapSetup>,
    /// Not part of the rules.
    #[serde(default, skip_serializing)]
    pub bury_question: String,
    #[serde(default)]
    pub allow_underwater: bool,
    #[serde(default)]
    pub allow_under_player: bool,
    #[serde(default)]
    pub needs_solid_neighbor: bool,
    pub needs_neighbor_terrain: Option<String>,
    pub outer_layer_trap: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Trap {
    pub id: String,
    pub name: String,
    pub symbol: char,
    pub action: String,
    pub visibility: i32,
    pub avoidance: u32,
    pub difficulty: u16,
    #[serde(default)]
    pub benign: bool,
    #[serde(default)]
    pub always_invisible: bool,
    #[serde(default)]
    pub remove_on_trigger: bool,
    #[serde(default)]
    pub trap_radius: u8,
    #[serde(default, deserialize_with = "drops")]
    pub drops: Vec<TrapDrop>,
    #[serde(default, deserialize_with = "drops")]
    pub trigger_items: Vec<TrapDrop>,
    #[serde(default)]
    pub spell_data: Option<Value>,
    // This data has a separate digest. Older foot-only campaigns still
    // regenerate their original trap fingerprints.
    #[serde(default, skip_serializing)]
    pub vehicle_data: Option<VehicleTrap>,
    #[serde(default, skip_serializing)]
    pub comfort: i16,
    /// Warmth of a bed, in units of 2 mC.
    #[serde(default, rename = "floor_bedding_warmth", skip_serializing)]
    pub bedding_warmth: i32,
    #[serde(default, skip_serializing)]
    pub funnel_radius: u16,
}

/// BN vehicle_handle_trap_data. A wheel has its own damage and drop rules,
/// independent of the action that would fire under a character's foot.
#[derive(Debug, Deserialize, Serialize)]
pub struct VehicleTrap {
    #[serde(default)]
    pub remove_trap: bool,
    #[serde(default)]
    pub do_explosion: bool,
    #[serde(default)]
    pub is_falling: bool,
    #[serde(default = "always")]
    pub chance: u8,
    #[serde(default)]
    pub damage: u16,
    #[serde(default)]
    pub shrapnel: u16,
    #[serde(default, deserialize_with = "volume")]
    pub sound_volume: u8,
    #[serde(default)]
    pub spawn_items: Vec<WheelDrop>,
    pub set_trap: Option<String>,
}

fn always() -> u8 {
    100
}

fn volume<'de, D: serde::Deserializer<'de>>(de: D) -> Result<u8, D::Error> {
    let raw = Value::deserialize(de)?;
    match raw.as_str() {
        Some(v) => v.strip_suffix("dB").and_then(|s| s.trim().parse().ok()),
        None => raw.as_u64().and_then(|n| n.try_into().ok()),
    }
    .ok_or_else(|| serde::de::Error::custom("invalid wheel sound volume"))
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum WheelDrop {
    Id(String),
    Count { id: String, chance: f64 },
}
impl WheelDrop {
    pub fn contents(&self) -> (&str, f64) {
        match self {
            Self::Id(id) => (id, 1.0),
            Self::Count { id, chance } => (id, *chance),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TrapDrop {
    pub item: String,
    #[serde(default = "one")]
    pub quantity: u16,
    #[serde(default = "one")]
    pub charges: u16,
}

fn one() -> u16 {
    1
}

fn drops<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Vec<TrapDrop>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Id(String),
        Full(TrapDrop),
    }
    let rows = Vec::<Entry>::deserialize(de)?;
    let mut remaining = 256_u16;
    rows.into_iter()
        .map(|row| {
            let drop = match row {
                Entry::Id(item) => TrapDrop {
                    item,
                    quantity: 1,
                    charges: 1,
                },
                Entry::Full(d) => d,
            };
            if drop.quantity == 0 || drop.charges == 0 || !valid(&drop.item) {
                return Err(serde::de::Error::custom("invalid trap component"));
            }
            remaining = remaining
                .checked_sub(drop.quantity)
                .ok_or_else(|| serde::de::Error::custom("too many trap components"))?;
            Ok(drop)
        })
        .collect()
}

fn valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
}

pub(super) fn resolve(rows: BTreeMap<String, Value>) -> Result<BTreeMap<String, Trap>> {
    let mut traps = BTreeMap::new();
    for (id, mut row) in optional::inherit(rows, optional::fill_missing)? {
        if row.get("abstract").is_some() {
            continue;
        }
        if let Some(name) = row["name"].get("str").or_else(|| row["name"].get("str_sp")) {
            row["name"] = name.clone();
        }
        let trap: Trap = serde_json::from_value(row).with_context(|| format!("trap {id}"))?;
        ensure!(
            valid(&id)
                && valid(&trap.action)
                && !trap.symbol.is_control()
                && (-1..=100_000).contains(&trap.visibility)
                && trap.avoidance <= 100_000
                && trap.trap_radius <= 12,
            "invalid trap {id}"
        );
        if let Some(v) = &trap.vehicle_data {
            ensure!(
                v.chance <= 100
                    && v.set_trap
                        .as_deref()
                        .map_or(true, |next| valid(next) && next != id)
                    && v.spawn_items.len() <= 256
                    && v.spawn_items.iter().all(|it| {
                        let (id, n) = it.contents();
                        valid(id) && (0.0..=256.0).contains(&n)
                    })
                    && v.spawn_items
                        .iter()
                        .map(|it| it.contents().1.ceil() as u32)
                        .sum::<u32>()
                        <= 256,
                "invalid wheel action for {id}"
            );
        }
        traps.insert(id, trap);
    }
    Ok(traps)
}

impl Catalog {
    pub fn trap(&self, id: &str) -> Option<&Trap> {
        self.traps.get(id)
    }

    pub fn traps(&self) -> impl ExactSizeIterator<Item = &Trap> {
        self.traps.values()
    }
}
