//! Firearms, projectiles and thrown items. Keep the signed gun
//! modifiers separate from ammunition until the player chooses a load.

mod damage;
mod effects;
mod energy;
mod incendiaries;
mod load;
mod modes;
mod modifications;
mod payloads;
mod pulses;
mod traits;
pub(crate) use effects::{Fields as AmmoFields, Spread};
pub use incendiaries::ThrownTool;
pub(crate) use modifications::GunModRules;
pub use modifications::{AuxiliaryGun, GunModError, GunModStats, GunModWear};
pub(crate) use payloads::{flash_rows, FlashRow, FLASH_RANGE};
pub use payloads::{Flash, GasCloud, Payload, PayloadTool};
pub use pulses::{PulseRadii, PulseTool};
pub(crate) use traits::{bursts_at, BlastTraits, Burst, Cookoff};

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::{Catalog, DamageType, DamageUnit, ItemDefinition};
use crate::Item;
use damage::Impact;
pub(crate) use energy::{Disabling, Energy, FlightTags, Tire};
pub(super) use load::{Items, Rules, Slot};

/// Values used by ranged::handle_gun_damage. Durability determines the
/// probability of mechanical failure separately from the item's wear tier.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct GunReliability {
    pub durability: u8,
    pub blackpowder_tolerance: u16,
    pub min_cycle_recoil: i32,
    pub chamber_spent: bool,
    pub never_jams: bool,
    pub primitive: bool,
    pub non_fouling: bool,
    pub waterproof: bool,
    pub underwater: bool,
    pub(crate) effects: FiringEffects,
}

/// An effect that BN names in the text of a round.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AmmoTrait {
    Recycled,
    Blackpowder,
    NeverMisfires,
    Incendiary,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct FiringEffects {
    pub(crate) recycled: bool,
    pub(crate) blackpowder: bool,
    pub(crate) non_fouling: bool,
    /// NEVER_MISFIRES, which BN only writes in the text of the round.
    #[serde(skip)]
    pub(crate) never_misfires: bool,
    #[serde(skip)]
    pub(crate) skips_mod_wear: bool,
    #[serde(skip)]
    pub(crate) flight: FlightTags,
    // The grading facts. `item_rules` records them, so released campaigns
    // that hash this struct do not change.
    #[serde(skip)]
    pub(crate) nogib: bool,
    #[serde(skip)]
    pub(crate) no_damage: bool,
    /// WIDE, SHOT or BOUNCE.
    #[serde(skip)]
    pub(crate) wide: bool,
    /// BOUNCE: the built-in gun goes on to another creature.
    #[serde(skip)]
    pub(crate) bounces: bool,
}

impl FiringEffects {
    /// NOGIB, NO_DAMAGE and whether the projectile is wide.
    pub(crate) fn grading(self) -> (bool, bool, bool) {
        (self.nogib, self.no_damage, self.wide)
    }

    fn from_tags(tags: &BTreeSet<String>) -> Self {
        Self {
            recycled: tags.contains("RECYCLED"),
            blackpowder: tags.contains("BLACKPOWDER"),
            non_fouling: tags.contains("NON_FOULING"),
            never_misfires: tags.contains("NEVER_MISFIRES"),
            skips_mod_wear: ["LASER", "PLASMA", "EMP"]
                .iter()
                .any(|&key| tags.contains(key)),
            flight: FlightTags::from_tags(tags),
            nogib: tags.contains("NOGIB"),
            no_damage: tags.contains("NO_DAMAGE"),
            wide: ["WIDE", "SHOT", "BOUNCE"]
                .iter()
                .any(|&key| tags.contains(key)),
            bounces: tags.contains("BOUNCE"),
        }
    }
}

