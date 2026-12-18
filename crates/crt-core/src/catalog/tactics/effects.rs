//! The monster_attack table may load after its users. Resolve names only
//! after inheritance, deletion and per-monster replacements are complete.
use super::{AttackTiming, Catalog, Fingerprint, SpecialAttack, Tactics};
use crate::{BodyPart, DamageUnit};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) enum Affliction {
    Bleed,
    Down,
    Poison,
    Weaken,
    Unsteady,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct AttackProfile {
    pub(crate) timing: AttackTiming,
    pub(crate) range: [u16; 2],
    pub(crate) consider: [u16; 2],
    pub(crate) requires_grab: bool,
    pub(crate) force: u16,
    pub(crate) accuracy: Option<u16>,
    pub(crate) parts: Vec<(BodyPart, u16)>,
    pub(crate) damage: Vec<DamageUnit>,
    pub(crate) armor_percent: u16,
    pub(crate) scale: [u16; 2],
    pub(crate) effects: Vec<(Affliction, u16, u8)>,
}

fn body(name: &str) -> Option<BodyPart> {
    match name {
        "foot_l" => Some(BodyPart::LegL),
        "foot_r" => Some(BodyPart::LegR),
        "hand_l" => Some(BodyPart::ArmL),
        "hand_r" => Some(BodyPart::ArmR),
        "mouth" => Some(BodyPart::Head),
        _ => serde_json::from_value(Value::String(name.into())).ok(),
    }
}
fn percent(v: &Value, default: f64) -> Result<u16> {
    let scale = v.as_f64().unwrap_or(default);
    ensure!((0.0..=10.0).contains(&scale), "invalid attack multiplier");
    Ok((scale * 100.).round() as u16)
}
impl AttackProfile {
    fn read(kind: SpecialAttack, row: &Value) -> Result<Option<Self>> {
        use SpecialAttack::*;
        let (period, cost, min, max) = match kind {
            Leap => (5, 150, 1, 5),
            Lunge => (5, 100, 1, 4),
            RangedPull => (10, 150, 2, 3),
            GrabDrag => (7, 100, 1, 1),
            Tazer => (5, 200, 1, 1),
            Boomer => (10, 250, 1, 3),
            ShriekStun => (10, 0, 1, 4),
            _ if row["attack_type"] == "melee" || row["type"] == "melee" => (10, 100, 1, 1),
            _ => return Ok(None),
        };
        let number = |key: &str, d: u64| -> Result<u16> {
            u16::try_from(row[key].as_u64().unwrap_or(d)).with_context(|| format!("invalid {key}"))
        };
        let range = [number("min_range", min)?, number("max_range", max)?];
        let consider = [
            number("min_consider_range", 0)?,
            number("max_consider_range", 200)?,
        ];
        ensure!(
            range[0] <= range[1] && range[1] <= 32 && consider[0] <= consider[1],
            "invalid attack reach"
        );
        let scale = [
            percent(&row["min_mul"], 0.5)?,
            percent(&row["max_mul"], 1.)?,
        ];
        ensure!(scale[0] <= scale[1], "invalid attack damage range");
        let timing = AttackTiming {
            cooldown: u32::try_from(row["cooldown"].as_u64().unwrap_or(period))?.max(1),
            cost: number("move_cost", cost)?,
        };
        // A zero-cost leap is explicitly used by BN's giant frogs. Cooldown
        // is always positive, so it cannot loop within one actor turn.
        ensure!(
            timing.cost > 0 || matches!(kind, Leap | ShriekStun),
            "zero-cost attack"
        );
        let mut parts = Vec::new();
        for p in row["body_parts"].as_array().into_iter().flatten() {
            if let Some(part) = p[0].as_str().and_then(body) {
                let weight = u16::try_from(p[1].as_u64().unwrap_or(0))?;
                if weight > 0 {
                    parts.push((part, weight));
                }
            }
        }
        let mut effects = Vec::new();
        for effect in row["effects"].as_array().into_iter().flatten() {
            let k = match effect["id"].as_str() {
                Some("bleed") => Affliction::Bleed,
                Some("downed") => Affliction::Down,
                Some("venom_weaken") => Affliction::Weaken,
                Some("poison") => Affliction::Poison,
                Some("bouldering") => Affliction::Unsteady,
                _ => continue,
            };
            let chance = u8::try_from(effect["chance"].as_u64().unwrap_or(100))?;
            let time = u16::try_from(effect["duration"].as_u64().unwrap_or(1))?;
            ensure!(chance <= 100 && time > 0, "invalid contact effect");
            effects.push((k, time, chance));
        }
        let raw = &row["damage_max_instance"];
        let damage = if raw.is_array() {
            serde_json::from_value(raw.clone())?
        } else if raw.is_object() {
            vec![serde_json::from_value(raw.clone())?]
        } else {
            vec![]
        };
        let first = raw.as_array().and_then(|a| a.first()).unwrap_or(raw);
        let armor_percent = percent(&first["armor_multiplier"], 1.)?;
        let accuracy = row["accuracy"].as_u64().map(u16::try_from).transpose()?;
        Ok(Some(Self {
            timing,
            range,
            consider,
            scale,
            parts,
            damage,
            armor_percent,
            effects,
            requires_grab: row["requires_grab"].as_bool().unwrap_or(false),
            force: number("throw_strength", 0)?,
            accuracy,
        }))
    }
}

impl Tactics {
    pub(in crate::catalog) fn resolve_profiles(
        &mut self,
        defs: &BTreeMap<String, Value>,
    ) -> Result<()> {
        for (kind, raw) in std::mem::take(&mut self.pending) {
            let name = raw
                .as_str()
                .or_else(|| raw["id"].as_str())
                .or_else(|| raw[0].as_str());
            let mut row = name
                .and_then(|id| defs.get(id))
                .cloned()
                .unwrap_or_else(|| serde_json::json!({}));
            if let Some(obj) = raw.as_object() {
                row.as_object_mut()
                    .context("invalid attack table")?
                    .extend(obj.clone());
            } else if let Some(time) = raw.as_array().and_then(|a| a.get(1)) {
                row["cooldown"] = time.clone();
            }
            if let Some(profile) = AttackProfile::read(kind, &row)? {
                self.profiles.insert(kind, profile);
            }
        }
        Ok(())
    }
}
impl Catalog {
    pub(crate) fn combat_effects_hash(&self) -> Result<u64> {
        let mut hash = Fingerprint::new();
        for def in self
            .monster_definitions()
            .filter(|d| !d.tactics.profiles.is_empty())
        {
            hash.record(&(&def.id, &def.tactics.profiles))?;
        }
        for style in self.martial_styles() {
            hash.record(&(&style.id, &style.buffs))?;
        }
        Ok(hash.finish())
    }
}
