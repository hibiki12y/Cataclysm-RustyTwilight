//! Human hit point pools and the first-aid rules for a survivor without skill bonuses.

mod remedy;

pub use remedy::{Cauterize, Chance, Heal, Leavings, Splint, Strength};

use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use super::{positive, BandageStats, BodyPart};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct InjuryRules {
    base_hp: [u16; BodyPart::MAIN.len()],
    pub bleed_max_intensity: u8,
    pub bleed_increment: u8,
    pub bleed_decay_seconds: u32,
    /// Zero means uncapped. BN only decays intensity below a positive maximum duration.
    pub bleed_max_seconds: u32,
    treatment: Option<BandageTreatment>,
}

impl Default for InjuryRules {
    fn default() -> Self {
        Self {
            // body_part_type::base_hp. Small standalone fixtures can omit effects entirely.
            base_hp: [60; BodyPart::MAIN.len()],
            bleed_max_intensity: 3,
            bleed_increment: 1,
            bleed_decay_seconds: 120,
            bleed_max_seconds: 0,
            treatment: None,
        }
    }
}

impl InjuryRules {
    pub fn base_hp(&self, part: BodyPart) -> u16 {
        self.base_hp[part.main_index()]
    }

    /// Character::calc_all_parts_hp without mutations, skill boosts or enchantments.
    pub fn max_hp(&self, part: BodyPart, strength: u8) -> u16 {
        self.base_hp(part).saturating_add(u16::from(strength) * 3)
    }

    pub fn treatment(&self) -> Option<BandageTreatment> {
        self.treatment
    }
}

/// The heal actor's level sets duration. The effect then derives its own intensity.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct BandageTreatment {
    pub level: u16,
    pub move_cost: u32,
    pub bleed_percent: u8,
    pub bite_percent: u8,
    pub infect_percent: u8,
    pub duration_seconds: u32,
    head: u16,
    torso: u16,
    limb: u16,
    effect: Bandaged,
}

impl BandageTreatment {
    fn read(pack: BandageStats, action: &Value, effect: Bandaged) -> Result<Self> {
        // heal_actor computes defaults from the unrounded limb power, then
        // truncates each result when get_heal_value selects a body part.
        let power = |key: &str, default: f32| -> Result<f32> {
            let n = match action.get(key) {
                Some(value) => value.as_f64().with_context(|| format!("invalid {key}"))? as f32,
                None => default,
            };
            ensure!((0.0..=f32::from(u16::MAX)).contains(&n), "invalid {key}");
            Ok(n)
        };
        let chance = |key: &str| -> Result<u8> {
            let percent = power(key, 0.0)? * 100.0;
            ensure!(
                percent <= 100.0 && (percent - percent.round()).abs() < 0.0001,
                "invalid {key} probability for bandages"
            );
            Ok(percent.round() as u8)
        };
        let limb = power("limb_power", 0.0)?;
        let duration = effect.factor.saturating_mul(u32::from(pack.power));
        Ok(Self {
            level: pack.power,
            move_cost: pack.move_cost,
            bleed_percent: chance("bleed")?,
            bite_percent: chance("bite")?,
            infect_percent: chance("infect")?,
            duration_seconds: if effect.max_seconds == 0 {
                duration
            } else {
                duration.min(effect.max_seconds)
            },
            head: power("head_power", 0.8 * limb)? as u16,
            torso: power("torso_power", 1.5 * limb)? as u16,
            limb: limb as u16,
            effect,
        })
    }

    pub fn immediate(self, part: BodyPart) -> u16 {
        match part.main() {
            BodyPart::Head => self.head,
            BodyPart::Torso => self.torso,
            _ => self.limb,
        }
    }

    /// effect::set_duration includes the upper endpoint of each intensity tier.
    pub fn intensity(self, remaining_seconds: u32) -> u16 {
        if remaining_seconds == 0 {
            return 0;
        }
        let tiers = remaining_seconds / self.effect.factor;
        tiers.saturating_add(1).min(u32::from(self.effect.maximum)) as u16
    }

