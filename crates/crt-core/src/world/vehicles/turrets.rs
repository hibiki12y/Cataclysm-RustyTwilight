//! Vehicle turrets, after BN `vehicle/turret.cpp`: which gun a part mounts,
//! what it can fire, why it cannot, and how it is loaded and set. The shot is
//! in `world/ranged/turret.rs`.
//!
//! A turret that nobody has used keeps no state: its gun is the factory gun of
//! the part. The first change issues that gun as a physical item in the cargo
//! registry, so that rounds, magazine, mode and wear stay with the gun.
mod auto;

use super::{
    systems::{Case, System},
    BrokenPart, Vehicle, VehiclePart, World,
};
use crate::{
    fingerprint::Fingerprint, random::Random, world::gates, GunStats, Item, Outcome, Point,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;

/// What one turret part keeps once it was used.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TurretState {
    /// The mounted gun in the cargo registry.
    pub(super) gun: u64,
    /// The chosen liquid of a turret that draws from tanks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) liquid: Option<String>,
    /// Whether automatic targeting is enabled for this turret.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) auto_fire: bool,
}

/// One turret part of one vehicle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TurretRef {
    pub vehicle: u32,
    pub part: usize,
}

/// How the survivor reaches a turret.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TurretPost {
    /// From the controls: BN's targeting computer fires it.
    Controls,
    /// By hand, standing or sitting on its square.
    Hand,
}

/// Why a turret refuses. No time passes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TurretFault {
    Broken,
    /// Its gun has no rules here, or the campaign has no turrets.
    Unsupported,
    NoAmmo,
    /// Charges needed for the burst and charges in the batteries, in kJ.
    NoPower {
        need_kj: u32,
        have_kj: u64,
    },
    OutOfRange,
    NotAtControls,
    /// A manual mount, and the survivor is elsewhere.
    HandOnly,
    ArmedHands,
    OutOfReach,
    NoMagazine,
    Full,
    Empty,
    TanksOnly,
    NoUnload,
    NoStorage,
    /// The survivor cannot act at all.
    Blocked,
}

/// What the client shows of one turret.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TurretView {
    pub at: TurretRef,
    /// The square of the part on the active floor.
    pub square: Point,
    pub gun: Item,
    /// The mount only takes a hand.
    pub hand_only: bool,
    /// Draws liquid from the tanks and takes no rounds.
    pub tanks: bool,
    pub ammo: Option<Item>,
    /// Liquids that the tanks can feed to this gun now.
    pub liquids: Vec<Item>,
    /// Rounds in the gun, or units of the liquid in the tanks.
    pub rounds: u64,
    /// Zero for tanks and for a gun without rounds.
    pub capacity: u16,
    pub mode: String,
    pub modes: usize,
    pub shots: u16,
    pub range: u16,
    /// Battery charges for one shot.
    pub power_kj: u32,
    pub post: Result<TurretPost, TurretFault>,
    /// Why the turret itself cannot fire, wherever the survivor is.
    pub ready: Option<TurretFault>,
}

/// The gun of one turret part and the rounds it would fire.
pub(in crate::world) struct TurretGun<'a> {
    pub kind: Item,
    pub stats: Cow<'a, GunStats>,
    /// The issued item, or `None` for an unused factory gun.
    pub item: Option<u64>,
    pub tanks: bool,
    /// Battery charges for one shot.
    pub power_kj: u32,
}

impl TurretGun<'_> {
    /// BN `ammo_required`: a gun without an ammo type takes no rounds.
    pub fn required(&self) -> u16 {
        if self.stats.ammo_types.is_empty() {
            0
        } else {
            self.stats.ammo_to_fire
        }
    }
}

/// The order in which `m` steps through the firing modes of a gun.
fn mode_order(mode: &str) -> u8 {
    match mode {
        "DEFAULT" => 0,
        "AUTO" => 1,
        _ => 2,
    }
}

/// Compatible ammunition (and optional existing magazine) resolved from
/// `part.contents` before the factory turret gun item is issued.
struct ContentAmmo {
    ammo_idx: usize,
    round: Item,
    rounds: u16,
    mag_idx: Option<usize>,
    mag_kind: Option<Item>,
    capacity: u16,
}