/// Properties of the unloaded weapon. A revolver can list speedloaders and
/// still have an integral magazine. Magazine ids always use BN's string keys.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GunStats {
    #[serde(skip)]
    pub(crate) default_magazine: Option<String>,
    #[serde(skip)]
    pub(crate) default_ammo: Option<String>,
    pub skill: String,
    pub ammo_types: BTreeSet<String>,
    pub magazines: BTreeMap<String, BTreeSet<String>>,
    pub clip_size: u16,
    pub ammo_to_fire: u16,
    pub reload_time: u32,
    pub reload_one: bool,
    pub reload_and_shoot: bool,
    pub magazine_well_ml: u64,
    pub min_strength: u8,
    pub str_draw: bool,
    pub str_reload: bool,
    pub sight_dispersion: u16,
    /// Untrained attack cost, before drawing an arrow or paying to aim.
    pub fire_time: u32,
    /// Ballistic modes supplied by the weapon and its fitted parts.
    #[serde(skip)]
    pub modes: BTreeMap<String, u16>,
    #[serde(skip)]
    pub(crate) attack_time: (u32, u32),
    #[serde(skip)]
    pub(crate) mounts: modifications::Mounts,
    #[serde(skip)]
    pub reliability: GunReliability,
    /// Pre-reliability saves used only the top-level durability field.
    #[serde(skip)]
    pub(crate) legacy_durability: u8,
    #[serde(skip)]
    pub(crate) fields: effects::Fields,
    #[serde(skip)]
    pub(crate) wear_dispersion: i32,
    #[serde(skip)]
    pub(crate) wear_level: i8,
    pub(crate) handling: i32,
    /// The gun's own part of the loudness of a shot, in dB.
    #[serde(skip)]
    pub(crate) loudness: i32,
    divider: f64,
    projectile: Projectile,
}

impl GunStats {
    /// Range and damage of a gun that shoots no cartridge, as the built-in
    /// guns of implants do.
    pub(crate) fn own_shot(&self) -> (u16, Vec<DamageUnit>) {
        let units = self.projectile.damage.iter().map(|d| DamageUnit {
            kind: d.kind,
            amount: d.amount.max(0.) as u16,
            penetration: d.penetration.max(0.) as u16,
        });
        (
            self.projectile.range.clamp(0, i32::from(u16::MAX)) as u16,
            units.collect(),
        )
    }

    /// Apply imported per-item ranged bonuses (`I20`).
    pub(crate) fn apply_item_bonuses(&mut self, bonuses: &crate::character::ItemBonuses) {
        self.projectile.range = self.projectile.range.saturating_add(bonuses.range).max(0);
        self.projectile.dispersion = self
            .projectile
            .dispersion
            .saturating_add(bonuses.dispersion)
            .max(0);
        self.projectile.recoil = self.projectile.recoil.saturating_add(bonuses.recoil).max(0);
        if bonuses.ranged_damage != 0 {
            if let Some(first) = self.projectile.damage.first_mut() {
                first.amount = (first.amount + bonuses.ranged_damage as f32).max(0.0);
            } else {
                self.projectile.damage.push(Impact {
                    kind: DamageType::Bullet,
                    amount: bonuses.ranged_damage.max(0) as f32,
                    penetration: 0.0,
                    armor_multiplier: 1.0,
                    damage_multiplier: 1.0,
                });
            }
        }
    }

    /// Match item::gun_dispersion with or without the loaded ammunition.
    pub fn gun_dispersion(&self, ammo: Option<&AmmoStats>) -> u16 {
        let wear = self
            .wear_dispersion
            .saturating_mul(i32::from(self.wear_level));
        let raw = self
            .projectile
            .dispersion
            .saturating_add(wear)
            .max(0)
            .saturating_add(ammo.map_or(0, |a| a.projectile.dispersion));
        ((f64::from(raw) / self.divider).round() as u16).max(1)
    }

    /// Character::item_reload_cost for one insertion or loading an integral
    /// gun. Handling excludes the separate cost of obtaining the source.
    pub fn reload_cost(&self, strength: u8, handling: u32) -> u32 {
        self.reload_cost_with_skill(strength, handling, 0)
    }

    /// Character::item_reload_cost with the shooter's weapon skill.
    pub(crate) fn reload_cost_with_skill(&self, strength: u8, handling: u32, skill: u8) -> u32 {
        let time = (f64::from(self.reload_time) / (1.0 + (0.1 * f64::from(skill)).min(1.0))) as u32;
        let cost = handling.saturating_add(time);
        let factor = if self.str_reload {
            10.0 / f32::from(strength.max(10))
        } else if self.str_draw && self.min_strength > 1 {
            f32::from(self.min_strength) / f32::from(strength.max(1))
        } else {
            1.0
        };
        ((cost as f32 * factor.max(0.25)) as u32).max(25)
    }

