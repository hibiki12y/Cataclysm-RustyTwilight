//! Body temperature in hundredths of a degree Celsius. The
//! exposure counters are independent of the random streams used in combat.

use super::{ensure, Deserialize, FieldKind, Result, Serialize, World};
use crate::{BodyPart, DamageType, Direction};
use FieldKind::{Acid, ColdAir, Electricity, Fire, NuclearGas, Smoke, ToxicGas};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exposure {
    pub body_temp_centi_c: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<[super::BodyTemperature; 11]>,
    pub wetness: u8,
    pub radiation: u16,
    pub smoke: u16,
    pub poison: u16,
    /// BN's fungal infection costs ten speed, or five with POISRESIST.
    #[serde(default, skip_serializing_if = "no_infection")]
    pub fungal_penalty: u8,
}
fn no_infection(n: &u8) -> bool {
    *n == 0
}
impl Default for Exposure {
    fn default() -> Self {
        Self {
            body_temp_centi_c: 3700,
            parts: None,
            wetness: 0,
            radiation: 0,
            smoke: 0,
            poison: 0,
            fungal_penalty: 0,
        }
    }
}

impl Exposure {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            (if self.parts.is_some() {
                1500..=5500
            } else {
                2500..=4500
            })
            .contains(&self.body_temp_centi_c)
                && self.wetness <= 100
                && self.smoke <= 600
                && self.poison <= 600,
            "invalid exposure"
        );
        Ok(())
    }
    pub fn speed_penalty(&self) -> u32 {
        self.speed_penalty_with_radiation(true)
    }

    pub(in crate::world) fn speed_penalty_without_radiation(&self) -> u32 {
        self.speed_penalty_with_radiation(false)
    }

    fn speed_penalty_with_radiation(&self, include_radiation: bool) -> u32 {
        let thermal = self.regional_penalty().unwrap_or_else(|| {
            u32::from(self.body_temp_centi_c.abs_diff(3700)).saturating_sub(100) / 10
        });
        let radiation = if include_radiation {
            u32::from(self.radiation) / 20
        } else {
            0
        };
        (thermal
            + u32::from(self.smoke) / 20
            + u32::from(self.poison) / 10
            + radiation
            + u32::from(self.fungal_penalty))
        .min(70)
    }
}

/// What takes health without an attacker. The screen shows only the loss, so
/// a front end can ask for the cause.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnvironmentalHarm {
    Cold,
    Heat,
    Acid,
    Electricity,
    Smoke,
    Poison,
    Radiation,
    Drowning,
}

impl EnvironmentalHarm {
    pub const ALL: [Self; 8] = [
        Self::Cold,
        Self::Heat,
        Self::Acid,
        Self::Electricity,
        Self::Smoke,
        Self::Poison,
        Self::Radiation,
        Self::Drowning,
    ];

    pub(super) fn kind(self) -> DamageType {
        match self {
            Self::Cold => DamageType::Cold,
            Self::Heat => DamageType::Heat,
            Self::Acid => DamageType::Acid,
            Self::Electricity => DamageType::Electric,
            Self::Smoke | Self::Poison | Self::Radiation | Self::Drowning => DamageType::Biological,
        }
    }
}

/// Effective environmental resistance after damage, worn layers and mutations.
/// Compare mouth and eyes separately against the field's own thresholds.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct EnvironmentalProtection {
    pub mouth: u16,
    pub eyes: u16,
}

#[derive(Default)]
struct Gear {
    warmth: i32,
    waterproof: bool,
    gas_proof: bool,
    sealed: bool,
    heat: u16,
    filters: Vec<u64>,
    mouth: u16,
    eyes: u16,
}