impl<'a> World<'a> {
    pub fn turrets_enabled(&self) -> bool {
        self.fleet.is_some() && self.ranged_enabled() && self.in_wave(gates::VEH_TURRET_MANUAL)
    }

    /// The turret parts of a vehicle in part order, broken ones too.
    pub fn vehicle_turrets(&self, vehicle: u32) -> Vec<TurretRef> {
        let (Some(fleet), Some(v)) = (&self.fleet, self.vehicle(vehicle)) else {
            return Vec::new();
        };
        if !self.turrets_enabled() || v.zone != self.active_zone() || v.folded_item.is_some() {
            return Vec::new();
        }
        let is_turret = |p: &VehiclePart| fleet.data.part_def(p).flags.contains("TURRET");
        v.parts
            .iter()
            .enumerate()
            .filter(|(_, p)| is_turret(p))
            .map(|(part, _)| TurretRef { vehicle, part })
            .collect()
    }

    /// The issued gun of a turret part.
    pub(super) fn turret_gun_of(part: &VehiclePart) -> Option<u64> {
        part.systems.turret.as_ref().map(|t| t.gun)
    }

    fn turret_part(&self, at: TurretRef) -> Result<(&Vehicle, &VehiclePart), TurretFault> {
        let turrets = self.vehicle_turrets(at.vehicle);
        if !turrets.contains(&at) {
            return Err(TurretFault::Unsupported);
        }
        let v = self.vehicle(at.vehicle).ok_or(TurretFault::Unsupported)?;
        Ok((v, &v.parts[at.part]))
    }

    pub(in crate::world) fn turret_square(&self, at: TurretRef) -> Option<Point> {
        let (v, part) = self.turret_part(at).ok()?;
        v.position(part.offset)
    }