    /// BN ranged::calc_gun_volume: how loud a shot is, in dB.
    pub(crate) fn volume(&self, ammo: Option<&AmmoStats>) -> u8 {
        let round = ammo.map_or(0, |a| a.loudness);
        let mut noise = round
            .saturating_add(self.loudness)
            .saturating_add(self.mounts.loudness);
        if self.mounts.suppressed {
            let speed = self.projectile.speed + ammo.map_or(0, |a| a.projectile.speed);
            noise = if speed < 344 {
                noise.saturating_sub(15).min(100)
            } else {
                noise.min(120)
            };
        }
        noise.clamp(0, 191) as u8
    }

    pub fn integral(&self) -> bool {
        self.clip_size > 0
    }

    pub fn accepts_ammo(&self, ammo: &AmmoStats) -> bool {
        self.ammo_types.contains(&ammo.ammo_type)
    }

    /// An integrated laser supplies its own projectile without a cartridge.
    pub(crate) fn powered_shot(&self) -> ShotStats {
        let p = &self.projectile;
        let impacts = damage::combine(&p.damage, &[], 1.0);
        let handling = f64::from(self.handling) / 10.0;
        let factor = if handling > 1.0 {
            1.0 / handling
        } else {
            2.0 - handling
        };
        ShotStats {
            drop: None,
            damage: impacts
                .iter()
                .map(Impact::unit)
                .filter(|u| u.amount > 0)
                .collect(),
            impacts,
            range: p.range.clamp(1, 60) as u16,
            dispersion: self.gun_dispersion(None),
            recoil: (f64::from(p.recoil) * factor) as u32,
            speed: p.speed.saturating_add(1000).clamp(1, i32::from(u16::MAX)) as u16,
            fire_time: self.fire_time,
            sight_dispersion: self.sight_dispersion,
            pellets: 1,
            half_angle: 0,
            cone: None,
            explosion: None,
            flight: self.reliability.effects.flight,
            fields: self.fields.clone(),
        }
    }

    pub fn accepts_magazine(&self, id: &str) -> bool {
        !self.integral() && self.magazines.values().any(|mags| mags.contains(id))
    }

    /// At skill zero the two STR_DRAW thresholds are 75% and 100%.
    fn draw_modifier(&self, strength: u8) -> f32 {
        if !self.str_draw || self.min_strength <= 1 || strength >= self.min_strength {
            1.0
        } else if u16::from(strength) * 4 < u16::from(self.min_strength) * 3 {
            0.5
        } else {
            0.75
        }
    }
}

/// Fields common to islot_gun and islot_ammo. Some guns reduce ammunition
/// range and damage, and powerful vehicle ammunition can exceed 65,535 recoil.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
struct Projectile {
    damage: Vec<Impact>,
    range: i32,
    dispersion: i32,
    recoil: i32,
    speed: i32,
}

/// Shaped cone ammunition (e.g. `shot_dragon`, `shot_paper_dragon`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ConeShape {
    pub half_angle: u16,
    pub length: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AmmoStats {
    #[serde(skip)]
    pub loudness: i32,
    #[serde(skip)]
    pub(crate) effects: FiringEffects,
    #[serde(skip)]
    pub(crate) fields: effects::Fields,
    pub ammo_type: String,
    /// Whether this item is named by its caliber's ammunition_type.default.
    /// A partial catalog may omit either that record or the matching round.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub default_for_type: bool,
    pub dont_recover_one_in: u16,
    pub pellets: u16,
    pub half_angle: u16,
    #[serde(skip)]
    pub cone: Option<ConeShape>,
    /// The item that the round leaves, such as the bolas of a cartridge.
    #[serde(skip)]
    pub(crate) drop: Option<String>,
    projectile: Projectile,
}

