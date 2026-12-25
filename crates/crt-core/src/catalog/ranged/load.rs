//! Read BN item slots while the common item loader resolves copy-from.
//! Partial catalogs keep id-only items available as ordinary map loot.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

use super::super::{
    items::{assigned, tags, Members},
    positive, string_set, weapon, OptionFault, Wanted,
};
use super::{
    damage, AmmoStats, Burst, Cookoff, DamageType, DamageUnit, ExplosionStats, GunStats, Item,
    ItemDefinition, MagazineStats, Projectile,
};

/// BN `data/json/hit_range.json` `even_good` fallback for synthetic catalogs.
pub(super) const DEFAULT_EVEN_GOOD: [i32; 60] = [
    1724, 860, 573, 429, 343, 286, 245, 214, 191, 171, 156, 141, 127, 122, 114, 102, 101, 95, 90,
    85, 81, 78, 74, 71, 68, 66, 63, 61, 59, 57, 55, 53, 52, 50, 49, 47, 46, 45, 44, 42, 41, 40, 39,
    39, 38, 37, 36, 35, 35, 34, 33, 33, 32, 31, 31, 30, 30, 29, 29, 28,
];

#[derive(Default)]
pub(in crate::catalog) struct Rules {
    default_ammo: BTreeMap<String, String>,
    divider: Option<f64>,
    wear_dispersion: Option<i32>,
    times: BTreeMap<String, u32>,
    attack_times: BTreeMap<String, (u32, u32)>,
    effects: BTreeMap<String, ExplosionStats>,
    /// Effects whose explosion leaves fire.
    fiery: BTreeSet<String>,
    /// The fields and the unplayed entries of the same records.
    pub(in crate::catalog) ammo: super::effects::Effects,
    pub(in crate::catalog) even_good: Option<Vec<i32>>,
}

impl Rules {
    pub(in crate::catalog) fn add(&mut self, record: &Value) -> Result<()> {
        if record["type"] == "ammunition_type" {
            let id = record["id"]
                .as_str()
                .context("missing ammunition_type id")?;
            if let Some(value) = record.get("default") {
                let round = value.as_str().context("invalid ammunition_type default")?;
                self.default_ammo.insert(id.to_owned(), round.to_owned());
            }
        } else if record["type"] == "ammo_effect" {
            let id = record["id"].as_str().context("missing ammo_effect id")?;
            // A later record replaces the earlier one as a whole.
            self.effects.remove(id);
            self.fiery.remove(id);
            self.ammo.add(record)?;
            if let Some(blast) = ExplosionStats::read(&record["explosion"])? {
                self.effects.insert(id.to_owned(), blast);
                if record["explosion"]["fire"] == true {
                    self.fiery.insert(id.to_owned());
                }
            }
        } else if record["type"] == "skill" {
            if let Some(info) = record.get("time_to_attack") {
                let id = record["id"].as_str().context("missing skill id")?;
                let cost = positive::<u32>(info, "base_time")?;
                let minimum = number(info, "min_time", 0)?;
                self.times.insert(id.to_owned(), cost.max(minimum));
                self.attack_times.insert(
                    id.to_owned(),
                    (minimum, number(info, "time_reduction_per_level", 0)?),
                );
            }
        }
        Ok(())
    }

    pub(in crate::catalog) fn add_hit_range(
        &mut self,
        record: &Value,
        file: &std::path::Path,
    ) -> Result<()> {
        let values = record["even_good"]
            .as_array()
            .with_context(|| format!("{}: hit_range missing even_good array", file.display()))?;
        ensure!(
            !values.is_empty(),
            "{}: hit_range even_good must not be empty",
            file.display()
        );
        let mut table = Vec::with_capacity(values.len());
        for entry in values {
            let n = entry
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .filter(|&v| v >= 0)
                .with_context(|| {
                    format!(
                        "{}: hit_range even_good entries must be non-negative integers",
                        file.display()
                    )
                })?;
            table.push(n);
        }
        self.even_good = Some(table);
        Ok(())
    }

