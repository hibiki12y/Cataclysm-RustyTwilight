//! Loose ammunition belongs to a physical pack. A load belongs to the
//! magazine (or to the integral weapon), even while that magazine is fitted.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};

use super::{has_flag, Batch, Item, Outcome, Quantities, World};
use crate::{GunStats, Point, Side};

mod manual;
pub use manual::MagazineDisposition;
#[cfg(test)]
mod tests;

/// One carried pack or detached magazine in BN's default ammunition list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AmmoChoice {
    pub id: u64,
    pub kind: Item,
    pub ammo: Option<Item>,
    pub rounds: u16,
    /// The bandolier or magazine pouch displayed in the source column.
    pub holder: Option<Item>,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RangedWeaponState {
    pub weapon: Item,
    pub magazine: Option<Item>,
    pub magazine_id: Option<u64>,
    pub ammo: Option<Item>,
    pub rounds: u16,
    pub capacity: u16,
    pub range: u16,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Load {
    pub(super) ammo: Item,
    pub(super) rounds: u16,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Installed {
    pub(super) id: u64,
    pub(super) batch: Batch,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Ammunition {
    pub(super) condition: BTreeMap<u64, super::GunCondition>,
    pub(super) modes: BTreeMap<u64, String>,
    /// Physical weapon id to physical pack or magazine id.
    pub(super) preferred: BTreeMap<u64, u64>,
    pub(super) loads: BTreeMap<u64, Load>,
    pub(super) mods: BTreeMap<u64, Vec<Installed>>,
    pub(super) installed: BTreeMap<u64, Installed>,
}

/// What a turret gun holds.
pub(in crate::world) struct MountedLoad {
    /// The id and type of its magazine.
    pub magazine: Option<(u64, Item)>,
    /// The type and number of the rounds in the magazine or in the gun.
    pub rounds: Option<(Item, u16)>,
}

impl Ammunition {
    pub(super) fn has_payload(&self, id: u64) -> bool {
        self.installed.contains_key(&id) || self.loads.contains_key(&id)
    }
    pub(super) fn has_attachments(&self, id: u64) -> bool {
        self.installed.contains_key(&id) || self.mods.contains_key(&id)
    }
    pub(super) fn discard(&mut self, id: u64, quantities: &mut BTreeMap<Item, Quantities>) {
        self.loads.remove(&id);
        self.modes.remove(&id);
        self.preferred
            .retain(|&gun, source| gun != id && *source != id);
        self.condition.remove(&id);
        for part in self.mods.remove(&id).into_iter().flatten() {
            self.loads.remove(&part.id);
            quantities
                .get_mut(&part.batch.kind)
                .expect("installed gunmod")
                .total -= 1;
        }
        if let Some(mag) = self.installed.remove(&id) {
            self.loads.remove(&mag.id);
            self.preferred.retain(|_, source| *source != mag.id);
            quantities
                .get_mut(&mag.batch.kind)
                .expect("installed magazine")
                .total -= 1;
        }
    }
}

struct Reload {
    weapon: u64,
    insert: Option<u64>,
    source: Option<u64>,
    load: Load,
    cost: u32,
}

impl World<'_> {
    /// Grant a scenario item before time starts. A new survivor may start
    /// without pockets, just as a mission may start with a weapon in hand.
    pub fn give_starting_item(&mut self, kind: Item) -> Result<u64> {
        ensure!(
            self.elapsed_moves == 0 && self.hp > 0,
            "starting items require a live new survivor"
        );
        ensure!(
            self.item_definition(kind).is_some(),
            "unknown starting item"
        );
        ensure!(
            !self.needs_container(kind),
            "starting item requires a container"
        );
        self.insert_items(kind, 1, None)
    }

    /// An explicit starter kit takes priority over a profession's weapon.
    /// Keep the issued weapon and inserted magazine together. If the
    /// remaining pockets are full it is left on a reachable square.
    pub fn replace_starting_weapon(&mut self, id: u64) -> Result<()> {
        let Some(previous) = self.weapon_instance() else {
            return self.wield_starting_item(id);
        };
        let mut next = self.clone();
        if !matches!(next.toggle_instance(previous), Outcome::Stowed(_)) {
            let floor = std::iter::once(next.player)
                .chain(
                    crate::Direction::ALL
                        .into_iter()
                        .filter_map(|d| next.player.neighbor(d)),
                )
                .find(|&p| next.can_drop_at(p))
                .context("no room for the issued weapon")?;
            ensure!(
                matches!(next.drop_item(previous, 1, floor), Outcome::Dropped(_)),
                "cannot put down the issued weapon"
            );
        }
        next.wield_starting_item(id)?;
        *self = next;
        Ok(())
    }

    pub fn wield_starting_item(&mut self, id: u64) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.hp > 0 && self.weapon().is_none(),
            "starting weapon requires empty hands before play"
        );
        let it = self
            .instance(id)
            .filter(|it| it.position.is_none() && !it.equipped)
            .ok_or_else(|| anyhow::anyhow!("starting weapon must be carried"))?;
        ensure!(
            self.grip_stats(it.kind).is_some() && !self.incompatible_gear(it),
            "cannot wield starting item {}",
            self.item_id(it.kind)
        );
        self.items.isolate(id);
        self.items.equip_weapon(Some(id));
        Ok(())
    }

    /// The number of rounds in one loose pack, never its aggregate stack count.
    pub fn loose_rounds(&self, id: u64) -> Option<u16> {
        let kind = self.items.batch(id)?.1.kind;
        self.map.catalog().ammo_stats(kind)?;
        Some(
            self.items
                .portions
                .get(&id)
                .copied()
                .unwrap_or(self.item_definition(kind)?.default_charges.max(1)),
        )
    }

    /// A detached magazine retains the same rounds when dropped or reinserted.
    pub fn magazine_load(&self, id: u64) -> Option<(Item, u16)> {
        let load = self.items.ammo.loads.get(&id)?;
        // A magazine in a cargo hold is not among the batches.
        let kind = match self.items.cargo.get(&id) {
            Some(batch) => batch.kind,
            None => match self.items.batch(id) {
                Some((_, batch)) => batch.kind,
                // Nor is one inside another item, as in an imported torch.
                None => self.items.nested.get(id)?.kind,
            },
        };
        self.map.catalog().magazine_stats(kind)?;
        Some((load.ammo, load.rounds))
    }

    pub(in crate::world) fn ammunition_dimensions(
        &self,
        id: u64,
        kind: Item,
        base: (u64, u64),
    ) -> (u64, u64) {
        if let Some(&rounds) = self.items.portions.get(&id) {
            let def = self.item_definition(kind).expect("loose ammunition");
            return (def.weight_for(rounds), def.volume_for(rounds));
        }
        self.fitted_dimensions(id, kind, base, &self.mod_kinds(id))
    }

    pub(super) fn fitted_dimensions(
        &self,
        id: u64,
        kind: Item,
        base: (u64, u64),
        parts: &[Item],
    ) -> (u64, u64) {
        let storage = &self.items.ammo;
        let (mut weight, mut volume) = base;
        let mut extra_weight = 0u64;
        let mut holder = id;
        if let Some(mag) = storage.installed.get(&id) {
            holder = mag.id;
            let def = self.item_definition(mag.batch.kind).expect("magazine");
            // A running tool keeps the well its loaded cell occupied when off.
            // A borrowed cell still needs room in the pack when it returns.
            let well = if self.item_state(id).is_some_and(|state| state.loaded_cell) {
                self.item_definition(kind).map_or(0, |d| d.magazine_well_ml)
            } else {
                self.map
                    .catalog()
                    .gun_stats(kind)
                    .map_or(0, |gun| gun.magazine_well_ml)
            };
            extra_weight = def.weight_for(1);
            volume = volume.saturating_add(def.volume_for(1).saturating_sub(well));
        }
        if self.gun_mods_enabled()
            && (!parts.is_empty() || self.map.catalog().integral_mods(kind).next().is_some())
        {
            let exact = self.in_wave(crate::gates::ITEMS_METAL_CUTTING);
            (weight, volume) =
                self.map
                    .catalog()
                    .fitted_dimensions(kind, parts, (weight, volume), exact);
        }
        weight = weight.saturating_add(extra_weight);
        if let Some(load) = storage.loads.get(&holder) {
            let def = self.item_definition(load.ammo).expect("loaded ammunition");
            weight = weight.saturating_add(def.weight_for(load.rounds));
            volume = volume.saturating_add(self.belt_volume(id, kind, holder, load));
        }
        (weight, volume)
    }

    /// BN `item::volume`: a disintegrating belt is as big as its rounds, and
    /// in a gun it adds what does not go into the magazine well. CRT counts
    /// an empty belt 1 ml, which this replaces.
    fn belt_volume(&self, id: u64, kind: Item, holder: u64, load: &Load) -> u64 {
        if !self.in_wave(crate::world::gates::VEH_LOOT) {
            return 0;
        }
        let belt = self
            .items
            .ammo
            .installed
            .get(&id)
            .map_or(kind, |mag| mag.batch.kind);
        let Some(def) = self
            .item_definition(belt)
            .filter(|def| def.flags.contains("MAG_BELT") && def.flags.contains("MAG_DESTROY"))
        else {
            return 0;
        };
        let rounds = self
            .item_definition(load.ammo)
            .map_or(0, |d| d.volume_for(load.rounds));
        if holder == id {
            return rounds.saturating_sub(def.volume_for(1));
        }
        let well = self.map.catalog().gun_stats(kind);
        let well = well.map_or(0, |gun| gun.magazine_well_ml);
        let empty = def.volume_for(1).saturating_sub(well);
        rounds.saturating_sub(well).saturating_sub(empty)
    }

    pub(super) fn accepts_round(
        &self,
        gun: &GunStats,
        magazine: Option<Item>,
        round: Item,
    ) -> bool {
        let catalog = self.map.catalog();
        let Some(stats) = catalog.ammo_for_holder(round, magazine.is_none().then_some(gun)) else {
            return false;
        };
        if !gun.accepts_ammo(stats) {
            return false;
        }
        match magazine {
            None => gun.integral() || gun.reload_and_shoot,
            Some(mag) => {
                gun.magazines
                    .get(&stats.ammo_type)
                    .is_some_and(|ids| ids.contains(self.item_id(mag)))
                    && catalog
                        .magazine_stats(mag)
                        .is_some_and(|m| m.accepts_ammo(stats))
            }
        }
    }

    /// The preferred physical source can be temporarily unavailable, such as
    /// a magazine currently fitted to the weapon.
    pub fn preferred_ammo(&self, weapon: u64) -> Option<u64> {
        self.items.ammo.preferred.get(&weapon).copied()
    }

    /// Check saved references only after all zones have been restored. A
    /// dropped gun, stowed pack or inserted magazine keeps its physical id.
    pub(super) fn preference_fits(&self, weapon: u64, source: u64) -> bool {
        let Some(gun) = self
            .kind_anywhere(weapon)
            .and_then(|kind| self.fitted_gun(weapon, kind, 0))
        else {
            return false;
        };
        let Some(kind) = self.kind_anywhere(source).or_else(|| {
            self.items
                .ammo
                .installed
                .values()
                .find(|m| m.id == source)
                .map(|m| m.batch.kind)
        }) else {
            return false;
        };
        let data = self.map.catalog();
        data.ammo_stats(kind)
            .is_some_and(|ammo| gun.accepts_ammo(ammo))
            || (data.magazine_stats(kind).is_some() && gun.accepts_magazine(self.item_id(kind)))
    }

    /// Like BN's include_potential and include_empty_mags, include compatible
    /// ammunition even when a reload would first require removing a magazine.
    pub fn default_ammo_sources(&self) -> Vec<AmmoChoice> {
        let Some(weapon) = self.firing_weapon_id().filter(|&id| id != 0) else {
            return Vec::new();
        };
        self.ammo_choices_for(weapon)
    }

    fn ammo_choices_for(&self, weapon: u64) -> Vec<AmmoChoice> {
        if !self.ranged_enabled() || self.hp == 0 {
            return Vec::new();
        }
        let Some(gun) = self.firing_gun(weapon) else {
            return Vec::new();
        };
        let data = self.map.catalog();
        let preferred = self.preferred_ammo(weapon);
        let accepts = |kind| data.ammo_stats(kind).is_some_and(|a| gun.accepts_ammo(a));
        let mut choices = Vec::new();
        for (host, id, kind, rounds) in self.bandolier_packs() {
            if accepts(kind) {
                choices.push(AmmoChoice {
                    id,
                    kind,
                    ammo: Some(kind),
                    rounds,
                    holder: self.items.batch(host).map(|(_, b)| b.kind),
                    selected: preferred == Some(id),
                });
            }
        }
        for item in self.accessible_instances(false) {
            let (id, kind) = (item.id, item.kind);
            let away = item.equipped && !self.worn_at_hand(&item);
            if id == weapon || away || self.holds_solids(id) {
                continue;
            }
            let (ammo, rounds) = if accepts(kind) {
                (Some(kind), self.loose_rounds(id).unwrap_or_default())
            } else if gun.accepts_magazine(self.item_id(kind))
                && data.magazine_stats(kind).is_some()
            {
                match self.magazine_load(id) {
                    Some((ammo, n)) if self.accepts_round(&gun, Some(kind), ammo) => {
                        (Some(ammo), n)
                    }
                    Some(_) => continue,
                    None => (None, 0),
                }
            } else {
                continue;
            };
            choices.push(AmmoChoice {
                id,
                kind,
                ammo,
                rounds,
                holder: None,
                selected: preferred == Some(id),
            });
        }
        choices
    }

    /// Picking the marked source again clears the preference. This action
    /// never draws ammunition, advances time or changes the weapon's load.
    pub fn select_default_ammo(&mut self, source: u64) -> Result<bool> {
        let weapon = self
            .firing_weapon_id()
            .filter(|&id| id != 0)
            .context("no wielded gun")?;
        ensure!(
            self.default_ammo_sources().iter().any(|s| s.id == source),
            "unavailable ammunition"
        );
        Ok(self.toggle_ammo(weapon, source))
    }

    fn toggle_ammo(&mut self, weapon: u64, source: u64) -> bool {
        if self.preferred_ammo(weapon) == Some(source) {
            self.items.ammo.preferred.remove(&weapon);
            return false;
        }
        self.items.isolate(weapon);
        self.items.ammo.preferred.insert(weapon, source);
        true
    }

    fn loose_source(
        &self,
        weapon: u64,
        gun: &GunStats,
        magazine: Option<Item>,
        current: Option<Item>,
    ) -> Option<(u64, Load)> {
        let accepts = |kind| {
            current.map_or(true, |ammo| ammo == kind) && self.accepts_round(gun, magazine, kind)
        };
        if let Some(id) = self.preferred_ammo(weapon) {
            if let Some((_, batch)) = self.items.batch(id) {
                if batch.position.is_none() && accepts(batch.kind) {
                    if let Some(rounds) = self.loose_rounds(id) {
                        return Some((
                            id,
                            Load {
                                ammo: batch.kind,
                                rounds,
                            },
                        ));
                    }
                }
            } else if let Some((_, _, ammo, rounds)) =
                self.bandolier_source(|kind, held| held == id && accepts(kind))
            {
                return Some((id, Load { ammo, rounds }));
            }
        }
        // BN offers the pack that is quickest to draw first.
        let stored = self.bandolier_source(|kind, _| accepts(kind));
        if let Some((_, pack, ammo, rounds)) = stored {
            return Some((pack, Load { ammo, rounds }));
        }
        self.items.batches().find_map(|(id, batch)| {
            if batch.position.is_some() || !accepts(batch.kind) {
                return None;
            }
            let rounds = self.loose_rounds(id)?;
            Some((
                id,
                Load {
                    ammo: batch.kind,
                    rounds,
                },
            ))
        })
    }

    /// Id zero belongs to an integrated weapon, never an inventory batch.
    /// Keep the shotgun's internal load on the body even when it is stowed.
    fn gun_load_at(&self, holder: u64) -> Option<Load> {
        if holder == 0 {
            let (ammo, rounds) = self.shotgun_shells()?;
            return Some(Load { ammo, rounds });
        }
        self.items.ammo.loads.get(&holder).copied()
    }

    /// The rounds in a gun, or in its magazine, wherever the gun is.
    pub(super) fn rounds_in_gun(&self, gun: u64) -> u16 {
        let holder = self.items.ammo.installed.get(&gun).map_or(gun, |m| m.id);
        self.gun_load_at(holder).map_or(0, |load| load.rounds)
    }

    fn clear_gun_load(&mut self, holder: u64, load: Load) {
        if holder == 0 {
            self.set_shotgun_shells(load.ammo, 0);
        } else {
            self.items.ammo.loads.remove(&holder);
        }
    }

    pub fn ranged_weapon(&self, id: u64) -> Option<RangedWeaponState> {
        if !self.ranged_enabled() {
            return None;
        }
        let weapon = if id == 0 {
            self.shotgun_arm()?
        } else {
            self.items.batch(id)?.1.kind
        };
        let catalog = self.map.catalog();
        let gun = &*self.firing_gun(id)?;
        if let Some(state) = self.ups_ranged(id, gun) {
            return Some(state);
        }
        let installed = self.items.ammo.installed.get(&id);
        let magazine = installed.map(|m| m.batch.kind);
        let magazine_id = installed.map(|m| m.id);
        let load = self.gun_load_at(magazine_id.unwrap_or(id));
        let capacity = if let Some(mag) = magazine {
            catalog.magazine_stats(mag)?.capacity
        } else if gun.reload_and_shoot {
            gun.clip_size.max(gun.ammo_to_fire)
        } else {
            gun.clip_size
        };
        let ammo = load.map(|l| l.ammo).or_else(|| {
            if !gun.reload_and_shoot || self.weapon_instance() != Some(id) {
                return None;
            }
            let (_, source) = self.loose_source(id, gun, None, None)?;
            (source.rounds >= gun.ammo_to_fire).then_some(source.ammo)
        });
        let strength = self.survivor.map_or(8, |s| s.strength);
        let range = ammo
            .and_then(|a| catalog.configured_shot(gun, a, strength))
            .map_or(0, |shot| shot.range);
        Some(RangedWeaponState {
            weapon,
            magazine,
            magazine_id,
            ammo,
            rounds: load.map_or(0, |l| l.rounds),
            capacity,
            range,
        })
    }

    pub fn wielded_ranged(&self) -> Option<RangedWeaponState> {
        if self.ranged_enabled() && self.mech_weapon().is_some() {
            return self.mech_ranged();
        }
        self.ranged_weapon(self.firing_weapon_id()?)
    }

    /// BN prices obtaining the selected quantity separately from inserting it.
    pub(in crate::world) fn round_handling(&self, ammo: Item, count: u16) -> u32 {
        let def = self.item_definition(ammo).expect("round");
        let left = self.hand_encumbrance(Side::Left);
        let right = self.hand_encumbrance(Side::Right);
        let strength = self.survivor.map_or(8, |s| s.strength);
        let penalty = if def.flags.contains("ALWAYS_TWOHAND")
            || def.weight_for(count) / 113_000 > u64::from(strength) * 4
        {
            left + right
        } else {
            left.min(right)
        };
        ((def.volume_for(count) / 20).min(200) as u32 + penalty).min(300)
    }

    fn insert_cost(
        &self,
        gun: &GunStats,
        kind: Item,
        strength: u8,
        rounds: u16,
        ammo: Item,
        skill: u8,
    ) -> (u32, u32) {
        let (handling, insert, _) = self.magazine_handling(kind, strength, rounds, ammo);
        (
            100 + handling,
            gun.reload_cost_with_skill(strength, insert, skill),
        )
    }

    /// Handling, insertion penalty (including bulky magazines), and mass.
    /// Both automatic and selected reloads handle the same physical magazine.
    fn magazine_handling(
        &self,
        kind: Item,
        strength: u8,
        rounds: u16,
        ammo: Item,
    ) -> (u32, u32, u64) {
        let def = self.item_definition(kind).expect("magazine");
        let left = self.hand_encumbrance(Side::Left);
        let right = self.hand_encumbrance(Side::Right);
        let mass = def
            .weight_for(1)
            .saturating_add(self.item_definition(ammo).expect("ammo").weight_for(rounds));
        let penalty =
            if def.flags.contains("ALWAYS_TWOHAND") || mass / 113_000 > u64::from(strength) * 4 {
                left + right
            } else {
                left.min(right)
            };
        let handling = ((def.volume_for(1) / 20).min(200) as u32 + penalty).min(300);
        let insert = if def.flags.contains("MAG_BULKY") {
            handling * 3 / 2
        } else {
            handling
        };
        (handling, insert, mass)
    }

    fn plan_reload(&self) -> Result<Reload, Outcome> {
        if !self.ranged_enabled() || self.hp == 0 {
            return Err(Outcome::Blocked);
        }
        self.plan_reload_of(self.firing_weapon_id().ok_or(Outcome::NoGun)?)
    }

    /// The reload of one carried gun, wielded or borrowed from a turret.
    fn plan_reload_of(&self, weapon: u64) -> Result<Reload, Outcome> {
        let current = self.ranged_weapon(weapon).ok_or(Outcome::NoGun)?;
        let catalog = self.map.catalog();
        let gun = &*self.firing_gun(weapon).ok_or(Outcome::NoGun)?;
        let strength = self.survivor.map_or(8, |s| s.strength);
        let mut insert = None;
        let mut magazine = current.magazine;
        let mut capacity = current.capacity;
        if !gun.integral() && !gun.reload_and_shoot && magazine.is_none() {
            // Prefer a loaded magazine. Do not choose an empty magazine of
            // another supported caliber if it cannot use the carried rounds.
            let mut compatible = false;
            let preferred = self.preferred_ammo(weapon);
            let mut loaded_choice = false;
            for batch in self.accessible_instances(false) {
                let id = batch.id;
                // An installed magazine has no place in a save for solids.
                if !gun.accepts_magazine(self.item_id(batch.kind)) || self.holds_solids(id) {
                    continue;
                }
                let Some(stats) = catalog.magazine_stats(batch.kind) else {
                    continue;
                };
                compatible = true;
                let loaded = self.items.ammo.loads.get(&id);
                let selected = if let Some(l) = loaded {
                    if !self.accepts_round(gun, Some(batch.kind), l.ammo) {
                        continue;
                    }
                    preferred == Some(id)
                } else {
                    let Some((pack, _)) = self.loose_source(weapon, gun, Some(batch.kind), None)
                    else {
                        continue;
                    };
                    preferred == Some(id) || preferred == Some(pack)
                };
                if !selected && (loaded_choice || (insert.is_some() && loaded.is_none())) {
                    continue;
                }
                magazine = Some(batch.kind);
                capacity = stats.capacity;
                insert = Some(id);
                loaded_choice = loaded.is_some();
                if selected || (loaded_choice && preferred.is_none()) {
                    break;
                }
            }
            if insert.is_none() {
                return Err(if compatible {
                    Outcome::NoAmmo
                } else {
                    Outcome::NoMagazine
                });
            }
        }
        let holder = insert.or(current.magazine_id).unwrap_or(weapon);
        let existing = self.gun_load_at(holder);
        let mut cost = 0_u32;
        let (source, load) = if let (Some(_), Some(load)) = (insert, existing) {
            (None, load)
        } else {
            let remaining = capacity.saturating_sub(current.rounds);
            if remaining == 0 {
                return Err(Outcome::MagazineFull);
            }
            let (pack, available) = self
                .loose_source(weapon, gun, magazine, existing.map(|l| l.ammo))
                .ok_or(Outcome::NoAmmo)?;
            let quantity = if gun.reload_one && magazine.is_none() {
                1
            } else {
                available.rounds.min(remaining)
            };
            let h = self.round_handling(available.ammo, quantity);
            let accurate = self.in_wave(crate::gates::W_QUICK_RELOAD_COST);
            let reload = if let Some(mag) = magazine {
                let stats = catalog.magazine_stats(mag).ok_or(Outcome::NoMagazine)?;
                if accurate {
                    stats.reload_cost_with_skill(quantity, h, self.skill("gun"))
                } else {
                    stats.reload_cost(quantity, h)
                }
            } else if accurate {
                gun.reload_cost_with_skill(strength, h, self.skill(&gun.skill))
            } else {
                gun.reload_cost(strength, h)
            };
            // A round in a bandolier takes the draw of that bandolier.
            let stored = self.bandolier_source(|_, held| held == pack);
            let obtain = stored
                .and_then(|(host, ..)| self.bandolier_draw_cost(host, pack))
                .unwrap_or(100 + h);
            cost = obtain.saturating_add(reload);
            if current.magazine_id.is_some() {
                cost = cost.saturating_add(if accurate { gun.reload_time } else { 100 });
            }
            (
                Some(pack),
                Load {
                    ammo: available.ammo,
                    rounds: quantity,
                },
            )
        };
        let mut added = self
            .item_definition(load.ammo)
            .expect("round")
            .weight_for(load.rounds);
        if let (Some(_), Some(mag)) = (insert, magazine) {
            let skill = if self.in_wave(crate::gates::W_QUICK_RELOAD_COST) {
                self.skill(&gun.skill)
            } else {
                0
            };
            let (obtain, insert_cost) =
                self.insert_cost(gun, mag, strength, load.rounds, load.ammo, skill);
            cost = cost.saturating_add(obtain).saturating_add(insert_cost);
            added =
                added.saturating_add(self.item_definition(mag).expect("magazine").weight_for(1));
        }
        // Turrets, worn guns, and the integral arm have no carried weapon to support.
        if weapon != 0
            && self.weapon_instance() == Some(weapon)
            && self.hands_restricted()
            && !self.items.mounted.is_some_and(|m| m.0 == weapon)
        {
            let item = self.instance(weapon).expect("weapon");
            if self.needs_two_hands(item, self.dimensions(item).0.saturating_add(added)) {
                return Err(Outcome::HandsBusy);
            }
        }
        if self.fouled_reload(weapon) {
            cost = cost.saturating_add(2500);
        }
        Ok(Reload {
            weapon,
            insert,
            source,
            load,
            cost,
        })
    }

    /// Raw moves for the next reload with the current physical inventory.
    pub fn reload_cost(&self) -> Option<u32> {
        Some(self.plan_reload().ok()?.cost)
    }

    pub(super) fn spend_loose(&mut self, id: u64, count: u16) {
        if self.items.nested.get(id).is_some() {
            return self.spend_stored_rounds(id, count);
        }
        let left = self.loose_rounds(id).expect("source pack") - count;
        self.items.isolate(id);
        if left == 0 {
            self.items.consume_one(id);
        } else {
            self.items.portions.insert(id, left);
        }
    }

    pub(in crate::world) fn install_magazine(&mut self, weapon: u64, id: u64) {
        // A nested magazine already left the carried item count when it
        // went into the pouch. Its ammunition stays attached to the same id.
        let batch = if self.is_nested(id) {
            self.items.nested.remove(id)
        } else {
            self.take_off_worn(id);
            let batch = *self.items.isolate(id);
            self.items.remove_batch(id);
            self.items
                .quantities
                .get_mut(&batch.kind)
                .expect("carried magazine")
                .carried -= 1;
            batch
        };
        self.items
            .ammo
            .installed
            .insert(weapon, Installed { id, batch });
    }

    pub(in crate::world) fn reload(&mut self) -> Result<u32, Outcome> {
        let plan = self.plan_reload()?;
        Ok(self.apply_reload(plan))
    }

    /// Reload a turret gun from the carried stock and report the move cost.
    pub(in crate::world) fn reload_mounted(&mut self, weapon: u64) -> Result<u32, Outcome> {
        self.with_mounted(weapon, |w| {
            let plan = w.plan_reload_of(weapon)?;
            Ok(w.apply_reload(plan))
        })
        .map_err(|_| Outcome::NoGun)?
    }

    fn apply_reload(&mut self, plan: Reload) -> u32 {
        let Reload {
            weapon,
            insert,
            source,
            load,
            cost,
        } = plan;
        if let Some(id) = insert {
            self.install_magazine(weapon, id);
        }
        if let Some(id) = source {
            self.spend_loose(id, load.rounds);
            if weapon == 0 {
                let old = self.shotgun_shells().map_or(0, |(_, n)| n);
                self.set_shotgun_shells(load.ammo, old + load.rounds);
                return cost;
            }
            let holder = self
                .items
                .ammo
                .installed
                .get(&weapon)
                .map_or(weapon, |mag| mag.id);
            self.items
                .ammo
                .loads
                .entry(holder)
                .and_modify(|l| l.rounds += load.rounds)
                .or_insert(load);
        }
        self.loosen_debris(weapon);
        cost
    }

    /// Where a part or a round goes that comes out of something. `weight_mg` is
    /// what the load does not count yet.
    pub(super) fn return_location(
        &self,
        weight_mg: u64,
        volume: u64,
    ) -> Result<Option<Point>, Outcome> {
        if self.limited_inventory() {
            let load = self.load();
            if load.volume_ml.saturating_add(volume) > load.storage_ml
                || !self.keeps_loose(weight_mg)
            {
                if !self.can_drop_at(self.player) {
                    return Err(Outcome::NoStorage);
                }
                return Ok(Some(self.player));
            }
        }
        Ok(None)
    }

    /// BN `damage_item` spills a destroyed weapon: the magazine and the loaded
    /// rounds fall where the weapon was. Removable gunmods are destroyed with
    /// it, and CRT has no physical mod of another kind.
    pub(in crate::world::items) fn spill_gun(&mut self, weapon: u64) -> Result<()> {
        let Some((_, batch)) = self.items.batch(weapon) else {
            return Ok(());
        };
        let place = batch.position.unwrap_or(self.player);
        let rounds = self.items.ammo.loads.remove(&weapon);
        let magazine = self.items.ammo.installed.remove(&weapon);
        if let Some(mut part) = magazine {
            part.batch.position = Some(place);
            self.items.insert_batch(part.id, part.batch);
        }
        if let Some(load) = rounds {
            if self.map.catalog().ammo_stats(load.ammo).is_none() {
                self.place_loose_liquid(place, load.ammo, load.rounds, None)?;
            } else {
                let id = self.insert_items(load.ammo, 1, Some(place))?;
                self.items.portions.insert(id, load.rounds);
            }
        }
        Ok(())
    }

    pub(in crate::world) fn unload(&mut self) -> Result<u32, Outcome> {
        let weapon = self.firing_weapon_id().ok_or(Outcome::NoGun)?;
        let current = self.ranged_weapon(weapon).ok_or(Outcome::NoGun)?;
        let catalog = self.map.catalog();
        let gun = &*self.firing_gun(weapon).ok_or(Outcome::NoGun)?;
        let strength = self.survivor.map_or(8, |s| s.strength);
        if let Some(mag) = self.items.ammo.installed.get(&weapon) {
            let kind = mag.batch.kind;
            let def = self.item_definition(kind).expect("installed magazine");
            let position = self.return_location(0, def.volume_for(1))?;
            let cost = self
                .insert_cost(
                    gun,
                    kind,
                    strength,
                    current.rounds,
                    current.ammo.unwrap_or(kind),
                    0,
                )
                .1;
            self.eject_magazine(weapon, position);
            return Ok((cost / 2).max(1));
        }
        let (holder, magazine) = if gun.integral() || gun.reload_and_shoot {
            (weapon, None)
        } else {
            self.items
                .batches()
                .find_map(|(id, b)| {
                    let load = self.items.ammo.loads.get(&id)?;
                    (b.position.is_none() && self.accepts_round(gun, Some(b.kind), load.ammo))
                        .then_some((id, Some(b.kind)))
                })
                .ok_or(Outcome::NoAmmo)?
        };
        let load = self.gun_load_at(holder).ok_or(Outcome::NoAmmo)?;
        let h = self.round_handling(load.ammo, load.rounds);
        let cost = if let Some(kind) = magazine {
            catalog
                .magazine_stats(kind)
                .ok_or(Outcome::NoMagazine)?
                .reload_cost(load.rounds, h)
        } else {
            gun.reload_cost(strength, h)
        };
        self.recover_rounds(holder, load, false)?;
        Ok((cost / 2).clamp(1, 200))
    }

    fn eject_magazine(&mut self, weapon: u64, position: Option<Point>) {
        let mut mag = self
            .items
            .ammo
            .installed
            .remove(&weapon)
            .expect("installed magazine");
        mag.batch.position = position;
        self.items.insert_batch(mag.id, mag.batch);
        if position.is_none() {
            self.items
                .quantities
                .get_mut(&mag.batch.kind)
                .expect("installed magazine")
                .carried += 1;
        }
    }

    /// A heavy load recovered from the ground goes straight back there.
    fn recover_rounds(&mut self, holder: u64, load: Load, drop: bool) -> Result<(), Outcome> {
        let def = self.item_definition(load.ammo).expect("round");
        if self.map.catalog().ammo_stats(load.ammo).is_none() {
            // Filling may touch several vessels before running out of room.
            // Leave the reservoir and every vessel intact on failure.
            let mut next = self.clone();
            next.clear_gun_load(holder, load);
            next.fill_product(load.ammo, load.rounds, 0, &mut Vec::new())
                .map_err(|_| Outcome::NoStorage)?;
            *self = next;
            return Ok(());
        }
        let existing = self.items.batches().find_map(|(id, b)| {
            // Loaded rounds have no state, so they join only a plain pack.
            if drop || !b.carried(load.ammo) || self.items.native.get(id).is_some() {
                return None;
            }
            let old = self.loose_rounds(id)?;
            let new = old.checked_add(load.rounds)?;
            (new <= def.default_charges.max(1)).then_some((id, old, new))
        });
        if let Some((id, old, new)) = existing {
            if self
                .return_location(0, def.volume_for(new).saturating_sub(def.volume_for(old)))?
                .is_none()
            {
                self.items.isolate(id);
                self.items.portions.insert(id, new);
                self.clear_gun_load(holder, load);
                return Ok(());
            }
        }
        let position = if drop {
            Some(self.player)
        } else {
            self.return_location(0, def.volume_for(load.rounds))?
        };
        let id = self
            .insert_items(load.ammo, 1, position)
            .map_err(|_| Outcome::Blocked)?;
        self.items.portions.insert(id, load.rounds);
        self.clear_gun_load(holder, load);
        Ok(())
    }

    pub(in crate::world) fn mounted_load(&self, weapon: u64) -> MountedLoad {
        let magazine = self
            .items
            .ammo
            .installed
            .get(&weapon)
            .map(|m| (m.id, m.batch.kind));
        let holder = magazine.map_or(weapon, |m| m.0);
        let load = self.items.ammo.loads.get(&holder);
        MountedLoad {
            magazine,
            rounds: load.map(|l| (l.ammo, l.rounds)),
        }
    }

    #[cfg_attr(not(test), allow(dead_code))] // Used by `load_turret`.
    pub(in crate::world) fn set_mounted_load(&mut self, weapon: u64, ammo: Item, rounds: u16) {
        let holder = self.mounted_load(weapon).magazine.map_or(weapon, |m| m.0);
        if rounds == 0 {
            self.items.ammo.loads.remove(&holder);
        } else {
            self.items.ammo.loads.insert(holder, Load { ammo, rounds });
        }
    }

    pub(in crate::world) fn take_mounted_rounds(&mut self, weapon: u64, count: u16) {
        let holder = self.mounted_load(weapon).magazine.map_or(weapon, |m| m.0);
        if let Some(load) = self.items.ammo.loads.get_mut(&holder) {
            load.rounds = load.rounds.saturating_sub(count);
            if load.rounds == 0 {
                self.items.ammo.loads.remove(&holder);
            }
        }
    }

    /// Empty a turret gun into the carried stock, or onto the floor when
    /// nothing more fits. An installed magazine comes out with its rounds.
    /// The result is the move cost.
    pub(in crate::world) fn unload_mounted(&mut self, weapon: u64) -> Result<u32, Outcome> {
        let kind = self.cargo_item(weapon).ok_or(Outcome::NoGun)?.kind;
        let gun = self.mounted_stats(weapon, kind).ok_or(Outcome::NoGun)?;
        let strength = self.survivor.map_or(8, |s| s.strength);
        let MountedLoad {
            magazine,
            rounds: load,
        } = self.mounted_load(weapon);
        if let Some((id, mag)) = magazine {
            let def = self.item_definition(mag).expect("installed magazine");
            let (ammo, rounds) = load.unwrap_or((mag, 0));
            let inside = self.item_definition(ammo).expect("round");
            let weight = def.weight_for(1).saturating_add(inside.weight_for(rounds));
            let position = self.return_location(weight, def.volume_for(1))?;
            let cost = self.insert_cost(&gun, mag, strength, rounds, ammo, 0).1;
            let mut installed = self
                .items
                .ammo
                .installed
                .remove(&weapon)
                .expect("installed magazine");
            installed.batch.position = position;
            self.items.insert_batch(id, installed.batch);
            if position.is_none() {
                self.items
                    .quantities
                    .get_mut(&mag)
                    .expect("installed magazine")
                    .carried += 1;
            }
            return Ok((cost / 2).max(1));
        }
        let (ammo, rounds) = load.ok_or(Outcome::NoAmmo)?;
        let def = self.item_definition(ammo).expect("round");
        let h = self.round_handling(ammo, rounds);
        let cost = gun.reload_cost(strength, h);
        let existing = self.items.batches().find_map(|(id, b)| {
            if !b.carried(ammo) || self.items.native.get(id).is_some() {
                return None;
            }
            let old = self.loose_rounds(id)?;
            let new = old.checked_add(rounds)?;
            (new <= def.default_charges.max(1)).then_some((id, old, new))
        });
        let grown = existing.filter(|&(_, old, new)| {
            let added = def.volume_for(new).saturating_sub(def.volume_for(old));
            matches!(
                self.return_location(def.weight_for(rounds), added),
                Ok(None)
            )
        });
        if let Some((id, _, new)) = grown {
            self.items.isolate(id);
            self.items.portions.insert(id, new);
        } else {
            let position = self.return_location(def.weight_for(rounds), def.volume_for(rounds))?;
            let id = self
                .insert_items(ammo, 1, position)
                .map_err(|_| Outcome::Blocked)?;
            self.items.portions.insert(id, rounds);
        }
        self.items.ammo.loads.remove(&weapon);
        Ok((cost / 2).clamp(1, 200))
    }

    pub(in crate::world) fn consume_round(&mut self) -> Option<Item> {
        if let Some(arm) = self.shotgun_arm() {
            let required = self.map.catalog().gun_stats(arm)?.ammo_to_fire;
            let (ammo, rounds) = self.shotgun_shells()?;
            self.set_shotgun_shells(ammo, rounds.checked_sub(required)?);
            return Some(ammo);
        }
        let weapon = self.firing_weapon_id().filter(|&id| id != 0)?;
        let gun = self.fitted_gun_stats(weapon)?;
        let drain = self.ups_drain(weapon);
        if drain > self.gun_power() {
            return None;
        }
        if self.fires_power(weapon, &gun) {
            self.draw_gun_power(drain);
            return Some(self.items.batch(weapon)?.1.kind);
        }
        let required = gun.ammo_to_fire;
        let holder = self
            .items
            .ammo
            .installed
            .get(&weapon)
            .map_or(weapon, |m| m.id);
        let loaded = self.items.ammo.loads.get(&holder).map_or(0, |l| l.rounds);
        if loaded < required {
            if !gun.reload_and_shoot {
                return None;
            }
            let plan = self.plan_reload().ok()?;
            if plan.load.rounds < required - loaded {
                return None;
            }
            self.reload().ok()?;
        }
        let load = self.items.ammo.loads.get_mut(&holder)?;
        let ammo = load.ammo;
        load.rounds -= required;
        if load.rounds == 0 {
            self.items.ammo.loads.remove(&holder);
        }
        self.draw_gun_power(drain);
        Some(ammo)
    }

    pub fn can_throw(&self, id: u64) -> bool {
        self.ranged_enabled()
            && self.hp > 0
            && self.mount_powered()
            && self.instance(id).is_some_and(|it| {
                it.position.is_none()
                    && (!it.equipped
                        || self.weapon_instance() == Some(id)
                        || self.can_throw_worn(id))
                    && !self.needs_container(it.kind)
                    && self.item_definition(it.kind).is_some()
            })
    }

    /// BN `plthrow` also takes a garment that can come off. What the pockets
    /// of the others cannot hold keeps it on, as for a drop.
    fn can_throw_worn(&self, id: u64) -> bool {
        self.in_wave(crate::world::gates::ITEMS_THROW_WORN)
            && self.worn_armor_ids().any(|worn| worn == id)
            && matches!(
                self.dress_change(id),
                Outcome::Removed(_) | Outcome::NoStorage
            )
            && self.drop_cost(id, 1).is_ok()
    }

    /// Take the garment off that is about to leave the survivor.
    pub(in crate::world) fn take_off_worn(&mut self, id: u64) {
        if self.worn_armor_ids().any(|worn| worn == id) {
            self.items.worn.remove(id);
            self.took_off(id);
        }
    }

    pub(in crate::world) fn can_land(&self, position: Point) -> bool {
        self.map
            .at(position)
            .is_some_and(|c| !has_flag(c, "NOITEM") && !has_flag(c, "SEALED"))
    }

    pub(in crate::world) fn recover_projectile(&mut self, position: Point, ammo: Item) -> bool {
        if !self.can_land(position) || self.map.catalog().ammo_stats(ammo).is_none() {
            return false;
        }
        let Ok(id) = self.insert_items(ammo, 1, Some(position)) else {
            return false;
        };
        self.items.portions.insert(id, 1);
        true
    }

    pub(in crate::world) fn release_thrown(&mut self, id: u64, landing: Option<Point>) -> bool {
        if !self.can_throw(id) || landing.is_some_and(|p| !self.can_land(p)) {
            return false;
        }
        let item = self.instance(id).expect("throwable item");
        if let Some(position) = landing {
            if self.loose_rounds(id).is_some_and(|n| n > 1) {
                if !self.recover_projectile(position, item.kind) {
                    return false;
                }
                self.items.native.divide(id, self.items.last_id);
                self.spend_loose(id, 1);
            } else {
                let Some(id) = self.thrown_piece(id) else {
                    return false;
                };
                let count = self.instance(id).map_or(item.count, |it| it.count);
                let outcome = self.place_carried(id, count, position);
                if matches!(outcome, Outcome::Dropped(_)) {
                    self.trigger_drop_action(id, position);
                    return true;
                }
                return false;
            }
        } else if self.holds_piles() && self.throws_one_charge(id) {
            self.consume_material(id, 1);
        } else {
            self.items.isolate(id);
            if self.items.weapon == Some(id) {
                self.items.equip_weapon(None);
            }
            self.items.consume_one(id);
        }
        true
    }

    /// What flies of this pack: one charge as an item of its own.
    fn thrown_piece(&mut self, id: u64) -> Option<u64> {
        match self.throws_one_charge(id) {
            true => self.divide_pack(id, 1).ok(),
            false => Some(id),
        }
    }
}