impl Projectile {
    /// item_factory::finalize_pre uses integer accumulation before the logarithm.
    fn loudness(&self) -> i32 {
        if self.speed <= 342 {
            return 20;
        }
        let n = self
            .damage
            .iter()
            .fold(self.range.saturating_mul(2), |total, unit| {
                (total as f32 + unit.noise()) as i32
            });
        (120. + (20. * f64::from(n.max(1)).log10()).floor()).min(191.) as i32
    }
}

impl AmmoStats {
    pub(crate) fn recoil(&self) -> i32 {
        self.projectile.recoil
    }

    pub(crate) fn gun_dispersion_raw(&self) -> i32 {
        self.projectile.dispersion
    }

    pub(crate) fn total_base_damage(&self) -> f64 {
        self.projectile.damage.iter().map(Impact::total).sum()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MagazineStats {
    #[serde(skip)]
    pub(crate) default_ammo: Option<String>,
    #[serde(skip)]
    pub(crate) count: u16,
    pub ammo_types: BTreeSet<String>,
    pub capacity: u16,
    pub reload_time: u32,
}

impl MagazineStats {
    /// Load a single batch. BN handles the rounds together but charges
    /// reload_time for every round in the magazine.
    pub fn reload_cost(&self, qty: u16, handling: u32) -> u32 {
        self.reload_cost_with_skill(qty, handling, 0)
    }

    /// Magazine reload cost with the marksmanship (`"gun"`) skill.
    pub(crate) fn reload_cost_with_skill(&self, qty: u16, handling: u32, skill: u8) -> u32 {
        let raw = self.reload_time.saturating_mul(u32::from(qty));
        let time = (f64::from(raw) / (1.0 + (0.1 * f64::from(skill)).min(1.0))) as u32;
        handling.saturating_add(time).max(25)
    }

    pub fn accepts_ammo(&self, ammo: &AmmoStats) -> bool {
        self.ammo_types.contains(&ammo.ammo_type)
    }
}

/// A blast and its optional second, longer-ranged fragment projectile.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExplosionStats {
    pub damage: u16,
    pub radius: u16,
    pub fuse: u16,
    pub fragment_damage: u16,
    pub fragment_range: u16,
    pub fragment_type: DamageType,
    pub fragment_armor_percent: u16,
}

impl ExplosionStats {
    /// Immediate pressure with no projectiles or fuse.
    pub(crate) fn pressure(damage: u16, radius: u16) -> Self {
        Self {
            damage,
            radius,
            fuse: 0,
            fragment_damage: 0,
            fragment_range: 0,
            fragment_type: DamageType::Bullet,
            fragment_armor_percent: 100,
        }
    }

    pub fn fragment_after_armor(&self, armor: u32) -> u16 {
        let blocked = (u64::from(armor) * u64::from(self.fragment_armor_percent)).div_ceil(100);
        u64::from(self.fragment_damage).saturating_sub(blocked) as u16
    }
}

/// Per-projectile values. A shotshell spends one round to emit several pellets.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ShotStats {
    pub damage: Vec<DamageUnit>,
    pub range: u16,
    pub dispersion: u16,
    pub recoil: u32,
    pub speed: u16,
    pub fire_time: u32,
    pub sight_dispersion: u16,
    pub pellets: u16,
    pub half_angle: u16,
    #[serde(skip)]
    pub(crate) cone: Option<ConeShape>,
    pub explosion: Option<ExplosionStats>,
    impacts: Vec<Impact>,
    /// Kept out of the hash of monster rounds.
    #[serde(skip)]
    pub(crate) flight: FlightTags,
    /// The fields of the effects of the gun and of the round.
    #[serde(skip)]
    pub(crate) fields: effects::Fields,
    /// The `drop` item of the round.
    #[serde(skip)]
    pub(crate) drop: Option<String>,
}

impl ShotStats {
    pub(crate) fn armor_percent(&self, kind: DamageType) -> u16 {
        self.impacts
            .iter()
            .find(|hit| hit.kind == kind)
            .map_or(100, Impact::armor_percent)
    }

    /// The damage before armor and before the cut to whole numbers.
    pub(crate) fn total_damage(&self) -> f64 {
        self.impacts.iter().map(Impact::total).sum()
    }