    pub(in crate::world) fn turret_gun(&self, at: TurretRef) -> Result<TurretGun<'a>, TurretFault> {
        let (_, part) = self.turret_part(at)?;
        let data = &self.fleet.as_ref().expect("turrets").data;
        let definition = &data.parts()[&part.part];
        let catalog = self.map.catalog();
        let kind = catalog
            .item_kind(&definition.item)
            .ok_or(TurretFault::Unsupported)?;
        let (power_kj, plain) = catalog.mounted_gun(kind).ok_or(TurretFault::Unsupported)?;
        let item = part.systems.turret.as_ref().map(|t| t.gun);
        let stats = match item {
            Some(id) => self.mounted_stats(id, kind),
            None if self.gun_mods_enabled() => {
                let parts: Vec<_> = catalog.default_mods(kind).collect();
                self.assembled_on_mount(kind, &parts).ok()
            }
            None => Some(Cow::Borrowed(plain)),
        }
        .ok_or(TurretFault::Unsupported)?;
        Ok(TurretGun {
            kind,
            stats,
            item,
            tanks: definition.flags.contains("USE_TANKS"),
            power_kj,
        })
    }

    /// The liquids in working tanks that this gun can fire at least once.
    fn turret_liquids(&self, at: TurretRef, gun: &TurretGun<'_>) -> Vec<Item> {
        let (Ok((v, _)), true) = (self.turret_part(at), gun.tanks) else {
            return Vec::new();
        };
        let catalog = self.map.catalog();
        let mut names: Vec<&str> = v
            .parts
            .iter()
            .filter(|p| p.hp > 0 && p.charges > 0)
            .filter_map(|p| p.fuel.as_deref())
            .collect();
        names.sort_unstable();
        names.dedup();
        names
            .into_iter()
            .filter(|name| v.fuel(name) >= u64::from(gun.required()))
            .filter_map(|name| catalog.item_kind(name))
            .filter(|&kind| {
                catalog
                    .loaded_ammo(kind)
                    .is_some_and(|round| gun.stats.accepts_ammo(round))
            })
            .collect()
    }

    /// First compatible ammunition stored directly in `part.contents` by BN
    /// import before the turret gun item has been issued, preferring any
    /// compatible magazine already present in `part.contents`.
    fn turret_content_ammo(&self, at: TurretRef, gun: &TurretGun<'_>) -> Option<ContentAmmo> {
        if gun.tanks
            || gun.required() == 0
            || gun.item.is_some()
            || !self.in_wave(gates::B_VEHICLE_CONTENTS)
        {
            return None;
        }
        let (_, part) = self.turret_part(at).ok()?;
        if part.hp == 0 || part.contents.is_empty() {
            return None;
        }
        let catalog = self.map.catalog();
        let (ammo_idx, round, raw_charges, ammo_type) =
            part.contents.iter().enumerate().find_map(|(idx, entry)| {
                let kind = catalog.item_kind(&entry.id)?;
                let stats = catalog.ammo_stats(kind)?;
                if !gun.stats.accepts_ammo(stats) || entry.charges == 0 {
                    return None;
                }
                Some((idx, kind, entry.charges, stats.ammo_type.as_str()))
            })?;
        let (mag_idx, mag_kind, capacity) = if gun.stats.integral() {
            (None, None, gun.stats.clip_size)
        } else {
            let allowed = gun.stats.magazines.get(ammo_type)?;
            let existing = part.contents.iter().enumerate().find_map(|(idx, entry)| {
                if idx == ammo_idx || entry.charges == 0 || !allowed.iter().any(|n| n == &entry.id)
                {
                    return None;
                }
                let kind = catalog.item_kind(&entry.id)?;
                let cap = catalog.magazine_stats(kind)?.capacity;
                Some((Some(idx), Some(kind), cap))
            });
            match existing {
                Some(found) => found,
                None => {
                    let count = raw_charges.min(u32::from(u16::MAX)) as u16;
                    let kind = self.pick_turret_magazine(gun, round, count).ok()?;
                    let cap = catalog.magazine_stats(kind)?.capacity;
                    (None, Some(kind), cap)
                }
            }
        };
        let rounds = raw_charges
            .min(u32::from(capacity))
            .min(u32::from(u16::MAX)) as u16;
        (rounds > 0).then_some(ContentAmmo {
            ammo_idx,
            round,
            rounds,
            mag_idx,
            mag_kind,
            capacity,
        })
    }

    /// Choose the magazine for `round` and `count` following BN `ammo_set`.
    fn pick_turret_magazine(&self, gun: &TurretGun<'_>, round: Item, count: u16) -> Result<Item> {
        let catalog = self.map.catalog();
        let stats = catalog.ammo_stats(round).context("not a round")?;
        let fits: Vec<_> = gun
            .stats
            .magazines
            .get(&stats.ammo_type)
            .into_iter()
            .flatten()
            .filter_map(|name| {
                let kind = catalog.item_kind(name)?;
                Some((catalog.magazine_stats(kind)?.capacity, kind, name))
            })
            .collect();
        let preset = gun.stats.default_magazine.as_ref();
        fits.iter()
            .find(|m| Some(m.2) == preset)
            .or_else(|| fits.iter().filter(|m| m.0 >= count).min_by_key(|m| m.0))
            .or_else(|| fits.iter().max_by_key(|m| m.0))
            .map(|m| m.1)
            .context("no magazine")
    }

    /// BN `turret_data::ammo_current`.
    pub(in crate::world) fn turret_round(
        &self,
        at: TurretRef,
        gun: &TurretGun<'_>,
    ) -> Option<Item> {
        if !gun.tanks {
            return gun
                .item
                .and_then(|id| self.mounted_load(id).rounds)
                .map(|l| l.0)
                .or_else(|| self.turret_content_ammo(at, gun).map(|c| c.round));
        }
        let (_, part) = self.turret_part(at).ok()?;
        let data = &self.fleet.as_ref()?.data;
        let catalog = self.map.catalog();
        let options = self.turret_liquids(at, gun);
        let chosen = part.systems.turret.as_ref().and_then(|t| t.liquid.clone());
        let preset = data.parts()[&part.part]
            .extra
            .get::<String>("default_ammo")
            .ok()
            .flatten();
        chosen
            .into_iter()
            .chain(preset)
            .chain(gun.stats.default_ammo.clone())
            .filter_map(|name| catalog.item_kind(&name))
            .find(|kind| options.contains(kind))
            .or_else(|| options.first().copied())
    }

    /// Rounds that the turret can draw on now.
    pub(in crate::world) fn turret_rounds(&self, at: TurretRef, gun: &TurretGun<'_>) -> u64 {
        if !gun.tanks {
            return gun
                .item
                .and_then(|id| self.mounted_load(id).rounds)
                .map_or_else(
                    || {
                        self.turret_content_ammo(at, gun)
                            .map_or(0, |c| u64::from(c.rounds))
                    },
                    |l| u64::from(l.1),
                );
        }
        let Ok((v, _)) = self.turret_part(at) else {
            return 0;
        };
        self.turret_round(at, gun)
            .map_or(0, |kind| v.fuel(self.item_id(kind)))
    }

    pub(in crate::world) fn turret_mode(&self, gun: &TurretGun<'_>) -> String {
        gun.item
            .and_then(|id| self.items.ammo_mode(id))
            .filter(|mode| self.burst_fire_enabled() && gun.stats.modes.contains_key(*mode))
            .map_or_else(|| "DEFAULT".to_owned(), str::to_owned)
    }

    pub(in crate::world) fn turret_shots(&self, gun: &TurretGun<'_>) -> u16 {
        if !self.burst_fire_enabled() {
            return 1;
        }
        let mode = self.turret_mode(gun);
        gun.stats.modes.get(&mode).copied().unwrap_or(1).max(1)
    }

    /// BN `turret_data::range`.
    pub(in crate::world) fn turret_range(&self, at: TurretRef, gun: &TurretGun<'_>) -> u16 {
        let round = self
            .turret_round(at, gun)
            .and_then(|kind| self.map.catalog().loaded_ammo(kind));
        crate::Catalog::turret_range(&gun.stats, round)
    }

    /// The state of the turret itself, in BN's order of `query`.
    pub(in crate::world) fn turret_state_fault(&self, at: TurretRef) -> Option<TurretFault> {
        let (v, part) = match self.turret_part(at) {
            Ok(found) => found,
            Err(fault) => return Some(fault),
        };
        if part.hp == 0 {
            return Some(TurretFault::Broken);
        }
        let gun = match self.turret_gun(at) {
            Ok(gun) => gun,
            Err(fault) => return Some(fault),
        };
        let required = u64::from(gun.required());
        if required > 0 && self.turret_rounds(at, &gun) < required {
            return Some(TurretFault::NoAmmo);
        }
        let need_kj = gun.power_kj.saturating_mul(self.turret_shots(&gun).into());
        if need_kj > 0 {
            let have_kj = self.vehicle_network_charge_j(v.id).unwrap_or(0) / 1000;
            if u64::from(need_kj) > have_kj {
                return Some(TurretFault::NoPower { need_kj, have_kj });
            }
        }
        None
    }

    /// Where the survivor fires this turret from. They do not walk there.
    pub(in crate::world) fn turret_post(&self, at: TurretRef) -> Result<TurretPost, TurretFault> {
        let square = self.turret_square(at).ok_or(TurretFault::Unsupported)?;
        let (v, part) = self.turret_part(at)?;
        let data = &self.fleet.as_ref().expect("turrets").data;
        let manual = v
            .parts
            .iter()
            .any(|p| p.offset == part.offset && data.parts()[&p.part].flags.contains("MANUAL"));
        let aboard = self.boarded_vehicle().is_some_and(|b| b.id == v.id);
        let fleet = self.fleet.as_ref().expect("turrets");
        // Animal reins do not operate electronic turret consoles (`CONTROLS` only).
        let driving = aboard && !fleet.state.passenger_only && v.seat(data) == Some(self.player);
        let here = self.player == square;
        if driving && !manual {
            return Ok(TurretPost::Controls);
        }
        if !here {
            return Err(if manual {
                TurretFault::HandOnly
            } else {
                TurretFault::NotAtControls
            });
        }
        if self.weapon_instance().is_some() || self.mech_weapon().is_some() {
            return Err(TurretFault::ArmedHands);
        }
        // BN lets nobody who drives fire a gun that takes both hands.
        if driving {
            let gun = self.turret_gun(at)?;
            let def = self
                .item_definition(gun.kind)
                .ok_or(TurretFault::Unsupported)?;
            let strength = self.survivor().map_or(8, |s| s.strength);
            if def.flags.contains("ALWAYS_TWOHAND")
                || def.weight_for(1) / 113_000 > u64::from(strength) * 4
            {
                return Err(TurretFault::HandOnly);
            }
        }
        Ok(TurretPost::Hand)
    }

    /// Whether a working laser designator shares the square of this turret.
    pub(in crate::world) fn turret_designator(&self, at: TurretRef) -> bool {
        let (Ok((v, part)), Some(fleet)) = (self.turret_part(at), &self.fleet) else {
            return false;
        };
        v.working(&fleet.data)
            .any(|(p, d)| p.offset == part.offset && d.flags.contains("LASER_DESIGNATOR"))
    }

    pub fn turret(&self, at: TurretRef) -> Option<TurretView> {
        let square = self.turret_square(at)?;
        let gun = self.turret_gun(at).ok()?;
        let (v, part) = self.turret_part(at).ok()?;
        let data = &self.fleet.as_ref()?.data;
        let manual = v
            .parts
            .iter()
            .any(|p| p.offset == part.offset && data.parts()[&p.part].flags.contains("MANUAL"));
        let ammo = self.turret_round(at, &gun);
        let capacity = if gun.tanks || gun.required() == 0 {
            0
        } else {
            self.turret_capacity(at, &gun)
        };
        Some(TurretView {
            at,
            square,
            gun: gun.kind,
            hand_only: manual,
            tanks: gun.tanks,
            ammo,
            liquids: self.turret_liquids(at, &gun),
            rounds: self.turret_rounds(at, &gun),
            capacity,
            mode: self.turret_mode(&gun),
            modes: if self.burst_fire_enabled() {
                gun.stats.modes.len()
            } else {
                1
            },
            shots: self.turret_shots(&gun),
            range: self.turret_range(at, &gun),
            power_kj: gun.power_kj,
            post: self.turret_post(at),
            ready: self.turret_state_fault(at),
        })
    }

    fn turret_capacity(&self, at: TurretRef, gun: &TurretGun<'_>) -> u16 {
        let catalog = self.map.catalog();
        if gun.item.is_none() {
            if let Some(loaded) = self.turret_content_ammo(at, gun) {
                return loaded.capacity;
            }
        }
        let magazine = gun
            .item
            .and_then(|id| self.mounted_load(id).magazine)
            .map(|m| m.1)
            .or_else(|| {
                let name = gun.stats.default_magazine.as_ref()?;
                catalog.item_kind(name)
            });
        magazine
            .and_then(|m| catalog.magazine_stats(m))
            .map_or(gun.stats.clip_size, |m| m.capacity)
    }

    /// Issue the factory gun of a part that nobody has used yet, migrating any
    /// compatible ammunition and existing magazine imported into `part.contents`.
    pub(in crate::world) fn issue_turret_gun(&mut self, at: TurretRef) -> Result<u64> {
        let gun = self.turret_gun(at).ok().context("no turret")?;
        if let Some(id) = gun.item {
            return Ok(id);
        }
        let migrate = self.turret_content_ammo(at, &gun);
        let kind = gun.kind;
        let id = self.insert_items(kind, 1, None)?;
        self.store_cargo(id)?;
        self.set_turret_gun(at, id);
        if let Some(loaded) = migrate {
            if let Some(mag_kind) = loaded.mag_kind {
                let mag = self.insert_items(mag_kind, 1, None)?;
                self.install_magazine(id, mag);
            }
            self.set_mounted_load(id, loaded.round, loaded.rounds);
            let contents = &mut self.vehicle_mut(at.vehicle).parts[at.part].contents;
            let mut removals = vec![(loaded.ammo_idx, u32::from(loaded.rounds))];
            if let Some(mag_idx) = loaded.mag_idx.filter(|&m| m != loaded.ammo_idx) {
                removals.push((mag_idx, 1));
            }
            removals.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
            for (idx, used) in removals {
                if contents[idx].charges <= used {
                    contents.remove(idx);
                } else {
                    contents[idx].charges -= used;
                }
            }
        }
        Ok(id)
    }

    fn set_turret_gun(&mut self, at: TurretRef, gun: u64) {
        self.vehicle_mut(at.vehicle).parts[at.part].systems.turret = Some(TurretState {
            gun,
            liquid: None,
            auto_fire: false,
        });
    }

    /// BN `place_spawn_items`: the turrets of a new vehicle come with the
    /// ammunition of its blueprint (`ammo`, `ammo_types`, `ammo_qty`). Each
    /// turret draws from a stream of its own.
    pub(super) fn stock_turrets(&mut self, ids: &[u32], seed: u64) -> Result<()> {
        if !self.turrets_enabled() || !self.in_wave(gates::VEH_LOOT) {
            return Ok(());
        }
        let data = self
            .fleet
            .as_ref()
            .context("vehicles disabled")?
            .data
            .clone();
        for &id in ids {
            let v = self
                .vehicle(id)
                .context("missing generated vehicle")?
                .clone();
            let Some(prototype) = data.prototypes().get(&v.prototype) else {
                continue;
            };
            for mount in prototype.deck(v.level()) {
                let chance = mount.extra.get::<u64>("ammo")?.unwrap_or(0);
                if chance == 0 {
                    continue;
                }
                let Some(at) = self
                    .vehicle_turrets(id)
                    .into_iter()
                    .find(|t| v.parts[t.part].offset == mount.offset)
                else {
                    continue;
                };
                // Never issue or attach a gun onto a destroyed turret mount (#484).
                if v.parts[at.part].hp == 0 {
                    continue;
                }
                let mut hash = Fingerprint::new();
                hash.record(&(
                    "turret ammo",
                    seed,
                    &v.zone,
                    &v.prototype,
                    v.origin,
                    v.facing,
                    mount.offset,
                ))?;
                let mut rng = Random(hash.finish());
                if rng.below(100) >= chance {
                    continue;
                }
                let types = match mount.extra.get::<Value>("ammo_types")? {
                    Some(Value::String(one)) => vec![one],
                    Some(many) => serde_json::from_value(many)?,
                    None => Vec::new(),
                };
                let gun = self.turret_gun(at).ok().context("no turret gun")?;
                let chosen = if types.is_empty() {
                    gun.stats.default_ammo.clone()
                } else {
                    Some(types[rng.below(types.len() as u64) as usize].clone())
                };
                let catalog = self.map.catalog();
                let Some(round) = chosen.and_then(|name| catalog.item_kind(&name)) else {
                    continue;
                };
                // Without a quantity BN fills the gun.
                let count = match mount.extra.get::<[i64; 2]>("ammo_qty")? {
                    Some([low, high]) if low >= 0 && high >= low => {
                        (low as u64 + rng.below((high - low) as u64 + 1)).min(u16::MAX.into())
                            as u16
                    }
                    _ => u16::MAX,
                };
                let fits = !gun.tanks
                    && catalog
                        .ammo_stats(round)
                        .is_some_and(|a| gun.stats.accepts_ammo(a));
                if fits && count > 0 {
                    self.load_turret(at, round, count)?;
                }
            }
        }
        Ok(())
    }

    /// Put a carried gun into an unused turret, with whatever it holds.
    // Until the vehicle import (`b-vehicle-contents`) calls it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::world) fn mount_gun(&mut self, at: TurretRef, gun: u64) -> Result<()> {
        let kind = self.turret_gun(at).ok().context("no turret")?.kind;
        let part = &self.vehicle(at.vehicle).context("no vehicle")?.parts[at.part];
        ensure!(
            part.systems.turret.is_none() && self.instance(gun).is_some_and(|it| it.kind == kind),
            "wrong gun for this turret"
        );
        self.store_cargo(gun)?;
        self.set_turret_gun(at, gun);
        Ok(())
    }

    /// BN `item::ammo_set` for the gun of a turret: a gun with its own store
    /// takes at most its capacity; a gun that uses magazines keeps the one it
    /// has, or gets its default one, or the smallest that holds `count`, else
    /// the largest. Returns the rounds that went in.
    pub(in crate::world) fn load_turret(
        &mut self,
        at: TurretRef,
        round: Item,
        count: u16,
    ) -> Result<u16> {
        ensure!(
            self.vehicle(at.vehicle)
                .is_some_and(|v| v.parts[at.part].hp > 0),
            "cannot load a broken turret"
        );
        let integral = {
            let gun = self.turret_gun(at).ok().context("no turret")?;
            let catalog = self.map.catalog();
            let stats = catalog.ammo_stats(round).context("not a round")?;
            ensure!(
                !gun.tanks && gun.stats.accepts_ammo(stats),
                "wrong round for this turret"
            );
            gun.stats.integral()
        };
        let id = self.issue_turret_gun(at)?;
        let installed = self.mounted_load(id).magazine;
        let mut magazine = None;
        let capacity = {
            let gun = self.turret_gun(at).ok().context("no turret")?;
            if let Some((_, mag)) = installed {
                self.map
                    .catalog()
                    .magazine_stats(mag)
                    .context("no magazine rules")?
                    .capacity
            } else if integral {
                gun.stats.clip_size
            } else {
                let kind = self.pick_turret_magazine(&gun, round, count)?;
                magazine = Some(kind);
                self.map
                    .catalog()
                    .magazine_stats(kind)
                    .context("no magazine rules")?
                    .capacity
            }
        };
        let rounds = count.min(capacity);
        if let Some(kind) = magazine {
            let mag = self.insert_items(kind, 1, None)?;
            self.install_magazine(id, mag);
        }
        self.set_mounted_load(id, round, rounds);
        Ok(rounds)
    }

    /// The common start of an action on one turret by its side.
    fn turret_access(&self, at: TurretRef) -> Result<TurretGun<'a>, TurretFault> {
        if !self.turrets_enabled() || self.hp == 0 {
            return Err(TurretFault::Blocked);
        }
        let square = self.turret_square(at).ok_or(TurretFault::Unsupported)?;
        if self.turret_part(at)?.1.hp == 0 {
            return Err(TurretFault::Broken);
        }
        let gun = self.turret_gun(at)?;
        if !self.can_access_items(square) {
            return Err(TurretFault::OutOfReach);
        }
        Ok(gun)
    }

    /// Load the turret from the carried stock. BN `can_reload`.
    pub fn reload_turret(&mut self, at: TurretRef) -> Result<(), TurretFault> {
        let gun = self.turret_access(at)?;
        if gun.tanks {
            return Err(TurretFault::TanksOnly);
        }
        if gun.required() == 0 {
            return Err(TurretFault::NoAmmo);
        }
        let mut next = self.clone();
        next.clear_action_feedback();
        let id = next
            .issue_turret_gun(at)
            .map_err(|_| TurretFault::Blocked)?;
        let cost = next.reload_mounted(id).map_err(|outcome| match outcome {
            Outcome::NoAmmo => TurretFault::NoAmmo,
            Outcome::NoMagazine => TurretFault::NoMagazine,
            Outcome::MagazineFull => TurretFault::Full,
            _ => TurretFault::Blocked,
        })?;
        next.advance_time(cost).map_err(|_| TurretFault::Blocked)?;
        *self = next;
        Ok(())
    }

    /// Take the rounds or the magazine back. BN `can_unload`.
    pub fn unload_turret(&mut self, at: TurretRef) -> Result<(), TurretFault> {
        let gun = self.turret_access(at)?;
        if gun.tanks {
            return Err(TurretFault::TanksOnly);
        }
        if self
            .item_definition(gun.kind)
            .is_some_and(|d| d.flags.contains("NO_UNLOAD"))
        {
            return Err(TurretFault::NoUnload);
        }
        let has_content = self.turret_content_ammo(at, &gun).is_some();
        if gun.item.is_none() && !has_content {
            return Err(TurretFault::Empty);
        }
        let mut next = self.clone();
        next.clear_action_feedback();
        let id = next
            .issue_turret_gun(at)
            .map_err(|_| TurretFault::Blocked)?;
        let held = next.mounted_load(id);
        let (magazine, load) = (held.magazine, held.rounds);
        if magazine.is_none() && load.is_none() {
            return Err(TurretFault::Empty);
        }
        let cost = next.unload_mounted(id).map_err(|outcome| match outcome {
            Outcome::NoStorage => TurretFault::NoStorage,
            _ => TurretFault::Blocked,
        })?;
        next.advance_time(cost).map_err(|_| TurretFault::Blocked)?;
        *self = next;
        Ok(())
    }

    /// Step to the next firing mode. It costs no time, as for a held gun.
    pub fn cycle_turret_mode(&mut self, at: TurretRef) -> Result<(), TurretFault> {
        let (_, part) = self.turret_part(at)?;
        if self.hp == 0 || part.hp == 0 {
            return Err(TurretFault::Broken);
        }
        let gun = self.turret_gun(at)?;
        if !self.burst_fire_enabled() || gun.stats.modes.len() < 2 {
            return Err(TurretFault::Unsupported);
        }
        let mode = self.turret_mode(&gun);
        let mut modes: Vec<_> = gun.stats.modes.keys().collect();
        modes.sort_by_key(|m| mode_order(m));
        let index = modes.iter().position(|&m| *m == mode).unwrap_or(0);
        let chosen = modes[(index + 1) % modes.len()].clone();
        let mut next = self.clone();
        let id = next
            .issue_turret_gun(at)
            .map_err(|_| TurretFault::Blocked)?;
        next.items
            .set_ammo_mode(id, (chosen != "DEFAULT").then_some(chosen));
        *self = next;
        Ok(())
    }

    /// Choose the next liquid that the tanks can feed to this turret.
    pub fn cycle_turret_liquid(&mut self, at: TurretRef) -> Result<(), TurretFault> {
        let (_, part) = self.turret_part(at)?;
        if self.hp == 0 || part.hp == 0 {
            return Err(TurretFault::Broken);
        }
        let gun = self.turret_gun(at)?;
        let liquids = self.turret_liquids(at, &gun);
        if liquids.len() < 2 {
            return Err(TurretFault::Unsupported);
        }
        let current = self.turret_round(at, &gun);
        let index = liquids.iter().position(|&l| Some(l) == current);
        let chosen = liquids[index.map_or(0, |i| (i + 1) % liquids.len())];
        let name = self.item_id(chosen).to_owned();
        let mut next = self.clone();
        next.issue_turret_gun(at)
            .map_err(|_| TurretFault::Blocked)?;
        if let Some(state) = &mut next.vehicle_mut(at.vehicle).parts[at.part].systems.turret {
            state.liquid = Some(name);
        }
        *self = next;
        Ok(())
    }
}