    /// Character::healing_rate_medicine for an awake, otherwise healthy survivor.
    /// Store hundredths of an HP per day so 75% on head and torso stays exact.
    pub fn healing_per_day_x100(self, part: BodyPart, remaining_seconds: u32) -> u32 {
        let effect = self.effect;
        let intensity = self.intensity(remaining_seconds).min(effect.effective);
        if intensity == 0 {
            return 0;
        }
        let percent = match part.main() {
            BodyPart::Head => effect.head.at(intensity),
            BodyPart::Torso => effect.torso.at(intensity),
            _ => 100,
        };
        effect.rate.at(intensity).saturating_mul(percent)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
struct Bandaged {
    factor: u32,
    max_seconds: u32,
    maximum: u16,
    effective: u16,
    rate: Modifier,
    head: Modifier,
    torso: Modifier,
}

impl Default for Bandaged {
    fn default() -> Self {
        Self {
            factor: 6 * 3600,
            max_seconds: 4 * 86400,
            maximum: 16,
            effective: 8,
            rate: Modifier {
                base: 1,
                scaling: 1,
            },
            head: Modifier {
                base: 75,
                scaling: 0,
            },
            torso: Modifier {
                base: 75,
                scaling: 0,
            },
        }
    }
}

/// The numbers of the two dressing effects. They are not part of
/// [`InjuryRules`], because older games bind those.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct DressingRules {
    bandaged: Bandaged,
    disinfected: Bandaged,
}

/// Seconds of one level of a dressing and its longest time. BN gives both
/// effects the same numbers.
impl DressingRules {
    pub fn duration(&self, level: i32, disinfect: bool) -> u32 {
        let effect = self.effect(disinfect);
        let level = u32::try_from(level).unwrap_or(0);
        let seconds = effect.factor.saturating_mul(level);
        match effect.max_seconds {
            0 => seconds,
            max => seconds.min(max),
        }
    }

    /// The longest time that a save can hold.
    pub fn max_seconds(&self, disinfect: bool) -> u32 {
        match self.effect(disinfect).max_seconds {
            0 => u32::MAX,
            max => max,
        }
    }

    /// The strength of an effect with this much time left.
    pub fn intensity(&self, disinfect: bool, seconds: u32) -> u32 {
        let effect = self.effect(disinfect);
        (seconds / effect.factor)
            .saturating_add(1)
            .min(u32::from(effect.maximum))
    }

    fn effect(&self, disinfect: bool) -> Bandaged {
        if disinfect {
            self.disinfected
        } else {
            self.bandaged
        }
    }

    fn one(&self, disinfect: bool, part: BodyPart, seconds: u32) -> u32 {
        let effect = self.effect(disinfect);
        let intensity = self
            .intensity(disinfect, seconds)
            .min(u32::from(effect.effective)) as u16;
        let percent = match part.main() {
            BodyPart::Head => effect.head.at(intensity),
            BodyPart::Torso => effect.torso.at(intensity),
            _ => 100,
        };
        effect.rate.at(intensity).saturating_mul(percent)
    }