    /// BN first subtracts penetration from armor, scales that remainder,
    /// then applies the damage multiplier to the damage that got through.
    pub fn damage_after_armor(&self, kind: DamageType, armor: u32) -> u16 {
        self.impacts
            .iter()
            .find(|impact| impact.kind == kind)
            .map_or(0, |impact| impact.after_armor(armor))
    }
}

impl Catalog {
    /// BN `item::gun_range`, plus the range that a round or liquid adds.
    pub(crate) fn turret_range(gun: &GunStats, round: Option<&AmmoStats>) -> u16 {
        let added = round.map_or(0, |r| r.projectile.range);
        gun.projectile.range.saturating_add(added).clamp(0, 60) as u16
    }

    /// Whether the blast of this round or turret liquid leaves fire.
    pub(crate) fn shot_is_fiery(&self, item: Item) -> bool {
        self.fiery_round(item)
            || self
                .items
                .ranged
                .liquid_blasts
                .get(&item)
                .is_some_and(|b| b.1)
    }

    pub(crate) fn mech_gun(&self, id: &str) -> Option<(u32, &GunStats)> {
        let (cost, gun) = self.items.ranged.powered.get(&self.item_kind(id)?)?;
        Some((*cost, gun))
    }

    pub fn gun_stats(&self, item: Item) -> Option<&GunStats> {
        self.items.ranged.guns.get(&item)
    }

    pub fn ammo_stats(&self, item: Item) -> Option<&AmmoStats> {
        self.items.ranged.ammo.get(&item)
    }

    /// A gun as a vehicle turret fires it, with its UPS charges for one shot.
    pub(crate) fn mounted_gun(&self, item: Item) -> Option<(u32, &GunStats)> {
        let ranged = &self.items.ranged;
        ranged.guns.get(&item).map(|gun| (0, gun)).or_else(|| {
            let (power, gun) = ranged.mounted.get(&item)?;
            Some((*power, gun))
        })
    }

    /// Ordinary rounds and liquids fired from a built-in reservoir or a turret tank.
    pub(crate) fn loaded_ammo(&self, item: Item) -> Option<&AmmoStats> {
        self.ammo_stats(item)
            .or_else(|| self.items.ranged.liquid_ammo.get(&item))
    }

    /// A liquid with BN ammo_data may fill an integral gun. A detached
    /// magazine and a loose ammunition pack still require an ordinary round.
    pub(crate) fn ammo_for_holder(&self, item: Item, gun: Option<&GunStats>) -> Option<&AmmoStats> {
        self.ammo_stats(item).or_else(|| {
            let def = self.definition_for_item(item)?;
            if gun?.integral() && def.liquid && def.count_by_charges && def.default_charges > 0 {
                self.items.ranged.liquid_ammo.get(&item)
            } else {
                None
            }
        })
    }

    /// What the text of a round says about its effects, in BN's order.
    pub fn ammo_traits(&self, item: Item) -> Vec<AmmoTrait> {
        let Some(effects) = self.ammo_stats(item).map(|ammo| ammo.effects) else {
            return Vec::new();
        };
        let told = [
            (effects.recycled, AmmoTrait::Recycled),
            (effects.blackpowder, AmmoTrait::Blackpowder),
            (effects.never_misfires, AmmoTrait::NeverMisfires),
            (effects.flight.incendiary, AmmoTrait::Incendiary),
        ];
        let told = told.into_iter().filter(|(has, _)| *has);
        told.map(|(_, it)| it).collect()
    }

    /// The AMMO item ids of one caliber (BN `ammunition_type`), sorted.
    pub fn caliber_ammo(&self, caliber: &str) -> Vec<&str> {
        let mut ids: Vec<_> = self
            .items
            .ranged
            .ammo
            .iter()
            .filter(|(_, stats)| stats.ammo_type == caliber)
            .map(|(&item, _)| self.item_id(item))
            .collect();
        ids.sort_unstable();
        ids
    }

    pub fn magazine_stats(&self, item: Item) -> Option<&MagazineStats> {
        self.items.ranged.magazines.get(&item)
    }

    /// BN `hit_range.even_good` table for confident shot distance.
    pub fn even_good(&self) -> &[i32] {
        self.items
            .ranged
            .even_good
            .as_deref()
            .unwrap_or(&load::DEFAULT_EVEN_GOOD)
    }