/// A turret state names a working turret, its own gun and a liquid it takes.
fn check(case: &Case<'_, '_>) -> Result<()> {
    let Case {
        world,
        vehicle,
        data,
        ..
    } = *case;
    let catalog = world.map.catalog();
    for part in &vehicle.parts {
        let Some(state) = &part.systems.turret else {
            continue;
        };
        let definition = &data.parts()[&part.part];
        ensure!(
            part.hp > 0 && definition.flags.contains("TURRET"),
            "gun on a part that is no working turret"
        );
        let item = world.cargo_item(state.gun).context("missing turret gun")?;
        ensure!(
            item.count == 1 && catalog.item_kind(&definition.item) == Some(item.kind),
            "wrong turret gun"
        );
        if let Some(liquid) = &state.liquid {
            let (_, gun) = catalog
                .mounted_gun(item.kind)
                .context("unknown turret gun")?;
            let round = catalog
                .item_kind(liquid)
                .and_then(|kind| catalog.loaded_ammo(kind));
            ensure!(
                definition.flags.contains("USE_TANKS")
                    && round.is_some_and(|r| gun.accepts_ammo(r)),
                "wrong turret liquid"
            );
        }
        ensure!(
            !state.auto_fire || world.in_wave(gates::VEH_TURRET_AUTO),
            "auto turret needs the rules of VEH_TURRET_AUTO"
        );
        let manual = vehicle
            .parts
            .iter()
            .any(|p| p.offset == part.offset && data.parts()[&p.part].flags.contains("MANUAL"));
        ensure!(
            !state.auto_fire || !manual,
            "manual turret cannot use automatic targeting"
        );
    }
    Ok(())
}

/// BN leaves fragments of a broken part: its gun, mods and rounds are gone.
fn broken(world: &mut World<'_>, event: &BrokenPart) {
    let part = &mut world.vehicle_mut(event.vehicle).parts[event.part];
    if let Some(state) = part.systems.turret.take() {
        world.discard_cargo_item(state.gun);
    }
}

pub(super) const ROW: System = System {
    name: "turret",
    wave: gates::VEH_TURRET_MANUAL,
    reads: &["default_ammo"],
    check: Some(check),
    pass: auto::pass,
    broken,
    ..System::NONE
};

#[cfg(test)]
mod tests;