impl World<'_> {
    fn climate_gear(&self) -> Gear {
        let mut gear = Gear::default();
        let fungal = self.fungal_infections_enabled();
        if fungal && self.has_mutation("SEESLEEP") {
            gear.eyes = 8;
        }
        for id in self.worn_armor_ids() {
            let kind = self.instance(id).expect("worn").kind;
            let Some(def) = self.item_definition(kind) else {
                continue;
            };
            let Some(stats) = self.armor_stats(kind) else {
                continue;
            };
            gear.gas_proof |= def.flags.contains("GAS_PROOF");
            let damage = self.armor_damage(id).unwrap_or(0);
            let mut filtered = None;
            if let Some((_, mask, filter)) = self.respirator(kind) {
                let mut protection = mask.environmental_protection(damage);
                if fungal && self.gas_mask(id).is_some_and(|m| m.active) {
                    protection = mask.environmental_protection_with(damage, filter);
                    filtered = Some(protection);
                    gear.filters.push(id);
                } else if !fungal
                    && filter > protection
                    && self.tool_charges(id).is_some_and(|n| n > 0)
                {
                    protection = filter;
                    filtered = Some(filter);
                    gear.filters.push(id);
                }
                gear.mouth = if fungal {
                    gear.mouth.saturating_add(protection)
                } else {
                    protection
                };
            }
            if self.hazard_fields_enabled() {
                if let Some(profile) = self.armor_profile(kind) {
                    let env = profile.environmental_protection(damage);
                    // Character::get_env_resist counts a helmet once, even
                    // when the same garment also lists the eyes explicitly.
                    if stats.covers(BodyPart::Eyes) || fungal && stats.covers(BodyPart::Head) {
                        gear.eyes = gear.eyes.saturating_add(filtered.unwrap_or(env));
                    }
                    if stats.suit_contact[2] {
                        gear.mouth = gear.mouth.saturating_add(env);
                    }
                }
            }
            let torso = stats.covers(BodyPart::Torso);
            let covered = BodyPart::MAIN
                .into_iter()
                .filter(|&part| stats.covers(part))
                .count() as i32;
            gear.warmth +=
                i32::from(self.garment_warmth(id, def)) * (covered + 2 * i32::from(torso)) / 8;
            if torso {
                gear.waterproof |= def.flags.contains("WATERPROOF");
                gear.sealed |= def.flags.contains("RAD_PROOF");
                if let Some(armor) = self.armor_profile(kind) {
                    gear.heat = gear.heat.saturating_add(self.modded_resistance(
                        id,
                        DamageType::Heat,
                        armor.resistance(DamageType::Heat, damage),
                    ));
                }
            }
        }
        if self.survival_implants() {
            // Not the eyes: the sealing of an eye implant counts on its own.
            gear.mouth = gear.mouth.saturating_add(self.implant_sealing_of("mouth"));
        }
        gear
    }

    /// The clothes of a survivor whose body has only one temperature.
    pub(super) fn whole_body_clothing(&self) -> super::ThermalClothing {
        let gear = self.climate_gear();
        super::ThermalClothing {
            warmth: gear.warmth,
            waterproof: gear.waterproof,
            wind_resist: 0,
        }
    }

    /// Protection of the mouth and the eyes, and whether a suit is gas proof.
    pub(super) fn breathing_guard(&self) -> (u16, u16, bool) {
        let gear = self.climate_gear();
        (gear.mouth, gear.eyes, gear.gas_proof)
    }

    /// Total speed penalty from exposure (thermal, smoke, poison, fungal, and
    /// radiation). Under [`crate::gates::SM_RADIATION_SPEED`] radiation uses
    /// BN's `irradiated` scaling from [`Self::radiation_stat_mods`] outside the
    /// 70-point legacy exposure cap; earlier waves keep legacy `rad / 20`.
    pub fn exposure_speed_penalty(&self) -> u32 {
        let Some(exposure) = self.exposure() else {
            return 0;
        };
        if self.in_wave(crate::gates::SM_RADIATION_SPEED) {
            exposure.speed_penalty_without_radiation()
                + self.radiation_stat_mods().speed.min(0).unsigned_abs()
        } else {
            exposure.speed_penalty()
        }
    }

    /// Use the same protection for the report, the weather panel and the next breath.
    pub fn environmental_protection(&self) -> Option<EnvironmentalProtection> {
        self.fungal_infections_enabled().then(|| {
            let gear = self.climate_gear();
            EnvironmentalProtection {
                mouth: gear.mouth,
                eyes: gear.eyes,
            }
        })
    }

    /// Visible exposure at the current square after deterministic barriers.
    /// Partial coverage rolls remain private until the next actual hit.
    pub fn field_exposure(&self, kind: FieldKind) -> u8 {
        let n = self.contact_intensity(kind);
        if n == 0 || !self.hazard_fields_enabled() {
            return n;
        }
        if kind == FieldKind::FungicidalGas {
            let gear = self.climate_gear();
            if gear.gas_proof && gear.mouth >= 15 && gear.eyes >= 15 {
                return 0;
            }
        }
        if matches!(kind, Smoke | ToxicGas | FieldKind::FungalHaze) {
            let gear = self.climate_gear();
            let rules = &self.map.catalog().climate.fields[&kind];
            if gear.mouth >= rules.protection && gear.eyes >= rules.eye_protection {
                return 0;
            }
        }
        if kind == NuclearGas && self.radiation_protection() == super::RadiationProtection::Immune {
            return 0;
        }
        n
    }

    /// The surroundings or the state of the body that took the most health
    /// during the last action. A loaded game no longer knows it.
    pub fn environmental_harm(&self) -> Option<EnvironmentalHarm> {
        let lost = &self.environment.as_ref()?.harm;
        EnvironmentalHarm::ALL
            .into_iter()
            .filter(|&harm| lost[harm as usize] > 0)
            .max_by_key(|&harm| lost[harm as usize])
    }

    pub(in crate::world) fn forget_environmental_harm(&mut self) {
        if let Some(e) = &mut self.environment {
            e.harm = Default::default();
        }
    }

    pub(in crate::world) fn note_environmental_harm(&mut self, harm: EnvironmentalHarm, lost: u16) {
        if let Some(e) = &mut self.environment {
            let total = &mut e.harm[harm as usize];
            *total = total.saturating_add(lost);
        }
    }

    /// Damage from the surroundings after every protection.
    pub(in crate::world) fn take_harm(&mut self, part: BodyPart, harm: EnvironmentalHarm, n: u16) {
        let before = self.damage_taken;
        if self.injuries.is_some() {
            self.receive_units(part, [(harm.kind(), n)], false);
        } else {
            self.receive_unshielded(part, n, super::super::InjuryKind::Bash);
            self.reset_aim();
        }
        let lost = self.damage_taken.saturating_sub(before);
        let total = &mut self.environment.as_mut().expect("enabled").harm[harm as usize];
        *total = total.saturating_add(lost);
    }

    fn environmental_damage(&mut self, harm: EnvironmentalHarm, n: u16) {
        let kind = harm.kind();
        let n = if self.natural_body() {
            let skin = self.mutation_resistance(crate::BodySite::Torso, kind);
            (f32::from(n) - skin).max(0.) as u16
        } else {
            n.saturating_sub(self.mutation_armor(kind))
        };
        if self.hp == 0 || n == 0 || self.hazard_immune(kind) {
            return;
        }
        self.take_harm(BodyPart::Torso, harm, n);
        if self.hp == 0 {
            self.running = false;
        }
    }

    pub(super) fn breathe(&mut self, second: u64) {
        let gear = self.climate_gear();
        let p = self.player;
        let hazards = self.hazard_fields_enabled();
        let smoke = self.contact_intensity(Smoke);
        let toxic = self.contact_intensity(ToxicGas);
        let fungal = hazards && self.field_at(p, FieldKind::FungalHaze) > 0;
        if fungal {
            self.fungal_contact(second, gear.mouth, gear.eyes);
        }
        let fungicide =
            self.fungal_infections_enabled() && self.field_at(p, FieldKind::FungicidalGas) > 0;
        if fungicide {
            self.fungicidal_gas_contact(second, gear.mouth);
        }
        let nuclear = self.field_at(p, NuclearGas);
        let fire = self.field_at(p, Fire);
        let shield = if nuclear > 0 && self.radiation_enabled() {
            self.radiation_protection()
        } else {
            Default::default()
        };
        let mut damage = 0;
        let mut cause = EnvironmentalHarm::Smoke;
        let rules = &self.map.catalog().climate.fields;
        let e = self.environment.as_mut().expect("enabled");
        let exp = &mut e.exposure;
        if smoke > 0 && gear.mouth < rules[&Smoke].protection {
            exp.smoke = (exp.smoke + u16::from(smoke)).min(600);
            if second % 10 == 0 {
                damage += u16::from(smoke);
            }
        }
        if toxic > 0 && gear.mouth < rules[&ToxicGas].protection {
            exp.poison = (exp.poison + 2 * u16::from(toxic)).min(600);
            if second % 5 == 0 {
                damage += 2 * u16::from(toxic);
                cause = EnvironmentalHarm::Poison;
            }
        }
        if nuclear > 0 && !gear.sealed && shield != super::RadiationProtection::Immune {
            let i = usize::from(nuclear - 1);
            let spec = &rules[&NuclearGas];
            let (lo, hi) = spec.burns[i];
            let mut incident = e.rolls.below(1 + u64::from(spec.radiation[i])) as u16;
            if shield == super::RadiationProtection::Resistant {
                if let Some(r) = &mut e.radiation {
                    incident = r.resisted(incident);
                }
            }
            exp.radiation = exp.radiation.saturating_add(incident);
            if hi > 0 {
                damage = damage.saturating_add(lo + e.rolls.below(1 + u64::from(hi - lo)) as u16);
                cause = EnvironmentalHarm::Radiation;
            }
        }
        if !gear.filters.is_empty() {
            if self.fungal_infections_enabled() {
                // The last charge protects this tick. BN counts each gas once,
                // regardless of intensity, before consuming at most one charge.
                let amount = self
                    .fields_at(p)
                    .map(|(kind, _)| u32::from(rules[&kind].gas_absorption))
                    .sum();
                for id in gear.filters {
                    self.absorb_gas(id, amount);
                }
            } else if (smoke > 0 || toxic > 0 || fungal || fungicide) && second % 10 == 0 {
                self.spend_tool_charges(gear.filters[0], 1);
            }
        }
        self.environmental_damage(cause, damage);
        if hazards {
            if self.hp > 0 {
                self.contact_fields(second);
            }
            return;
        }
        self.environmental_damage(
            EnvironmentalHarm::Acid,
            2 * u16::from(self.field_at(p, Acid)),
        );
        self.environmental_damage(
            EnvironmentalHarm::Electricity,
            2 * u16::from(self.field_at(p, Electricity)),
        );
        self.environmental_damage(
            EnvironmentalHarm::Heat,
            (u16::from(fire) * 4).saturating_sub(gear.heat),
        );
    }

    pub(super) fn thermal_tick(&mut self, second: u64) {
        let regional = self.thermoregulation_enabled();
        if self.hazard_fields_enabled()
            && !self.fungal_infections_enabled()
            && self.has_mutation("THRESH_MYCUS")
        {
            self.environment
                .as_mut()
                .expect("enabled")
                .exposure
                .fungal_penalty = 0;
        }
        if regional {
            self.body_climate_tick(second);
        }
        let gear = self.climate_gear();
        let indoors = self.sheltered(self.player);
        let local = self.terrain_temperature_c();
        let regulated = self.bionic_active("bio_climate");
        let heat = i32::from(self.implant_heat() / 10);
        let cold = [0, 6, 16, 20][usize::from(self.field_at(self.player, ColdAir))];
        let wet = self
            .map
            .at(self.player)
            .is_some_and(|c| c.terrain.flags.contains("SWIMMABLE"));
        let fire = Direction::ALL
            .into_iter()
            .filter_map(|d| self.player.neighbor(d))
            .chain([self.player])
            .map(|p| self.field_at(p, Fire))
            .max()
            .unwrap_or(0);
        let new_rad = self.in_wave(crate::gates::SM_RADIATION);
        let e = self.environment.as_mut().expect("enabled");
        let w = e.current.as_ref().expect("forecast");
        let exp = &mut e.exposure;
        if !regional {
            if wet && !gear.waterproof {
                exp.wetness = 100;
            } else if !indoors && w.rain && !gear.waterproof {
                exp.wetness = exp.wetness.saturating_add(w.precipitation * 2).min(100);
            } else {
                exp.wetness = exp.wetness.saturating_sub(1 + fire * 2);
            }
            let temp = w.temperature_c.round() as i32;
            let ambient = if let Some(local) = local {
                local.round() as i32
            } else if indoors {
                temp.clamp(-100, 100) / 2 + 10
            } else {
                temp.clamp(-100, 100) - i32::from(w.wind_kmh.min(80)) / 8
            };
            let feels = ambient - cold + gear.warmth.clamp(-40, 100) / 3 + i32::from(fire) * 8
                - i32::from(exp.wetness) / 8;
            let feels = if regulated { feels.clamp(9, 28) } else { feels } + heat;
            let target =
                (3700 + (feels - 9).min(0) * 11 + (feels - 28).max(0) * 18).clamp(2500, 4500);
            let delta = target - i32::from(exp.body_temp_centi_c);
            exp.body_temp_centi_c += (delta.signum() * ((delta.abs() + 29) / 30)) as i16;
        }
        exp.smoke = exp.smoke.saturating_sub(15);
        exp.poison = exp.poison.saturating_sub(10);
        if e.radiation.is_some() && second % 900 == 0 {
            exp.radiation = exp.radiation.min(2000);
        }
        if second % 3600 == 0 {
            exp.radiation = exp.radiation.saturating_sub(1);
        }
        let temp = exp.body_temp_centi_c;
        let legacy_rad = !new_rad && exp.radiation >= 100;
        let illness =
            u16::from(legacy_rad) + u16::from(exp.poison >= 30) + u16::from(exp.smoke >= 60);
        let cause = if legacy_rad {
            EnvironmentalHarm::Radiation
        } else if exp.poison >= 30 {
            EnvironmentalHarm::Poison
        } else {
            EnvironmentalHarm::Smoke
        };
        let acid = !indoors && w.acidic && !gear.waterproof;
        self.environmental_damage(cause, illness);
        if !regional && temp < 3500 {
            let before = self.damage_taken;
            self.environmental_damage(EnvironmentalHarm::Cold, 1 + (3500 - temp) as u16 / 100);
            if self.damage_taken > before {
                let news = crate::world::WorldNews::ColdHarm {
                    part: BodyPart::Torso,
                    frostbite: false,
                };
                if !self.has_news(&news) {
                    self.tell_news(news);
                }
            }
        }
        if !regional && temp > 4000 {
            self.environmental_damage(EnvironmentalHarm::Heat, 1 + (temp - 4000) as u16 / 100);
        }
        if acid {
            self.environmental_damage(EnvironmentalHarm::Acid, 1);
        }
    }
}