    pub fn explosion_stats(&self, item: Item) -> Option<ExplosionStats> {
        self.items.ranged.explosions.get(&item).copied()
    }

    /// Whether BN explodes this tool when its charges are used up. The blast
    /// inside is None for gas, a flash and other effects that CRT lacks.
    pub(crate) fn timed_blast(&self, item: Item) -> Option<Option<ExplosionStats>> {
        self.items.ranged.timed.get(&item).copied()
    }

    /// item::gun_damage, gun_range, gun_dispersion, gun_speed and gun_recoil
    /// for a pristine weapon, at BN's default 60-square view distance.
    pub fn shot_stats(&self, gun: Item, ammo: Item, strength: u8) -> Option<ShotStats> {
        self.configured_shot(self.gun_stats(gun)?, ammo, strength)
    }

    pub fn configured_shot(
        &self,
        weapon: &GunStats,
        ammo: Item,
        strength: u8,
    ) -> Option<ShotStats> {
        let round = self.loaded_ammo(ammo)?;
        if !weapon.accepts_ammo(round) {
            return None;
        }
        let base = &weapon.projectile;
        let load = &round.projectile;
        let draw = weapon.draw_modifier(strength);
        // Slings use the better of the stone's ammunition stats and an
        // ordinary throw, independently for distance and damage.
        let mut ammo_range = load.range;
        let mut ammo_damage = load.damage.as_slice();
        let stone;
        if weapon.skill == "throw" {
            ammo_range = ammo_range.max(i32::from(
                self.definition_for_item(ammo)?.throw_range(strength),
            ));
            let thrown = self
                .throw_damage(ammo, strength)
                .iter()
                .fold(0_u16, |n, hit| n.saturating_add(hit.amount));
            if thrown > load.damage.first().map_or(0, |unit| unit.after_armor(0)) {
                stone = [Impact::thrown_bash(thrown)];
                ammo_damage = &stone;
            }
        }
        let mut impacts = damage::combine(&base.damage, ammo_damage, draw);
        if weapon.wear_level > 0 {
            for unit in &mut impacts {
                unit.apply_wear(weapon.wear_level as u8);
            }
        }
        let damage = impacts
            .iter()
            .map(Impact::unit)
            .filter(|unit| unit.amount > 0)
            .collect();
        let range = base.range.saturating_add(ammo_range).clamp(0, 60);
        let handling = f64::from(weapon.handling) / 10.0;
        let factor = if handling > 1.0 {
            1.0 / handling
        } else {
            2.0 - handling
        };
        let recoil = f64::from(base.recoil.saturating_add(load.recoil)) * factor;
        Some(ShotStats {
            damage,
            impacts,
            range: ((range as f32 * draw) as u16).max(1),
            dispersion: weapon.gun_dispersion(Some(round)),
            recoil: recoil as u32,
            speed: base
                .speed
                .saturating_add(load.speed)
                .clamp(0, i32::from(u16::MAX)) as u16,
            fire_time: weapon.fire_time,
            sight_dispersion: weapon.sight_dispersion,
            pellets: round.pellets,
            half_angle: round.half_angle,
            cone: round.cone,
            explosion: self
                .explosion_stats(ammo)
                .or_else(|| Some(self.items.ranged.liquid_blasts.get(&ammo)?.0)),
            flight: weapon.reliability.effects.flight.join(round.effects.flight),
            fields: weapon.fields.join(&round.fields),
            drop: round.drop.clone(),
        })
    }

    /// Whether BN draws the shots of this gun or round as flames: STREAM,
    /// STREAM_BIG or JET.
    pub fn sprays(&self, id: &str) -> bool {
        let Some(item) = self.item_kind(id) else {
            return false;
        };
        let ranged = &self.items.ranged;
        let gun = ranged.guns.get(&item);
        let gun = gun.or_else(|| ranged.powered.get(&item).map(|(_, gun)| gun));
        gun.is_some_and(|gun| gun.reliability.effects.flight.stream)
            || (ranged.ammo.get(&item)).is_some_and(|round| round.effects.flight.stream)
    }

