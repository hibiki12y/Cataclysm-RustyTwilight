//! The parameters of the `heal` and `cauterize` actions of BN and of a splint.
//! No world is needed here, so residents can use these rules later.

use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::EffectDose;

/// A value at each first aid level 0 to 10, already cut to a whole number.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Strength(pub [i32; 11]);

impl Strength {
    pub fn at(self, level: u8) -> i32 {
        self.0[usize::from(level.min(10))]
    }

    fn each(value: impl Fn(f32) -> f32) -> Self {
        let mut all = [0; 11];
        for (level, v) in all.iter_mut().enumerate() {
            *v = value(level as f32) as i32;
        }
        Self(all)
    }

    /// get_heal_value cuts the base to a whole number before it adds the
    /// scaling, and adds it only to a positive base.
    pub(super) fn healing(base: f32, scaling: f32) -> Self {
        let base = base.trunc();
        Self::each(|level| {
            if base > 0. {
                base + scaling * level
            } else {
                base
            }
        })
    }

    /// The dressing levels do not cut the base. No power, no level.
    pub(super) fn dressing(power: f32, scaling: f32) -> Self {
        Self::each(|level| {
            if power > 0. {
                power + scaling * level
            } else {
                0.
            }
        })
    }

    pub(crate) fn any(self) -> bool {
        self.0.iter().any(|&n| n != 0)
    }
}

/// A chance of one of the three wounds.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Chance {
    /// For the draw, at most one million.
    pub ppm: u32,
    /// Thousandths of first aid practice. BN counts the raw chance.
    pub practice: i32,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Leavings {
    pub id: String,
    pub quantity: u16,
    pub charges: u32,
    pub flags: Vec<String>,
}

/// BN `heal_actor`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Heal {
    /// BN checks the raw powers before truncating them for HP restoration.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub harmful: bool,
    pub moves: u32,
    pub bandage: Strength,
    pub disinfect: Strength,
    pub head: Strength,
    pub torso: Strength,
    pub limb: Strength,
    pub bleed: Chance,
    pub bite: Chance,
    pub infect: Chance,
    /// Thousandths of practice from the limb healing.
    pub limb_practice: i32,
    pub effects: Vec<EffectDose>,
    pub leaves: Option<Leavings>,
}

impl Heal {
    /// Whether the item treats a part that only lacks health.
    pub fn mends(&self) -> bool {
        [
            self.head,
            self.torso,
            self.limb,
            self.bandage,
            self.disinfect,
        ]
        .into_iter()
        .any(Strength::any)
    }

