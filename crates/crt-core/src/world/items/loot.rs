//! Make one drawn piece of vehicle cargo as physical objects, load it as
//! `vehicle::place_spawn_items` does and put it into its compartment. What
//! does not fit is destroyed, as `vehicle::add_item` destroys it.
#[cfg(test)]
use super::found::separate;
use super::{ammunition::Load, Item, World};
use crate::{
    crafting::Alterations, mapgen::FoundPiece, random::Random, Catalog, GunStats, Point, SpawnKind,
};
use anyhow::{ensure, Context, Result};

/// What is left of one compartment. BN limits volume and the number of items,
/// never the weight.
pub(in crate::world) struct Room {
    pub free_ml: u64,
    pub slots: usize,
}

impl Room {
    /// BN `MAX_ITEM_IN_VEHICLE_STORAGE`.
    pub const SLOTS: usize = 4096;
}

/// The chances of a vehicle's loot row, and whether a group made the piece.
#[derive(Clone, Copy)]
pub(in crate::world) struct LootRule {
    pub ammo: u8,
    pub magazine: u8,
    pub found: bool,
}

impl World<'_> {
    /// Returns the ids that went into the cargo, in order.
    pub(in crate::world) fn stow_loot(
        &mut self,
        mut piece: FoundPiece,
        rule: LootRule,
        room: &mut Room,
        rng: &mut Random,
    ) -> Result<Vec<u64>> {
        let data = self.map.catalog();
        // A magazine keeps ammunition that is put into it as its load.
        let mut load = None;
        let magazine = data
            .item_kind(&piece.id)
            .and_then(|kind| data.magazine_stats(kind));
        if let (Some(magazine), Some(content)) = (magazine, piece.inside.first()) {
            let ammo = data.item_kind(&content.id);
            if let Some(ammo) =
                ammo.filter(|&a| data.ammo_stats(a).is_some_and(|r| magazine.accepts_ammo(r)))
            {
                let full = data
                    .definition_for_item(ammo)
                    .map_or(1, |d| u32::from(d.default_charges.max(1)));
                let rounds = content.charges.unwrap_or(full);
                load = Some(Load {
                    ammo,
                    rounds: rounds.min(u32::from(magazine.capacity)) as u16,
                });
                piece.inside.remove(0);
            }
        }
        // BN refuses a whole package that does not fit.
        let solid = piece.inside.iter().any(|content| {
            data.item_definition(&content.id)
                .is_some_and(|def| !(def.liquid && def.count_by_charges))
        });
        // item::volume: a package that is not rigid also has the volume of
        // its contents, so BN refuses it together with them.
        if solid && package_volume(data, &piece) > room.free_ml {
            return Ok(vec![]);
        }
        let mut puts = Vec::new();
        super::found::separate_with(
            data,
            &piece,
            None,
            self.in_wave(crate::world::gates::B_SEALED_CANS),
            &mut puts,
        );
        // CRT cannot nest solids: the contents go in first, then the package.
        if puts.len() > 1 {
            puts.rotate_left(1);
        }
        let outer = puts.len().saturating_sub(1);
        let mut stored = Vec::new();
        for (index, mut put) in puts.into_iter().enumerate() {
            let outer = index == outer;
            let Some(kind) = data.item_kind(&put.gear.id) else {
                continue;
            };
            let Some(def) = data.definition_for_item(kind) else {
                continue;
            };
            if put.loose {
                continue;
            }
            // A stack goes in with as many charges as have room.
            if def.count_by_charges && put.gear.container.is_none() {
                let charges = put
                    .gear
                    .charges
                    .unwrap_or(u32::from(def.default_charges.max(1)));
                let fit = u128::from(room.free_ml) * u128::from(def.stack_size)
                    / (def.volume_ml.max(1) as u128);
                let mut n = u128::from(charges).min(fit) as u32;
                // Without ranged combat a save refuses a pile above one box.
                if !self.ranged_enabled() {
                    n = n.min(u32::from(def.default_charges));
                }
                if n == 0 {
                    continue;
                }
                put.gear.charges = Some(n);
            }
            // Like other found items, one that cannot be made is left out.
            let Ok(ids) = self.put_found(self.player, &put) else {
                continue;
            };
            for id in ids {
                let Some((_, batch)) = self.items.batch(id) else {
                    continue;
                };
                let kind = batch.kind;
                if self.items.native_inventory
                    && self.gun_mods_enabled()
                    && data.default_mods(kind).next().is_some()
                {
                    self.issue_gun_mods(id, kind, 1)?;
                }
                let damage = (put.damage * self.damage_unit(kind))
                    .min(self.found_damage_limit(kind, self.elapsed_moves == 0));
                if damage > 0 {
                    self.items.isolate(id).damage = damage;
                }
                if rule.found {
                    self.fit_loot(id, kind, rng);
                }
                if self.ranged_enabled() {
                    let extracted = load.filter(|_| outer);
                    self.load_new_magazine(id, id, kind, extracted);
                }
                if self.gun_wear_enabled() && !put.guns.is_empty() {
                    let had = self.items.ammo.installed.contains_key(&id);
                    for gun_rule in &put.guns {
                        self.apply_gun_modifier(id, kind, gun_rule, rng)?;
                    }
                    if let Some(mag) = self.items.ammo.installed.get(&id).copied() {
                        if !had && self.ranged_enabled() {
                            self.load_new_magazine(id, mag.id, mag.batch.kind, None);
                        }
                    }
                }
                if outer {
                    self.roll_loot_ammo(id, kind, rule, rng)?;
                }
                if rule.found {
                    let food = data.food_stats(kind).is_some();
                    let filled = self.items.batch(id).is_some_and(|b| b.1.contents.is_some());
                    if food || filled {
                        self.items.isolate(id).born_at = 0;
                    }
                }
                let instance = self.instance(id).context("new cargo")?;
                let volume = self.dimensions(instance).1;
                if room.slots > 0 && volume <= room.free_ml {
                    self.store_cargo(id)?;
                    room.free_ml -= volume;
                    room.slots -= 1;
                    stored.push(id);
                } else {
                    self.destroy_loot(id);
                }
            }
        }
        Ok(stored)
    }

    /// Remove stored items for good, of a vehicle that is replaced or lost.
    pub(in crate::world) fn discard_cargo(&mut self, ids: &[u64]) {
        let zone = self.active_zone().to_owned();
        self.drop_stored_items(&zone, self.player, ids.iter().copied());
        for &id in ids {
            self.destroy_loot(id);
        }
    }

    /// Every use of a pack and everything inside it goes.
    pub(in crate::world) fn destroy_loot(&mut self, id: u64) {
        let count = self.items.isolate(id).count;
        for _ in 0..count {
            self.items.consume_one(id);
        }
    }

    /// BN `map::spawn_item`: one new item with the charges and the fit that the
    /// dice give it, in its own container.
    pub fn spawn_item(&mut self, at: Point, id: &str, seed: u64) -> Result<()> {
        let data = self.map.catalog();
        ensure!(data.has_item(id), "unknown item {id}");
        let mut rng = Random(seed);
        let piece = data.new_piece(id, &mut rng).packed(data);
        let placed = self.put_piece(at, &piece);
        ensure!(!placed.is_empty(), "no place for {id} at {at:?}");
        for id in placed.into_iter().flatten() {
            let kind = self.instance(id).context("new item")?.kind;
            self.fit_loot(id, kind, &mut rng);
        }
        Ok(())
    }

    /// The charges that BN draws for this new tool, if its definition has a
    /// choice of them.
    pub fn draw_tool_charges(&mut self, id: u64, seed: u64) -> Result<()> {
        let data = self.map.catalog();
        let kind = self.instance(id).context("missing tool")?.kind;
        let piece = data.new_piece(data.item_id(kind), &mut Random(seed));
        if let Some(charges) = piece.charges {
            self.items.isolate(id).stored_charges = Some(charges);
        }
        Ok(())
    }

    /// BN gives one in three of the group items of a variable size the fit.
    fn fit_loot(&mut self, id: u64, kind: Item, rng: &mut Random) {
        let variable = self
            .item_definition(kind)
            .is_some_and(|def| def.flags.contains("VARSIZE"));
        if !variable || rng.below(3) != 0 {
            return;
        }
        let fitted = Alterations {
            fitted: true,
            ..Default::default()
        };
        let damage = self.items.batch(id).map_or(0, |b| b.1.damage);
        if self.valid_alterations(kind, damage, fitted) {
            self.items.isolate(id);
            self.items.alterations.insert(id, fitted);
        }
    }

    /// item::item loads a new magazine with `count` rounds. `extracted` is
    /// the load that the data put into it instead.
    pub(super) fn load_new_magazine(
        &mut self,
        gun: u64,
        holder: u64,
        kind: Item,
        extracted: Option<Load>,
    ) {
        let data = self.map.catalog();
        let load = extracted.or_else(|| {
            let stats = data.magazine_stats(kind)?;
            let ammo = data.item_kind(stats.default_ammo.as_deref()?)?;
            (stats.count > 0).then(|| Load {
                ammo,
                rounds: stats.count.min(stats.capacity),
            })
        });
        let Some(load) = load.filter(|l| l.rounds > 0) else {
            return;
        };
        let empty = !self.items.ammo.loads.contains_key(&holder);
        if empty {
            self.items.isolate(gun);
            self.items.ammo.loads.insert(holder, load);
        }
    }

    /// The `ammo` and `magazine` chances of a loot row, for a tool, a gun or
    /// a magazine. Both are always drawn.
    fn roll_loot_ammo(
        &mut self,
        id: u64,
        kind: Item,
        rule: LootRule,
        rng: &mut Random,
    ) -> Result<()> {
        let data = self.map.catalog();
        let Some(def) = data.definition_for_item(kind) else {
            return Ok(());
        };
        let equipped = self.spawn_gun(id, kind)?;
        let gun = equipped.as_deref();
        let magazine = data.magazine_stats(kind);
        let tool = matches!(def.kind.as_str(), "TOOL" | "TOOL_ARMOR");
        if gun.is_none() && magazine.is_none() && def.battery.is_none() && !tool {
            return Ok(());
        }
        let ammo = rng.below(100) < u64::from(rule.ammo);
        let spawn_magazine = rng.below(100) < u64::from(rule.magazine);
        if let Some(gun) = gun {
            if self.ranged_enabled() {
                self.load_loot_gun(id, gun, ammo, spawn_magazine)?;
            }
        } else if let Some(magazine) = magazine {
            let round = magazine
                .default_ammo
                .as_deref()
                .and_then(|a| data.item_kind(a));
            if let Some(round) = round.filter(|_| ammo && self.ranged_enabled()) {
                let empty = !self.items.ammo.loads.contains_key(&id);
                if empty {
                    self.items.isolate(id);
                    let load = Load {
                        ammo: round,
                        rounds: magazine.capacity,
                    };
                    self.items.ammo.loads.insert(id, load);
                }
            }
        } else if ammo {
            let level = self.items.batch(id).and_then(|b| b.1.stored_charges);
            // A tool with charges of its own at random is never empty.
            let full = match def.battery {
                Some(cell) => (level.unwrap_or(cell.initial) == 0).then_some(cell.capacity),
                None => (def.tool_capacity > 0
                    && def.rand_charges.is_empty()
                    && level.unwrap_or(def.tool_initial) == 0)
                    .then_some(def.tool_capacity),
            };
            if let Some(full) = full {
                self.items.isolate(id).stored_charges = Some(full);
            }
        }
        Ok(())
    }

    /// `item::ammo_set` with the default ammunition. `ammo` brings the
    /// default magazine of an empty gun, `magazine` brings it without rounds
    /// beyond its own.
    fn load_loot_gun(
        &mut self,
        id: u64,
        gun: &GunStats,
        ammo: bool,
        spawn_magazine: bool,
    ) -> Result<()> {
        let data = self.map.catalog();
        let installed = self.items.ammo.installed.get(&id).copied();
        let holder = installed.map_or(id, |m| m.id);
        let want_ammo = ammo && !self.items.ammo.loads.contains_key(&holder);
        let round = gun.default_ammo.as_deref().and_then(|a| data.item_kind(a));
        let Some(default) = self.spawn_magazine(gun) else {
            if let Some(round) =
                round.filter(|&r| want_ammo && gun.integral() && self.accepts_round(gun, None, r))
            {
                self.items.isolate(id);
                let load = Load {
                    ammo: round,
                    rounds: gun.clip_size,
                };
                self.items.ammo.loads.insert(id, load);
            }
            return Ok(());
        };
        let new = installed.is_none() && (want_ammo || spawn_magazine);
        let (holder, kind) = match installed {
            Some(mag) => (mag.id, mag.batch.kind),
            None if new => {
                let holder = self.insert_items(default, 1, None)?;
                self.items.isolate(id);
                self.install_magazine(id, holder);
                (holder, default)
            }
            None => return Ok(()),
        };
        let Some(stats) = data.magazine_stats(kind) else {
            return Ok(());
        };
        // The new magazine of the `magazine` chance already holds `count`.
        if new && spawn_magazine && !want_ammo {
            self.load_new_magazine(id, holder, kind, None);
            return Ok(());
        }
        if !want_ammo {
            return Ok(());
        }
        let rounds = if new && !spawn_magazine && stats.count > 0 {
            stats.count.min(stats.capacity)
        } else {
            stats.capacity
        };
        let round = round
            .filter(|&r| self.accepts_round(gun, Some(kind), r))
            .or_else(|| {
                stats
                    .default_ammo
                    .as_deref()
                    .and_then(|a| data.item_kind(a))
            });
        if let Some(ammo) = round.filter(|&r| rounds > 0 && self.accepts_round(gun, Some(kind), r))
        {
            self.items.ammo.loads.insert(holder, Load { ammo, rounds });
        }
        Ok(())
    }
}

/// BN `item::volume` of a drawn piece.
fn package_volume(data: &Catalog, piece: &FoundPiece) -> u64 {
    let Some(def) = data.item_definition(&piece.id) else {
        return 0;
    };
    let mut volume = def.volume_ml.max(0) as u64;
    if def.count_by_charges {
        let charges = piece
            .charges
            .unwrap_or(u32::from(def.default_charges.max(1)));
        volume = (volume * u64::from(charges)).div_ceil(u64::from(def.stack_size.max(1)));
    }
    if def.container.is_some_and(|slot| !slot.rigid) {
        let inside = piece
            .inside
            .iter()
            .filter(|c| data.spawn_enabled(SpawnKind::Item, &c.id));
        volume += inside.map(|c| package_volume(data, c)).sum::<u64>();
    }
    volume
}

#[cfg(test)]
mod tests;