    pub(super) fn record_flight_tags(
        &self,
        hash: &mut crate::fingerprint::Fingerprint,
    ) -> anyhow::Result<()> {
        let guns = self.items.ranged.guns.iter();
        let powered = self.items.ranged.powered.iter().map(|(k, v)| (k, &v.1));
        let mut tags: BTreeMap<&str, FlightTags> = guns
            .chain(powered)
            .map(|(&item, gun)| (self.item_id(item), gun.reliability.effects.flight))
            .collect();
        for (&item, round) in &self.items.ranged.ammo {
            tags.insert(self.item_id(item), round.effects.flight);
        }
        Ok(hash.record(&tags)?)
    }

    /// Only explicit thrown_damage overrides need their own checkpoint field.
    pub fn thrown_damage(&self, item: Item) -> Option<&[DamageUnit]> {
        self.items.ranged.thrown.get(&item).map(Vec::as_slice)
    }

    /// The default thrown attack uses bashing and mass, even for edged weapons.
    /// throw_damage_projectile adds kinetic damage using the integer speed.
    pub fn throw_damage(&self, item: Item, strength: u8) -> Vec<DamageUnit> {
        let weight = self
            .definition_for_item(item)
            .map_or(0, |d| d.weight_for(1));
        self.throw_damage_with_weight(item, strength, weight)
    }

    /// The base attack belongs to the template. Kinetic energy includes the
    /// payload of this particular weapon, magazine or filled container.
    pub(crate) fn throw_damage_with_weight(
        &self,
        item: Item,
        strength: u8,
        weight_mg: u64,
    ) -> Vec<DamageUnit> {
        let speed = u64::from(strength.max(1).ilog2());
        self.throw_damage_at_speed(item, speed, weight_mg)
    }

    /// Template damage before adding the kinetic part of a throw.
    pub(crate) fn base_throw_damage(&self, item: Item) -> Vec<DamageUnit> {
        let Some(def) = self.definition_for_item(item) else {
            return Vec::new();
        };
        self.thrown_damage(item).map_or_else(
            || {
                let bash = i64::from(def.bashing).saturating_add(def.weight_mg / 1_000_000);
                vec![DamageUnit {
                    kind: DamageType::Bash,
                    amount: bash.clamp(0, i64::from(u16::MAX)) as u16,
                    penetration: 0,
                }]
            },
            <[_]>::to_vec,
        )
    }

    /// Projectiles carry an integer speed. Mass is truncated to grams first.
    pub(crate) fn throw_damage_at_speed(
        &self,
        item: Item,
        speed: u64,
        weight_mg: u64,
    ) -> Vec<DamageUnit> {
        let mut damage = self.base_throw_damage(item);
        let kinetic = (weight_mg / 1000).saturating_mul(speed * speed) / 2000;
        let kinetic = u16::try_from(kinetic).unwrap_or(u16::MAX);
        if let Some(bash) = damage.iter_mut().find(|d| d.kind == DamageType::Bash) {
            bash.amount = bash.amount.saturating_add(kinetic);
        } else if kinetic != 0 {
            damage.push(DamageUnit {
                kind: DamageType::Bash,
                amount: kinetic,
                penetration: 0,
            });
        }
        damage.retain(|unit| unit.amount > 0);
        damage
    }
}

impl ItemDefinition {
    /// Character::throw_range at skill zero, without mounts or bionics.
    /// A charged item contributes the mass and rounded volume of one charge.
    pub fn throw_range(&self, strength: u8) -> u16 {
        Self::throw_range_for(strength, self.weight_for(1), self.volume_for(1))
    }

    pub(crate) fn throw_range_for(strength: u8, weight: u64, volume: u64) -> u16 {
        let strength = u64::from(strength);
        let limit = strength * 15 + strength.saturating_sub(8) * 5;
        if weight / 100_000 > limit {
            return 0;
        }
        let divisor = if weight >= 150_000 {
            weight / 100_000
        } else {
            10 - weight / 15_000
        };
        let distance = (strength * 10 / divisor).saturating_sub(volume / 1000);
        distance.min(strength * 3).max(1) as u16
    }
}