    pub(crate) fn read(value: &Value) -> Result<Self> {
        let number = |key: &str, default: f32| -> Result<f32> {
            let n = match value.get(key) {
                Some(v) => v.as_f64().with_context(|| format!("invalid {key}"))? as f32,
                None => default,
            };
            ensure!(n.is_finite() && n.abs() <= 1e6, "invalid {key}");
            Ok(n)
        };
        let chance = |key: &str, factor: f32| -> Result<Chance> {
            let p = number(key, 0.)?;
            ensure!(p >= 0., "negative {key}");
            Ok(Chance {
                ppm: (f64::from(p.min(1.)) * 1e6).round() as u32,
                practice: (p * factor * 1000.).round() as i32,
            })
        };
        let bandage = number("bandages_power", 0.)?;
        let disinfect = number("disinfectant_power", 0.)?;
        let limb = number("limb_power", 0.)?;
        let head = number("head_power", 0.8 * limb)?;
        let torso = number("torso_power", 1.5 * limb)?;
        let limb_scaling = number("limb_scaling", 0.25 * limb)?;
        let scaled = |own: f32| {
            if limb < 0.0001 {
                0.
            } else {
                limb_scaling / limb * own
            }
        };
        match value.get("long_action") {
            None => {}
            Some(Value::Bool(false)) => {}
            Some(Value::Bool(true)) => bail!("long healing actions are not supported"),
            Some(_) => bail!("invalid long_action"),
        }
        let moves = value["move_cost"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .context("invalid move_cost")?;
        let effects = match value.get("effects") {
            None => Vec::new(),
            Some(list) => list
                .as_array()
                .context("invalid effects")?
                .iter()
                .map(EffectDose::read)
                .collect::<Result<_>>()?,
        };
        ensure!(
            effects.iter().all(|e| !e.permanent),
            "a permanent effect is not supported"
        );
        let leaves = value.get("used_up_item").map(Leavings::read).transpose()?;
        Ok(Self {
            harmful: [head, torso, limb].into_iter().any(|power| power < 0.),
            moves,
            bandage: Strength::dressing(bandage, number("bandages_scaling", 0.25 * bandage)?),
            disinfect: Strength::dressing(
                disinfect,
                number("disinfectant_scaling", 0.25 * disinfect)?,
            ),
            head: Strength::healing(head, number("head_scaling", scaled(head))?),
            torso: Strength::healing(torso, number("torso_scaling", scaled(torso))?),
            limb: Strength::healing(limb, limb_scaling),
            bleed: chance("bleed", 3.)?,
            bite: chance("bite", 3.)?,
            infect: chance("infect", 10.)?,
            limb_practice: (limb * 3000.).round() as i32,
            effects,
            leaves,
        })
    }
}

impl Leavings {
    fn read(value: &Value) -> Result<Self> {
        if let Some(id) = value.as_str() {
            return Ok(Self {
                id: id.to_owned(),
                quantity: 1,
                charges: 1,
                flags: Vec::new(),
            });
        }
        let number = |key: &str| match value.get(key) {
            None => Ok(1),
            Some(v) => v.as_u64().with_context(|| format!("invalid {key}")),
        };
        let quantity = number("quantity")?;
        ensure!(quantity <= 100, "too many used up items");
        let flags: Vec<String> = match value.get("flags") {
            None => Vec::new(),
            Some(v) => serde_json::from_value(v.clone()).context("invalid flags")?,
        };
        ensure!(flags.is_empty(), "flags of used up items are not supported");
        Ok(Self {
            id: value["id"]
                .as_str()
                .context("invalid used_up_item")?
                .to_owned(),
            quantity: quantity as u16,
            charges: u32::try_from(number("charges")?).context("invalid charges")?,
            flags,
        })
    }
}

/// BN `cauterize_actor`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Cauterize {
    /// None takes the charges of one use of the tool.
    pub cost: Option<u32>,
    pub flame: bool,
}

impl Cauterize {
    pub(crate) fn read(value: &Value) -> Result<Self> {
        let cost = match value.get("cost") {
            None => None,
            Some(v) => u32::try_from(v.as_i64().context("invalid cost")?).ok(),
        };
        let flame = match value.get("flame") {
            None => true,
            Some(v) => v.as_bool().context("invalid flame")?,
        };
        Ok(Self { cost, flame })
    }
}

/// A garment with the flag SPLINT that covers one arm or one leg.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Splint {
    pub arm: bool,
    pub encumbrance: u16,
}

impl Splint {
    pub(crate) fn read(record: &Value) -> Option<Self> {
        let names: Vec<&str> = match &record["covers"] {
            Value::String(name) => vec![name],
            Value::Array(list) => list.iter().map(Value::as_str).collect::<Option<_>>()?,
            _ => return None,
        };
        let all = |of: [&str; 3]| !names.is_empty() && names.iter().all(|n| of.contains(n));
        let arm = if all(["arm_either", "arm_l", "arm_r"]) {
            true
        } else if all(["leg_either", "leg_l", "leg_r"]) {
            false
        } else {
            return None;
        };
        let encumbrance = record["encumbrance"].as_u64().unwrap_or(0);
        Some(Self {
            arm,
            encumbrance: u16::try_from(encumbrance).ok()?,
        })
    }
}