    pub(in crate::catalog) fn option(
        &mut self,
        name: &str,
        record: &Value,
    ) -> Result<(), OptionFault> {
        let (stype, value) = (&record["stype"], &record["value"]);
        match name {
            "DISPERSION_PER_GUN_DAMAGE" if stype != "int" => Err(OptionFault::Stype("int")),
            "DISPERSION_PER_GUN_DAMAGE" => {
                let wanted = Wanted::Whole {
                    min: Some(0),
                    max: i32::MAX.unsigned_abs(),
                };
                let n = value.as_u64().and_then(|n| i32::try_from(n).ok());
                self.wear_dispersion = Some(n.ok_or(OptionFault::Value(wanted))?);
                Ok(())
            }
            "GUN_DISPERSION_DIVIDER" if stype != "float" => Err(OptionFault::Stype("float")),
            "GUN_DISPERSION_DIVIDER" => {
                let n = value.as_f64().filter(|n| *n > 0.0);
                self.divider = Some(n.ok_or(OptionFault::Value(Wanted::AboveZero))?);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn fire_time(&self, skill: &str) -> u32 {
        self.times.get(skill).copied().unwrap_or(match skill {
            "rifle" | "shotgun" => 75,
            "pistol" | "archery" | "smg" => 80,
            "launcher" => 100,
            _ => 220,
        })
    }
}

#[derive(Debug, Default)]
pub(in crate::catalog) struct Items {
    pub(super) mods: BTreeMap<Item, super::GunModStats>,
    pub(super) guns: BTreeMap<Item, GunStats>,
    /// Kept separate so a portable weapon never gains an implicit power source.
    pub(super) powered: BTreeMap<Item, (u32, GunStats)>,
    pub(super) ammo: BTreeMap<Item, AmmoStats>,
    /// Guns that no hand can fire here, which a vehicle turret can: they take
    /// UPS charges or no round. A turret part names its gun item.
    pub(super) mounted: BTreeMap<Item, (u32, GunStats)>,
    /// The `ammo_data` of liquids, which only a turret draws from a tank.
    pub(super) liquid_ammo: BTreeMap<Item, AmmoStats>,
    /// The blast of a liquid and whether it leaves fire. Apart from
    /// `explosions`, which the catalog fingerprint covers.
    pub(super) liquid_blasts: BTreeMap<Item, (ExplosionStats, bool)>,
    pub(super) magazines: BTreeMap<Item, MagazineStats>,
    pub(super) explosions: BTreeMap<Item, ExplosionStats>,
    /// Tools that go off when their charges are used up, with their blast.
    /// None stands for gas, a flash and other effects that CRT lacks.
    pub(super) timed: BTreeMap<Item, Option<ExplosionStats>>,
    pub(super) pulses: super::pulses::Pulses,
    pub(super) payloads: super::payloads::Payloads,
    pub(super) incendiaries: super::incendiaries::ThrownTools,
    pub(super) thrown: BTreeMap<Item, Vec<DamageUnit>>,
    pub(super) fiery_rounds: BTreeSet<Item>,
    /// Rounds with a `shape`, which CRT fires as ordinary projectiles.
    pub(super) shaped: BTreeSet<Item>,
    /// The fields of `LIGHTNING`, which a throw of `bio_railgun` lays.
    pub(super) railgun: super::effects::Fields,
    /// Entries of ammo effects that CRT reads and does not play.
    pub(super) unplayed: Vec<(String, &'static str)>,
    pub(in crate::catalog) even_good: Option<Vec<i32>>,
    /// What sets each item off, until the item loader has its materials.
    pub(in crate::catalog) cookoffs: BTreeMap<Item, Cookoff>,
    transforms: Vec<(Item, String, Option<u16>)>,
    /// BN `ups_charges_multiplier` and `ups_charges_modifier` of gun mods
    /// that bring no other effect of their own.
    pub(super) ups_mods: BTreeMap<Item, (f32, i32)>,
    /// BN `ups_eff_mult` of a UPS: the power that one of its charges gives.
    ups_efficiency: BTreeMap<Item, u32>,
    ups_recharge: BTreeMap<Item, u32>,
    aliases: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Clone, Default)]
pub(in crate::catalog) struct Slot {
    mounts: Option<Box<super::modifications::Mounts>>,
    modification: Option<Box<super::GunModStats>>,
    projectile: Option<Box<Projectile>>,
    effects: BTreeSet<String>,
    faults: BTreeSet<String>,
    firing_durability: i64,
    thrown: Option<Vec<DamageUnit>>,
}

fn number<T: TryFrom<i64>>(data: &Value, key: &str, fallback: T) -> Result<T> {
    let Some(value) = data.get(key) else {
        return Ok(fallback);
    };
    value
        .as_i64()
        .and_then(|v| T::try_from(v).ok())
        .with_context(|| format!("invalid {key}"))
}

impl Slot {
    pub(in crate::catalog) fn apply(
        &mut self,
        record: Members,
        kind: &str,
        slot: &mut std::sync::Arc<Value>,
    ) -> Result<()> {
        // Item_factory::load_basic_info recalculates default thrown damage for
        // every copy, including a child whose parent had an explicit override.
        self.thrown = record
            .get("thrown_damage")
            .map(Vec::deserialize)
            .transpose()
            .context("invalid thrown_damage")?;
        for key in [
            "ups_eff_mult",
            "ups_recharge_rate",
            "ups_charges_multiplier",
            "ups_charges_modifier",
        ] {
            if let Some(value) = record.get(key) {
                std::sync::Arc::make_mut(slot)[key] = value.clone();
            }
        }
        if let Some(data) = record.get("gunmod_data") {
            self.modification
                .get_or_insert_with(Default::default)
                .apply(data)?;
        }
        if kind == "GUNMOD" {
            return self
                .modification
                .get_or_insert_with(Default::default)
                .apply(record.row);
        }
        if kind == "GUN" {
            ensure!(
                record.get("modes").is_none() || record.get("burst").is_none(),
                "cannot specify both burst and modes"
            );
            // Item_factory reads the nested gun_data after the outer fields.
            for row in [record.row, &record["gun_data"]] {
                if let Some(value) =
                    assigned(row, "durability", self.firing_durability, Value::as_i64)?
                {
                    self.firing_durability = value;
                }
            }
            tags(&record, "faults", &mut self.faults)?;
            tags(&record, "ammo_effects", &mut self.effects)?;
            self.mounts
                .get_or_insert_with(Default::default)
                .apply(record.row)?;
        }
        if matches!(kind, "GUN" | "AMMO") {
            let ammo = kind == "AMMO";
            let shot = self.projectile.get_or_insert_with(|| {
                Box::new(Projectile {
                    speed: if ammo { 1000 } else { 0 },
                    ..Projectile::default()
                })
            });
            for (key, field) in [
                ("range", &mut shot.range),
                ("speed", &mut shot.speed),
                ("dispersion", &mut shot.dispersion),
                ("recoil", &mut shot.recoil),
            ] {
                if let Some(n) = assigned(&record, key, i64::from(*field), Value::as_i64)? {
                    *field = i32::try_from(n).with_context(|| format!("invalid {key}"))?;
                }
            }
            damage::assign(
                record.row,
                if ammo { "damage" } else { "ranged_damage" },
                &mut shot.damage,
            )?;
            if ammo {
                tags(&record, "effects", &mut self.effects)?;
            }
        }

        if kind == "COMESTIBLE" {
            if let Some(value) = record.get("ammo_data") {
                std::sync::Arc::make_mut(slot)["ammo_data"] = value.clone();
            }
        }

        let fields: &[(&str, i64)] = match kind {
            "GUN" => &[
                ("clip_size", 0),
                ("ammo_to_fire", 1),
                ("reload", 100),
                ("ups_charges", 0),
                ("min_strength", 0),
                ("sight_dispersion", 30),
                ("handling", -1),
                ("durability", 0),
                ("blackpowder_tolerance", 8),
                ("min_cycle_recoil", 0),
                ("burst", 1),
            ],
            "AMMO" => &[("dont_recover_one_in", 1), ("loudness", -1)],
            // The common magazine slot resolves capacity and count for both
            // cells and ammunition. Relative edits must only run once.
            "MAGAZINE" => &[("reload_time", 100)],
            _ => return Ok(()),
        };
        for &(key, default) in fields {
            let base = number(slot, key, default)?;
            if let Some(n) = assigned(&record, key, base, Value::as_i64)? {
                std::sync::Arc::make_mut(slot)[key] = n.into();
            }
        }
        if kind == "GUN" {
            // Earlier releases did not read this member of a gun.
            let base = number(slot, "loudness", 0).unwrap_or(0);
            if let Ok(Some(n)) = assigned(&record, "loudness", base, Value::as_i64) {
                std::sync::Arc::make_mut(slot)["loudness"] = n.into();
            }
            if let Some(ml) = assigned(
                &record,
                "magazine_well",
                number(slot, "magazine_well", 0)?,
                weapon::volume_ml,
            )? {
                std::sync::Arc::make_mut(slot)["magazine_well"] = ml.into();
            }
        }
        for key in [
            "ammo",
            "ammo_type",
            "skill",
            "magazines",
            "reloads_like",
            "default_ammo",
            "modes",
            "shot",
            "shape",
            "explosion",
            "drop",
        ] {
            if let Some(value) = record.get(key) {
                std::sync::Arc::make_mut(slot)[key] = value.clone();
            }
        }
        Ok(())
    }
}

impl crate::Catalog {
    /// What a throw that `bio_railgun` accelerates lays on its way.
    pub(crate) fn railgun_fields(&self) -> &super::effects::Fields {
        &self.items.ranged.railgun
    }

    /// A gun that a hand holds and that draws UPS power for each shot.
    pub(crate) fn ups_gun(&self, item: Item) -> Option<&GunStats> {
        let (power, gun) = self.items.ranged.mounted.get(&item)?;
        let loads = gun.ammo_types.is_empty() || gun.clip_size > 0 || !gun.magazines.is_empty();
        (*power > 0 && loads).then_some(gun)
    }

    /// Whether this gun mod fits this UPS gun for its effect on the power.
    pub(crate) fn ups_part(&self, weapon: Item, part: Item) -> bool {
        self.ups_gun(weapon).is_some() && self.items.ranged.ups_mods.contains_key(&part)
    }

    /// BN `item::get_gun_ups_drain`: the power for one shot.
    pub(crate) fn ups_drain(&self, weapon: Item, parts: &[Item]) -> u32 {
        let Some(&(power, _)) = self
            .ups_gun(weapon)
            .and_then(|_| self.items.ranged.mounted.get(&weapon))
        else {
            return 0;
        };
        let (mut multiplier, mut modifier) = (1.0_f32, 0_i32);
        for part in parts {
            if let Some(&(times, plus)) = self.items.ranged.ups_mods.get(part) {
                multiplier *= times;
                modifier = modifier.saturating_add(plus);
            }
        }
        (power as f32 * multiplier + modifier as f32).max(0.0) as u32
    }

    /// The power that one charge of this UPS gives.
    pub(crate) fn ups_efficiency(&self, ups: Item) -> u32 {
        self.items.ranged.ups_efficiency.get(&ups).map_or(1, |&n| n)
    }

    /// The most power that this UPS gives for recharging in one turn.
    pub(crate) fn ups_recharge_rate(&self, ups: Item) -> u32 {
        self.items.ranged.ups_recharge.get(&ups).map_or(5, |&n| n)
    }
}

/// The stats of one `GUN` record. `integrated` guns take no round.
fn gun_stats(
    def: &ItemDefinition,
    data: &Value,
    slot: Slot,
    rules: &Rules,
    integrated: bool,
) -> Result<GunStats> {
    let ammo_types = match data.get("ammo") {
        Some(ammo) if !integrated => string_set(ammo).context("invalid ammo")?,
        _ => BTreeSet::new(),
    };
    let magazines: BTreeMap<_, _> = data
        .get("magazines")
        .map(Vec::<(String, BTreeSet<String>)>::deserialize)
        .transpose()
        .context("invalid magazines")?
        .unwrap_or_default()
        .into_iter()
        .collect();
    let clip_size = number(data, "clip_size", 0)?;
    let ammo_to_fire = number(data, "ammo_to_fire", 1)?;
    ensure!(ammo_to_fire > 0, "expected positive ammo_to_fire");
    let skill = data
        .get("skill")
        .map_or(Some("gun"), Value::as_str)
        .context("invalid skill")?;
    let mut handling = number(data, "handling", -1)?;
    if handling < 0 {
        let burst = data["modes"].as_array().is_some_and(|modes| {
            modes
                .iter()
                .any(|m| m[0] == "DEFAULT" && m[2].as_i64().is_some_and(|n| n > 1))
        });
        handling = match (skill, burst) {
            ("shotgun", _) => 30,
            ("rifle" | "smg", true) => 40,
            ("rifle" | "smg", false) => 20,
            (_, true) => 25,
            (_, false) => 15,
        };
    }
    let gun = GunStats {
        // The first magazine in the original JSON is the
        // default. The compatibility set is sorted by id.
        default_magazine: data["magazines"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|entry| entry[0].as_str() == ammo_types.first().map(String::as_str))
            .and_then(|entry| entry[1][0].as_str())
            .map(str::to_owned),
        default_ammo: ammo_types
            .first()
            .and_then(|ty| rules.default_ammo.get(ty))
            .cloned(),
        skill: skill.to_owned(),
        mounts: *slot.mounts.unwrap_or_default(),
        ammo_types,
        magazines,
        clip_size,
        ammo_to_fire,
        reload_time: number(data, "reload", 100)?,
        reload_one: def.flags.contains("RELOAD_ONE"),
        reload_and_shoot: def.flags.contains("RELOAD_AND_SHOOT"),
        magazine_well_ml: number(data, "magazine_well", 0)?,
        min_strength: number(data, "min_strength", 0)?,
        str_draw: def.flags.contains("STR_DRAW"),
        str_reload: def.flags.contains("STR_RELOAD"),
        sight_dispersion: if def.flags.contains("DISABLE_SIGHTS") {
            90
        } else {
            number(data, "sight_dispersion", 30)?
        },
        fire_time: rules.fire_time(skill),
        attack_time: rules.attack_times.get(skill).copied().unwrap_or_default(),
        modes: super::modes::base(data)?,
        handling,
        loudness: number(data, "loudness", 0).unwrap_or(0),
        legacy_durability: number(data, "durability", 0)?,
        reliability: super::GunReliability {
            durability: u8::try_from(slot.firing_durability)?,
            underwater: def.flags.contains("UNDERWATER_GUN"),
            blackpowder_tolerance: number(data, "blackpowder_tolerance", 8)?,
            min_cycle_recoil: i32::try_from(number(data, "min_cycle_recoil", 0_u32)?)?,
            chamber_spent: slot.faults.contains("fault_gun_chamber_spent"),
            never_jams: def.flags.contains("NEVER_JAMS"),
            primitive: def.flags.contains("PRIMITIVE_RANGED_WEAPON"),
            non_fouling: def.flags.contains("NON_FOULING"),
            waterproof: def.flags.contains("WATERPROOF_GUN"),
            effects: {
                let mut effects = super::FiringEffects::from_tags(&slot.effects);
                effects.flight.no_recovery |= def.flags.contains("NO_RECOVER_AMMO");
                effects
            },
        },
        fields: rules.ammo.fields(&slot.effects),
        wear_dispersion: rules.wear_dispersion.unwrap_or(30),
        wear_level: 0,
        divider: rules.divider.unwrap_or(18.0),
        projectile: *slot.projectile.context("missing gun data")?,
    };
    Ok(gun)
}

impl Items {
    pub(in crate::catalog) fn insert(
        &mut self,
        item: Item,
        def: &ItemDefinition,
        data: &Value,
        mut slot: Slot,
        rules: &Rules,
    ) -> Result<()> {
        self.read_cookoff(item, def, data, &slot.effects, rules);
        if let Some(damage) = slot.thrown.take() {
            self.thrown.insert(item, damage);
        }
        if let Some(mut part) = slot.modification.take() {
            part.finish(def);
            self.mods.insert(item, *part);
        }
        if let Some(n) = data["ups_recharge_rate"].as_u64() {
            self.ups_recharge
                .insert(item, u32::try_from(n).unwrap_or(u32::MAX));
        }
        if let Some(n) = data["ups_eff_mult"].as_u64() {
            let n = u32::try_from(n).context("invalid ups_eff_mult")?;
            self.ups_efficiency.insert(item, n.max(1));
        }
        let multiplier = data["ups_charges_multiplier"].as_f64();
        let modifier = data["ups_charges_modifier"].as_i64();
        if (multiplier.is_some() || modifier.is_some()) && data.get("ammo_effects").is_none() {
            let modifier = i32::try_from(modifier.unwrap_or(0))?;
            self.ups_mods
                .insert(item, (multiplier.unwrap_or(1.0) as f32, modifier));
        }
        match def.kind.as_str() {
            "GUN" => {
                let power = number(data, "ups_charges", 0_u32)?;
                let integrated = power > 0 && def.flags.contains("NO_UNWIELD");
                if !integrated && (power > 0 || data.get("ammo").is_none()) {
                    // A record that only a turret reads must not fail the load.
                    if let Ok(gun) = gun_stats(def, data, slot, rules, integrated) {
                        self.mounted.insert(item, (power, gun));
                    }
                    return Ok(());
                }
                let gun = gun_stats(def, data, slot, rules, integrated)?;
                if !integrated
                    && (gun.ammo_types.is_empty()
                        || (gun.clip_size == 0 && gun.magazines.is_empty()))
                {
                    self.mounted.insert(item, (power, gun));
                    return Ok(());
                }
                if integrated {
                    self.powered.insert(item, (power, gun));
                } else {
                    self.guns.insert(item, gun);
                }
            }
            "COMESTIBLE" => self.read_liquid(item, def, data, rules),
            "AMMO" if data.get("ammo_type").is_some() => {
                let ammo_type = data["ammo_type"].as_str().context("invalid ammo_type")?;
                if matches!(ammo_type, "NULL" | "battery" | "components") {
                    return Ok(());
                }
                let pellets = number(&data["shot"], "count", 1)?;
                let dont_recover_one_in = number(data, "dont_recover_one_in", 1)?;
                ensure!(pellets > 0, "invalid shot count");
                ensure!(dont_recover_one_in > 0, "invalid dont_recover_one_in");
                let projectile = *slot.projectile.context("missing ammo data")?;
                if data.get("shape").is_some() {
                    self.shaped.insert(item);
                }
                let loudness = number(data, "loudness", -1_i32)?;
                self.ammo.insert(
                    item,
                    AmmoStats {
                        loudness: if loudness < 0 {
                            projectile.loudness()
                        } else {
                            loudness
                        },
                        effects: {
                            let mut effects = super::FiringEffects::from_tags(&slot.effects);
                            effects.flight.leaves_item =
                                data["drop"].as_str().is_some_and(|id| id != "null");
                            effects
                        },
                        fields: rules.ammo.fields(&slot.effects),
                        ammo_type: ammo_type.to_owned(),
                        default_for_type: rules.default_ammo.get(ammo_type) == Some(&def.id),
                        dont_recover_one_in,
                        pellets,
                        half_angle: number(&data["shot"], "half_angle", 0)?,
                        cone: parse_cone_shape(&data["shape"]),
                        drop: data["drop"]
                            .as_str()
                            .filter(|&id| id != "null")
                            .map(str::to_owned),
                        projectile,
                    },
                );
                // CUSTOM_EXPLOSION uses the cartridge's own slot. Other
                // explosive rounds reference a standalone ammo_effect.
                let blast = if slot.effects.contains("CUSTOM_EXPLOSION") {
                    ExplosionStats::read(&data["explosion"])?
                } else {
                    slot.effects
                        .iter()
                        .filter_map(|id| rules.effects.get(id))
                        .copied()
                        .max_by_key(|effect| effect.damage)
                };
                if let Some(blast) = blast {
                    self.explosions.insert(item, blast);
                    let fiery = if slot.effects.contains("CUSTOM_EXPLOSION") {
                        data["explosion"]["fire"] == true
                    } else {
                        slot.effects.iter().any(|id| {
                            rules.effects.get(id) == Some(&blast) && rules.fiery.contains(id)
                        })
                    };
                    if fiery {
                        self.fiery_rounds.insert(item);
                    }
                }
            }
            "MAGAZINE" if def.battery.is_none() && data.get("ammo_type").is_some() => {
                let ammo_types = string_set(&data["ammo_type"]).context("invalid ammo_type")?;
                if !ammo_types.is_empty() {
                    self.magazines.insert(
                        item,
                        MagazineStats {
                            default_ammo: data["default_ammo"].as_str().map(str::to_owned).or_else(
                                || {
                                    ammo_types
                                        .first()
                                        .and_then(|ty| rules.default_ammo.get(ty))
                                        .cloned()
                                },
                            ),
                            count: number(data, "count", 0)?,
                            ammo_types,
                            capacity: positive(data, "capacity")?,
                            reload_time: number(data, "reload_time", 100)?,
                        },
                    );
                    if let Some(parent) = data["reloads_like"].as_str() {
                        self.aliases
                            .entry(parent.to_owned())
                            .or_default()
                            .insert(def.id.clone());
                    }
                }
            }
            "TOOL" => {
                self.payloads.follow(item, data);
                self.incendiaries.add(item, data);
                if let Some(action) = super::payloads::explosion_action(data) {
                    let blast = ExplosionStats::read(&action["explosion"])
                        .ok()
                        .flatten()
                        .or_else(|| ExplosionStats::legacy(&action["explosion"]));
                    self.payloads.add(item, def, action, blast);
                }
                let action = &data["use_action"];
                if action["type"] == "explosion" {
                    let pressure = ExplosionStats::read(&action["explosion"])?;
                    let blast = pressure.or_else(|| ExplosionStats::legacy(&action["explosion"]));
                    self.timed.insert(item, blast);
                    self.pulses.add(item, def, action, pressure);
                    if let Some(blast) = pressure {
                        self.explosions.insert(item, blast);
                    }
                } else if action["type"] == "transform" && action["active"] == true {
                    if let Some(target) = action["target"].as_str() {
                        let fuse = action["target_charges"]
                            .as_u64()
                            .map(u16::try_from)
                            .transpose()
                            .context("invalid target_charges")?;
                        if fuse.is_some() || action["set_timer"] == true {
                            self.transforms.push((item, target.to_owned(), fuse));
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// BN loads `ammo_data` of a liquid as the ammo slot of that item.
    fn read_liquid(&mut self, item: Item, def: &ItemDefinition, data: &Value, rules: &Rules) {
        let row = &data["ammo_data"];
        let Some(ammo_type) = row["ammo_type"].as_str() else {
            return;
        };
        let value = |key: &str, fallback: i32| number(row, key, fallback).unwrap_or(fallback);
        let mut projectile = Projectile {
            speed: value("speed", 1000),
            range: value("range", 0),
            dispersion: value("dispersion", 0),
            recoil: value("recoil", 0),
            ..Projectile::default()
        };
        if damage::assign(row, "damage", &mut projectile.damage).is_err() {
            return;
        }
        let effects = row["effects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect::<BTreeSet<_>>();
        let blast = effects
            .iter()
            .filter_map(|id| rules.effects.get(id).map(|blast| (id, *blast)))
            .max_by_key(|(_, blast)| blast.damage);
        if let Some((id, blast)) = blast {
            let fiery = rules.fiery.contains(id);
            self.liquid_blasts.insert(item, (blast, fiery));
        }
        self.liquid_ammo.insert(
            item,
            AmmoStats {
                loudness: match value("loudness", -1) {
                    n if n < 0 => projectile.loudness(),
                    n => n,
                },
                effects: super::FiringEffects::from_tags(&effects),
                ammo_type: ammo_type.to_owned(),
                default_for_type: rules.default_ammo.get(ammo_type) == Some(&def.id),
                dont_recover_one_in: 1,
                pellets: 1,
                half_angle: 0,
                cone: None,
                fields: rules.ammo.fields(&effects),
                drop: None,
                projectile,
            },
        );
    }

    fn read_cookoff(
        &mut self,
        item: Item,
        def: &ItemDefinition,
        data: &Value,
        effects: &BTreeSet<String>,
        rules: &Rules,
    ) {
        const COOKOFF: [&str; 2] = ["INCENDIARY", "COOKOFF"];
        const SPECIAL: [&str; 11] = [
            "EXPLOSIVE",
            "EXPLOSIVE_BIG",
            "EXPLOSIVE_HUGE",
            "EXPLOSIVE_SMALL",
            "FLASHBANG",
            "FRAG",
            "NAPALM",
            "NAPALM_BIG",
            "SMOKE",
            "SMOKE_BIG",
            "TOXICGAS",
        ];
        let explosion = &data["explosion"];
        // A record that the firing rules refuse stays without a blast here.
        let slot = ExplosionStats::read(explosion)
            .ok()
            .flatten()
            .or_else(|| ExplosionStats::legacy(explosion))
            .map(|stats| Burst {
                stats,
                fiery: explosion["fire"] == true,
            });
        let ammo = def.kind == "AMMO";
        let special = ammo && SPECIAL.iter().any(|&tag| effects.contains(tag));
        let rounds = special || ammo && COOKOFF.iter().any(|&tag| effects.contains(tag));
        let bursts = if special {
            effects
                .iter()
                .filter_map(|id| {
                    rules.effects.get(id).map(|&stats| Burst {
                        stats,
                        fiery: rules.fiery.contains(id),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let cookoff = Cookoff {
            explode_in_fire: data["explode_in_fire"] == true,
            rounds,
            slot,
            bursts,
            special: if special {
                rules.ammo.special(effects)
            } else {
                Default::default()
            },
        };
        if cookoff.triggers() || cookoff.slot.is_some() {
            self.cookoffs.insert(item, cookoff);
        }
    }

    pub(in crate::catalog) fn finish(&mut self, kinds: &BTreeMap<String, Item>, rules: &Rules) {
        self.unplayed = rules.ammo.unsupported();
        self.railgun = rules.ammo.fields(&["LIGHTNING".to_owned()].into());
        self.payloads.finish(kinds);
        for (item, id, fuse) in self.transforms.drain(..) {
            let Some(&active) = kinds.get(&id) else {
                continue;
            };
            self.pulses.link(item, active, &id, fuse);
            self.incendiaries.link(item, active, fuse);
            // Retain the original explicit-charge behavior for old saves.
            if let (Some(fuse), Some(&blast)) = (fuse, self.explosions.get(&active)) {
                self.explosions
                    .insert(item, ExplosionStats { fuse, ..blast });
            }
        }
        if !self.aliases.is_empty() {
            for mags in self
                .guns
                .values_mut()
                .chain(self.mounted.values_mut().map(|(_, gun)| gun))
                .flat_map(|gun| gun.magazines.values_mut())
            {
                let extra: Vec<_> = mags
                    .iter()
                    .filter_map(|id| self.aliases.get(id))
                    .flatten()
                    .cloned()
                    .collect();
                mags.extend(extra);
            }
            self.aliases.clear();
        }
    }
}

impl ExplosionStats {
    /// load_explosion_data converts a record with the older `power` into a
    /// damage, a radius and fragments. Charges that BN had lit and items that
    /// a blast sets off use it. A survivor who could throw these bombs would
    /// change earlier campaigns.
    fn legacy(data: &Value) -> Option<Self> {
        let shrapnel = &data["shrapnel"];
        Some(Self::from_power(
            data["power"].as_f64()?,
            data["distance_factor"].as_f64().unwrap_or(0.8),
            shrapnel.is_i64() || shrapnel.is_object(),
        ))
    }

    pub(crate) fn from_power(power: f64, distance_factor: f64, shrapnel: bool) -> Self {
        let damage = power as f32 * (2. / 15.);
        let factor = distance_factor as f32;
        let radius = f64::from(damage).powf(0.25) as f32 * (0.75_f32.ln() / factor.ln());
        let blast = Self::pressure(damage as u16, radius as u16);
        if shrapnel {
            Self {
                fragment_damage: blast.damage,
                fragment_range: (2. * radius) as u16,
                fragment_armor_percent: 300,
                ..blast
            }
        } else {
            blast
        }
    }

    pub(in crate::catalog) fn read(data: &Value) -> Result<Option<Self>> {
        // Older power/shrapnel records and actions such as EMP need other
        // effects. Only the explicit damage/radius and fragment schema is used.
        if data.get("damage").is_none() && data.get("fragment").is_none() {
            return Ok(None);
        }
        let fragment = &data["fragment"];
        let impact = &fragment["impact"];
        let multiplier = impact["armor_multiplier"].as_f64().unwrap_or(1.0);
        ensure!(
            multiplier.is_finite() && (0.0..=655.35).contains(&multiplier),
            "invalid fragment armor_multiplier"
        );
        Ok(Some(Self {
            damage: number(data, "damage", 0)?,
            radius: number(data, "radius", 0)?,
            fuse: 0,
            fragment_damage: number(impact, "amount", 0)?,
            fragment_range: number(fragment, "range", 0)?,
            fragment_type: impact
                .get("damage_type")
                .map(DamageType::deserialize)
                .transpose()?
                .unwrap_or(DamageType::Bullet),
            fragment_armor_percent: (multiplier * 100.0).round() as u16,
        }))
    }
}

/// A magazine can start partially loaded. Apply each inherited adjustment
/// once, as for a battery, and keep the separate reload time per round.
#[test]
fn inherited_magazine_count_is_adjusted_once_per_definition() {
    let data = crate::Catalog::from_json(
        r#"[
            {"type":"MAGAZINE","id":"half","copy-from":"extended",
             "proportional":{"count":0.5,"capacity":0.5,"reload_time":0.5}},
            {"type":"MAGAZINE","id":"extended","copy-from":"standard",
             "relative":{"count":2,"capacity":4,"reload_time":20}},
            {"type":"MAGAZINE","id":"standard","ammo_type":"9mm",
             "count":8,"capacity":12,"reload_time":60}
        ]"#,
    )
    .unwrap();
    for (id, expected) in [
        ("standard", (8, 12, 60)),
        ("extended", (10, 16, 80)),
        ("half", (5, 8, 40)),
    ] {
        let mag = data.magazine_stats(data.item_kind(id).unwrap()).unwrap();
        assert_eq!((mag.count, mag.capacity, mag.reload_time), expected, "{id}");
    }
}

/// Parse BN `"shape": ["cone", { "half_angle": N, "length": L }]`.
fn parse_cone_shape(value: &Value) -> Option<super::ConeShape> {
    let arr = value.as_array()?;
    if arr.first()?.as_str()? != "cone" {
        return None;
    }
    let obj = arr.get(1)?;
    let half_angle = u16::try_from(obj["half_angle"].as_u64()?).ok()?;
    let length = u16::try_from(obj["length"].as_u64()?).ok()?;
    (half_angle > 0 && length > 0).then_some(super::ConeShape { half_angle, length })
}