    /// Hundredths of HP per day from the bandage and the disinfection on one
    /// part. A time of zero counts as the last second of the effect. Both
    /// together heal twice as fast as their sum.
    pub fn rate_x100(&self, part: BodyPart, bandage: Option<u32>, disinfect: Option<u32>) -> u32 {
        let of = |second, left: Option<u32>| left.map_or(0, |s| self.one(second, part, s));
        let sum = of(false, bandage).saturating_add(of(true, disinfect));
        if bandage.is_some() && disinfect.is_some() {
            sum.saturating_mul(2)
        } else {
            sum
        }
    }
}

fn seconds(value: &Value) -> Result<u32> {
    if let Some(n) = value.as_u64() {
        return u32::try_from(n).context("effect duration out of range");
    }
    let (amount, unit) = value
        .as_str()
        .and_then(|s| s.split_once(' '))
        .context("invalid effect duration")?;
    let factor = match unit {
        "s" | "second" | "seconds" => 1,
        "m" | "minute" | "minutes" => 60,
        "h" | "hour" | "hours" => 3600,
        "d" | "day" | "days" => 86400,
        _ => bail!("invalid effect duration unit {unit}"),
    };
    amount
        .parse::<u32>()?
        .checked_mul(factor)
        .context("effect duration out of range")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
struct Modifier {
    base: u16,
    scaling: u16,
}

impl Modifier {
    /// effect::get_amount uses the first entry for a character without resistance.
    fn read(record: &Value, key: &str) -> Result<Self> {
        let amount = |group: &str| {
            let Some(value) = record[group].get(key) else {
                return Ok(0);
            };
            value[0]
                .as_u64()
                .and_then(|v| u16::try_from(v).ok())
                .with_context(|| format!("invalid {group}.{key}"))
        };
        Ok(Self {
            base: amount("base_mods")?,
            scaling: amount("scaling_mods")?,
        })
    }

    fn at(self, intensity: u16) -> u32 {
        u32::from(self.base) + u32::from(intensity - 1) * u32::from(self.scaling)
    }
}

fn optional_count<T: TryFrom<u64> + Default>(record: &Value, key: &str) -> Result<T> {
    let Some(value) = record.get(key) else {
        return Ok(T::default());
    };
    value
        .as_u64()
        .and_then(|n| n.try_into().ok())
        .with_context(|| format!("invalid {key}"))
}

#[derive(Default)]
pub(super) struct Sources {
    pub(super) rules: InjuryRules,
    bandaged: Option<Bandaged>,
    disinfected: Option<Bandaged>,
    seen_bleed: bool,
    #[cfg(feature = "lua")]
    pub(super) damaged_soul: bool,
}

impl Sources {
    pub(super) fn add_part(&mut self, record: &Value) -> Result<()> {
        let Some(part) = record["id"].as_str().and_then(BodyPart::from_id) else {
            return Ok(());
        };
        if let Some(main) = record.get("main_part") {
            ensure!(
                main == part.main().id(),
                "unsupported main_part for {}",
                part.id()
            );
        }
        if part == BodyPart::Eyes {
            return Ok(());
        }
        if let Some(vital) = record.get("essential") {
            ensure!(
                vital == part.is_vital(),
                "unsupported essential flag for {}",
                part.id()
            );
        }
        if record.get("base_hp").is_some() {
            let base: u16 = positive(record, "base_hp")?;
            ensure!(
                base <= u16::MAX - 3 * 20,
                "base_hp too high for {}",
                part.id()
            );
            self.rules.base_hp[part.main_index()] = base;
        }
        Ok(())
    }

    pub(super) fn add_effect(&mut self, record: &Value) -> Result<()> {
        let duration = || record.get("max_duration").map_or(Ok(0), seconds);
        let maximum = || {
            if record.get("max_intensity").is_some() {
                positive(record, "max_intensity")
            } else {
                Ok(1_u16)
            }
        };
        match record["id"].as_str() {
            // Only the approved class menu can apply this exact BN effect.
            // An override with different costs must not unlock a free reset.
            #[cfg(feature = "lua")]
            Some("damaged_soul") => {
                self.damaged_soul = duration().ok() == Some(72 * 3600)
                    && record["morale"] == "morale_damaged_soul"
                    && record["base_mods"]
                        == serde_json::json!({
                            "str_mod":[-4],"dex_mod":[-4],"int_mod":[-4],"per_mod":[-4],
                            "speed_mod":[-25],"pain_amount":[2],"pain_max":[2],"pain_max_val":[100],"morale":[-20]
                        });
            }
            Some("bleed") => {
                ensure!(!self.seen_bleed, "duplicate bleed effect");
                self.seen_bleed = true;
                self.rules.bleed_max_intensity =
                    u8::try_from(maximum()?).context("invalid bleed max_intensity")?;
                self.rules.bleed_increment = optional_count(record, "int_add_val")?;
                self.rules.bleed_decay_seconds = optional_count(record, "int_decay_tick")?;
                self.rules.bleed_max_seconds = duration()?;
            }
            Some(id @ ("bandaged" | "disinfected")) => {
                let slot = if id == "bandaged" {
                    &self.bandaged
                } else {
                    &self.disinfected
                };
                ensure!(slot.is_none(), "duplicate {id} effect");
                let factor =
                    seconds(&record["int_dur_factor"]).context("dressing int_dur_factor")?;
                ensure!(factor > 0, "zero bandaged int_dur_factor");
                let maximum = maximum()?;
                let effective = match optional_count(record, "max_effective_intensity")? {
                    0 => maximum,
                    n => n,
                };
                let read = Bandaged {
                    factor,
                    max_seconds: duration()?,
                    maximum,
                    effective,
                    rate: Modifier::read(record, "healing_rate")?,
                    head: Modifier::read(record, "healing_head")?,
                    torso: Modifier::read(record, "healing_torso")?,
                };
                if id == "bandaged" {
                    self.bandaged = Some(read);
                } else {
                    self.disinfected = Some(read);
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn dressings(&self) -> DressingRules {
        DressingRules {
            bandaged: self.bandaged.unwrap_or_default(),
            disinfected: self.disinfected.unwrap_or_default(),
        }
    }

    /// Item inheritance is finalized after all effects have been collected.
    pub(super) fn add_treatment(&mut self, pack: BandageStats, action: &Value) -> Result<()> {
        self.rules.treatment = Some(BandageTreatment::read(
            pack,
            action,
            self.bandaged.unwrap_or_default(),
        )?);
        Ok(())
    }
}
