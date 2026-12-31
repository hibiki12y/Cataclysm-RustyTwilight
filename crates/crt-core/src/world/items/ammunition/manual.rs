//! BN's reload-item and unload-item commands name a physical target and
//! (for reload) a physical source. The old automatic reload remains separate:
//! a magazine can be filled here without inserting it or handling its gun.
mod cells;

use std::borrow::Cow;

use anyhow::{ensure, Context, Result};

use super::{AmmoChoice, GunStats, Item, Load, Outcome, Point, Reload, World};
use crate::ItemInstance;

/// One gun, detachable magazine, or installed auxiliary barrel. A barrel's
/// host gives its location even though the part itself is not a loose item.
#[derive(Clone, Copy, Debug)]
pub struct AmmoTarget {
    pub id: u64,
    pub host: u64,
    pub kind: Item,
    pub ammo: Option<Item>,
    pub rounds: u16,
    pub capacity: u16,
    pub installed: Option<Item>,
    pub select_only: bool,
    pub reload: bool,
    pub unload_moves: Option<u32>,
}

/// The amount and the raw move cost of accepting a row. Insertion moves
/// exactly one magazine, whose own remaining round count is in `source`.
#[derive(Clone, Copy, Debug)]
pub struct ReloadOffer {
    pub source: AmmoChoice,
    pub quantity: u16,
    pub moves: u32,
    pub insert: bool,
}

/// The choice made when an inserted magazine must come out first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MagazineDisposition {
    Store,
    Drop,
    Cancel,
}

/// The old magazine and the extra handling cost, before fetching its replacement.
pub struct MagazineEjection {
    pub id: u64,
    pub kind: Item,
    pub gun: Item,
    pub rounds: u16,
    pub capacity: u16,
    pub reload_moves: u32,
    pub store_moves: Option<u32>,
    pub can_drop: bool,
}

struct Slot<'a> {
    target: AmmoTarget,
    base: ItemInstance,
    gun: Option<Cow<'a, GunStats>>,
    holder: u64,
    magazine: Option<Item>,
}

impl<'a> World<'a> {
    /// The same physical items for the firearm and container selectors.
    /// A closed tile, a vehicle wall and someone else's property all exclude
    /// an item. A rider can only take ammunition from their own inventory.
    pub fn reload_items(&self) -> impl Iterator<Item = ItemInstance> + '_ {
        self.accessible_instances(!self.is_riding())
            .filter(|it| self.in_reload_reach(*it))
    }

    fn in_reload_reach(&self, it: ItemInstance) -> bool {
        self.hp > 0
            && self.foreign_item(it.id).is_none()
            && it
                .position
                .map_or(true, |p| !self.is_riding() && self.can_pick_up_at(p))
            && self
                .item_definition(it.kind)
                .is_some_and(|def| !def.liquid && !def.flags.contains("HIDDEN_ITEM"))
    }

    /// List every physical gun and magazine separately, including identical
    /// items from one batch. The wielded gun and its barrels come first.
    pub fn ammo_targets(&self) -> Vec<AmmoTarget> {
        if !self.ranged_enabled() || self.hp == 0 {
            return Vec::new();
        }
        let data = self.map.catalog();
        let mut targets = Vec::new();
        for item in self.reload_items() {
            if data.gun_stats(item.kind).is_none() && data.magazine_stats(item.kind).is_none() {
                continue;
            }
            let ids = std::iter::once(item.id)
                .chain(self.auxiliary_guns(item.id).into_iter().map(|a| a.mod_id));
            for id in ids {
                if let Some(slot) = self.ammo_slot(id) {
                    targets.push(slot.target);
                }
            }
        }
        targets.sort_by_key(|t| self.weapon_instance() != Some(t.host));
        targets
    }

    fn ammo_slot(&self, id: u64) -> Option<Slot<'a>> {
        if !self.ranged_enabled() || self.hp == 0 || id == 0 {
            return None;
        }
        let (base, kind, gun) =
            if let Some(item) = self.instance(id) {
                (item, item.kind, self.firing_gun(id))
            } else {
                let host =
                    self.items.ammo.mods.iter().find_map(|(&host, parts)| {
                        parts.iter().any(|p| p.id == id).then_some(host)
                    })?;
                let (kind, aux) = self.auxiliary_spec(host, id)?;
                (
                    self.instance(host)?,
                    kind,
                    Some(Cow::Owned(aux.as_gun_stats())),
                )
            };
        if !self.in_reload_reach(base)
            || self.holds_items(base.id) && (gun.is_none() || !self.gun_slings_enabled())
        {
            return None;
        }
        let data = self.map.catalog();
        let def = self.item_definition(kind)?;
        if gun.is_none() && data.magazine_stats(kind).is_none() {
            return None;
        }
        let installed = self.items.ammo.installed.get(&id);
        let holder = installed.map_or(id, |m| m.id);
        let load = self.gun_load_at(holder);
        let rounds = load.map_or(0, |l| l.rounds);
        let magazine = installed
            .map(|m| m.batch.kind)
            .or_else(|| gun.is_none().then_some(kind));
        let capacity = if let Some(mag) = magazine {
            data.magazine_stats(mag)?.capacity
        } else {
            let gun = gun.as_deref()?;
            if gun.ammo_types.is_empty() {
                return None;
            }
            gun.clip_size
        };
        let select_only = gun.as_ref().is_some_and(|g| g.reload_and_shoot);
        let can_obtain = base.position.is_none()
            || !select_only && matches!(self.pickup_preview(base.id), Outcome::PickedUp(_));
        let reload = can_obtain
            && !def.flags.contains("NO_RELOAD")
            && (select_only || rounds < capacity || gun.as_ref().is_some_and(|g| !g.integral()));
        let mut slot = Slot {
            target: AmmoTarget {
                id,
                host: base.id,
                kind,
                ammo: load.map(|l| l.ammo),
                rounds,
                capacity,
                select_only,
                installed: installed.map(|m| m.batch.kind),
                reload,
                unload_moves: None,
            },
            base,
            gun,
            holder,
            magazine,
        };
        if !def.flags.contains("NO_UNLOAD") {
            slot.target.unload_moves = self.unloading_cost(&slot);
        }
        Some(slot)
    }

    /// The movement part of obtaining an item from the map, in addition to
    /// its handling. BN uses 80 on the ground and 100 in inventory.
    fn obtain_moves(&self, position: Option<Point>, handling: u32) -> u32 {
        let base = match position {
            Some(at) if at == self.player => 80,
            Some(_) => 180,
            None => 100,
        };
        base + handling
    }

    fn gun_reload_moves(&self, gun: &GunStats, handling: u32) -> u32 {
        let strength = self.survivor.map_or(8, |s| s.strength);
        gun.reload_cost_with_skill(strength, handling, self.skill(&gun.skill))
    }

    fn magazine_moves(&self, gun: &GunStats, kind: Item, load: Option<Load>) -> (u32, u64) {
        let strength = self.survivor.map_or(8, |s| s.strength);
        let (ammo, rounds) = load.map_or((kind, 0), |l| (l.ammo, l.rounds));
        let (_, insert, weight) = self.magazine_handling(kind, strength, rounds, ammo);
        (self.gun_reload_moves(gun, insert), weight)
    }

    fn unloading_cost(&self, slot: &Slot) -> Option<u32> {
        let load = self.gun_load_at(slot.holder);
        if let Some(mag) = slot.target.installed {
            let (insert, _) = self.magazine_moves(slot.gun.as_deref()?, mag, load);
            return Some((insert / 2).max(1));
        }
        let load = load?;
        let h = self.round_handling(load.ammo, load.rounds);
        let moves = match slot.gun.as_deref() {
            Some(gun) => self.gun_reload_moves(gun, h) / 2,
            None => {
                let mag = self.map.catalog().magazine_stats(slot.target.kind)?;
                (mag.reload_cost_with_skill(load.rounds, h, self.skill("gun")) / 2).min(200)
            }
        };
        Some(moves.max(1))
    }

    /// Only the direct magazines in worn holsters are ready for a swap.
    /// Keep these out of reload_items: their pouch is still the outer item
    /// when choosing a tool, a target to fill or a container to unload.
    fn pouched_magazines(&self) -> impl Iterator<Item = (ItemInstance, Option<Item>)> + '_ {
        self.items
            .worn
            .ids()
            .filter_map(|id| {
                let host = self.instance(id)?;
                let children = self.items.nested.children(id);
                if children.is_empty()
                    || !self.in_reload_reach(host)
                    || self.holster_spec(id).is_none()
                {
                    return None;
                }
                Some((host.kind, children))
            })
            .flat_map(move |(host, children)| {
                children.iter().filter_map(move |&id| {
                    let it = self.nested_instance(id)?;
                    self.map.catalog().magazine_stats(it.kind)?;
                    (it.count == 1
                        && self.in_reload_reach(it)
                        && self.item_definition(it.kind)?.battery.is_none())
                    .then_some((it, Some(host)))
                })
            })
    }

    /// Include empty magazines and the packs in a carried bandolier. Exact
    /// compatibility, capacity and weight depend on the selected target.
    fn reload_stock(&self, slot: &Slot) -> Vec<AmmoChoice> {
        let preferred = self.preferred_ammo(slot.target.id);
        let mut stock = Vec::new();
        for (host, id, kind, rounds) in self.bandolier_packs() {
            if self.foreign_item(host).is_none() && self.foreign_item(id).is_none() {
                stock.push(AmmoChoice {
                    id,
                    kind,
                    ammo: Some(kind),
                    rounds,
                    holder: self.instance(host).map(|it| it.kind),
                    selected: preferred == Some(id),
                });
            }
        }
        let pouches = slot.gun.as_deref().is_some_and(|gun| !gun.integral())
            && self.in_wave(crate::gates::ITEMS_HOLSTERS);
        let stored = pouches
            .then(|| self.pouched_magazines())
            .into_iter()
            .flatten();
        for (it, holder) in self.reload_items().map(|it| (it, None)).chain(stored) {
            let away = it.equipped && !self.worn_at_hand(&it);
            if away || it.id == slot.base.id || self.holds_items(it.id) {
                continue;
            }
            let (ammo, rounds) = if let Some(n) = self.loose_rounds(it.id) {
                (Some(it.kind), n)
            } else if self.map.catalog().magazine_stats(it.kind).is_some() {
                self.magazine_load(it.id)
                    .map_or((None, 0), |(a, n)| (Some(a), n))
            } else {
                continue;
            };
            stock.push(AmmoChoice {
                id: it.id,
                kind: it.kind,
                ammo,
                rounds,
                holder,
                selected: preferred == Some(it.id),
            });
        }
        stock
    }

    fn planned_offer(
        &self,
        slot: &Slot,
        source: AmmoChoice,
        count: Option<u16>,
    ) -> Option<ReloadOffer> {
        let target = slot.target;
        let gun = slot.gun.as_deref();
        let data = self.map.catalog();
        let position = self.instance(source.id).and_then(|it| it.position);
        let insert = data.magazine_stats(source.kind).is_some();
        let (quantity, weight, mut moves) = if insert {
            let gun = gun?;
            if count.is_some()
                || gun.integral()
                || !gun.accepts_magazine(self.item_id(source.kind))
                || source
                    .ammo
                    .is_some_and(|a| !self.accepts_round(gun, Some(source.kind), a))
                || self
                    .item_definition(source.kind)?
                    .flags
                    .contains("SPEEDLOADER")
            {
                return None;
            }
            let load = self.gun_load_at(source.id);
            let (cost, weight) = self.magazine_moves(gun, source.kind, load);
            let obtain = if source.holder.is_some() {
                self.pouch_draw_cost(source.id)?
            } else {
                self.obtain_moves(position, self.handling_cost(source.id)?.saturating_sub(100))
            };
            (1, weight, obtain.saturating_add(cost))
        } else {
            let ammo = data.ammo_stats(source.kind)?;
            if target.ammo.is_some_and(|kind| kind != source.kind) {
                return None;
            }
            let mut max = target
                .capacity
                .saturating_sub(target.rounds)
                .min(source.rounds);
            if let Some(gun) = gun {
                if !self.accepts_round(gun, slot.magazine, source.kind) {
                    return None;
                }
                if (gun.reload_one
                    || self
                        .item_definition(target.kind)?
                        .flags
                        .contains("RELOAD_ONE"))
                    && slot.magazine.is_none()
                {
                    max = max.min(1);
                }
            }
            let quantity = count.unwrap_or(max);
            if quantity == 0 || quantity > max {
                return None;
            }
            let h = self.round_handling(source.kind, quantity);
            let cost = if let Some(mag) = slot.magazine {
                let stats = data.magazine_stats(mag)?;
                if !stats.accepts_ammo(ammo) {
                    return None;
                }
                stats
                    .reload_cost_with_skill(quantity, h, self.skill("gun"))
                    .saturating_add(gun.map_or(0, |g| g.reload_time))
            } else {
                self.gun_reload_moves(gun?, h)
            };
            let obtain = match source.holder {
                Some(_) => {
                    let host = self.items.nested.parent(source.id)?;
                    self.bandolier_draw_cost(host, source.id)?
                }
                None => self.obtain_moves(position, h),
            };
            let weight = self.item_definition(source.kind)?.weight_for(quantity);
            (quantity, weight, obtain.saturating_add(cost))
        };
        if slot.base.position.is_some() || position.is_some() {
            let target_weight = slot
                .base
                .position
                .map_or(0, |_| self.dimensions(slot.base).0);
            let extra = if position.is_some() { weight } else { 0 };
            if !self.takes_up(target_weight.saturating_add(extra)) {
                return None;
            }
        }
        if self.weapon_instance() == Some(target.host) {
            let now = self.dimensions(slot.base).0;
            let removed = if insert {
                target.installed.zip(gun).map_or(0, |(mag, gun)| {
                    self.magazine_moves(gun, mag, self.gun_load_at(slot.holder))
                        .1
                })
            } else {
                0
            };
            if self.hands_restricted()
                && self.needs_two_hands(
                    slot.base,
                    now.saturating_sub(removed).saturating_add(weight),
                )
            {
                return None;
            }
        } else {
            let handling = self.handling_moves(slot.base).saturating_sub(100);
            moves = moves.saturating_add(self.obtain_moves(slot.base.position, handling));
        }
        if target.id != target.host {
            moves = moves.saturating_add(self.firing_gun(target.host)?.reload_time);
        }
        if self.fouled_reload(target.host) {
            moves = moves.saturating_add(2500);
        }
        Some(ReloadOffer {
            source,
            quantity,
            moves,
            insert,
        })
    }

    /// Price the available choices without moving a round or obtaining the
    /// target. A bow changes only its preferred arrow, at no cost.
    pub fn reload_offers(&self, target: u64) -> Vec<ReloadOffer> {
        let Some(slot) = self.ammo_slot(target).filter(|s| s.target.reload) else {
            return Vec::new();
        };
        let mut choices: Vec<_> = if slot.target.select_only {
            self.ammo_choices_for(target)
                .into_iter()
                .map(|source| ReloadOffer {
                    source,
                    quantity: 1,
                    moves: 0,
                    insert: false,
                })
                .collect()
        } else {
            self.reload_stock(&slot)
                .into_iter()
                .filter_map(|source| self.planned_offer(&slot, source, None))
                .collect()
        };
        choices.sort_by_key(|offer| {
            (
                !offer.source.selected,
                offer.source.rounds == 0,
                offer.moves,
                std::cmp::Reverse(offer.source.rounds),
            )
        });
        choices
    }

    /// Revalidate all physical ids and the requested quantity. Preparing an
    /// empty magazine and putting it into the weapon are distinct operations.
    pub fn reload_selected(&mut self, target: u64, source: u64, count: Option<u16>) -> Result<u32> {
        let slot = self
            .ammo_slot(target)
            .filter(|s| s.target.reload)
            .context("cannot reload this item")?;
        if slot.target.select_only {
            ensure!(
                count.is_none() && self.ammo_choices_for(target).iter().any(|s| s.id == source),
                "unavailable arrow"
            );
            self.toggle_ammo(target, source);
            return Ok(0);
        }
        let offer = self.selected_offer(&slot, source, count)?;
        let mut next = self.prepare_reload(slot.base)?;
        if offer.insert {
            if slot.target.installed.is_some() {
                next.eject_magazine(target, None);
            }
            next.insert_selected_magazine(target, source);
            if slot.target.installed.is_some() {
                next.stow_ejected(slot.holder, false)?;
            }
            next.loosen_debris(target);
        } else {
            next.apply_reload(Reload {
                weapon: target,
                insert: None,
                source: Some(source),
                load: Load {
                    ammo: offer.source.kind,
                    rounds: offer.quantity,
                },
                cost: offer.moves,
            });
            if target != slot.base.id {
                next.loosen_debris(slot.base.id);
            }
        }
        self.finish_reload(
            next,
            offer.moves,
            slot.base.position.is_some() || offer.insert,
        )
    }

    fn selected_offer(&self, slot: &Slot, source: u64, count: Option<u16>) -> Result<ReloadOffer> {
        self.reload_stock(slot)
            .into_iter()
            .find(|choice| choice.id == source)
            .and_then(|choice| self.planned_offer(slot, choice, count))
            .context("unavailable ammunition or quantity")
    }

    fn prepare_reload(&self, base: ItemInstance) -> Result<Self> {
        let mut next = self.clone();
        if base.position.is_some() {
            next.take_ground_item_to_inventory(base.id)?;
        }
        next.items.isolate(base.id);
        Ok(next)
    }

    fn insert_selected_magazine(&mut self, target: u64, source: u64) {
        if let Some(it) = self.instance(source).filter(|it| it.position.is_some()) {
            self.collect(it);
        }
        self.install_magazine(target, source);
    }

    fn finish_reload(&mut self, mut next: Self, moves: u32, check_volume: bool) -> Result<u32> {
        if self.limited_inventory() && check_volume {
            let after = next.load();
            ensure!(
                after.volume_ml <= after.storage_ml.max(self.load().volume_ml),
                "no room for the loaded item"
            );
        }
        next.invalidate_visibility();
        next.work(self.elapsed_cost(moves))?;
        *self = next;
        Ok(moves)
    }

    /// Model the instant of ejection on a copy. The new magazine still takes
    /// its old space, even when it will leave the very same inventory.
    fn prepare_ejection(&self, target: u64, source: u64) -> Result<(Self, MagazineEjection)> {
        ensure!(
            self.in_wave(crate::gates::ITEMS_HOLSTERS),
            "no magazine choices"
        );
        let slot = self
            .ammo_slot(target)
            .filter(|s| s.target.reload && !s.target.select_only)
            .context("cannot reload this item")?;
        let kind = slot.target.installed.context("no magazine to eject")?;
        let offer = self.selected_offer(&slot, source, None)?;
        ensure!(offer.insert, "not a replacement magazine");
        let mut next = self.prepare_reload(slot.base)?;
        next.eject_magazine(target, None);
        let load = next.load();
        let fits = !self.limited_inventory() || load.volume_ml <= load.storage_ml;
        let options = MagazineEjection {
            id: slot.holder,
            kind,
            gun: slot.target.kind,
            rounds: slot.target.rounds,
            capacity: slot.target.capacity,
            reload_moves: offer.moves,
            store_moves: next.handling_cost(slot.holder).filter(|_| fits),
            can_drop: self.can_drop_at(self.player),
        };
        Ok((next, options))
    }

    /// A gun without a magazine and a magazine with no rounds are different.
    pub fn magazine_ejection(&self, target: u64, source: u64) -> Option<MagazineEjection> {
        self.prepare_ejection(target, source)
            .ok()
            .map(|(_, choice)| choice)
    }

    /// BN asks at reload_finish. Cancelling there spends the reload time but
    /// leaves both magazines in place. Only storing adds a handling cost.
    pub fn swap_magazine(
        &mut self,
        target: u64,
        source: u64,
        choice: MagazineDisposition,
    ) -> Result<u32> {
        let (mut next, options) = self.prepare_ejection(target, source)?;
        let mut moves = options.reload_moves;
        match choice {
            MagazineDisposition::Cancel => {
                let elapsed = self.elapsed_cost(moves);
                let mut unchanged = self.clone();
                unchanged.work(elapsed)?;
                *self = unchanged;
                return Ok(moves);
            }
            MagazineDisposition::Store => {
                moves =
                    moves.saturating_add(options.store_moves.context("no room for the magazine")?);
            }
            MagazineDisposition::Drop => {
                ensure!(options.can_drop, "cannot drop the magazine here");
                next.put_creation_down(options.id);
            }
        }
        next.insert_selected_magazine(target, source);
        next.loosen_debris(target);
        self.finish_reload(next, moves, true)
    }

    /// Unloading and older recorded swaps choose a place automatically.
    /// On those swaps the replacement has already left the bag.
    fn stow_ejected(&mut self, magazine: u64, heavy: bool) -> Result<()> {
        if self.limited_inventory() {
            let after = self.load();
            if heavy || after.volume_ml > after.storage_ml {
                ensure!(self.can_drop_at(self.player), "no room for the magazine");
                self.put_creation_down(magazine);
            }
        }
        Ok(())
    }

    /// Eject just the chosen magazine, or empty just the chosen barrel or
    /// detached magazine. An empty weapon never consumes another item's load.
    pub fn unload_selected(&mut self, target: u64) -> Result<u32> {
        let slot = self.ammo_slot(target).context("no such item")?;
        let moves = slot.target.unload_moves.context("nothing to unload")?;
        let mut next = self.clone();
        let load = self.gun_load_at(slot.holder);
        let heavy = |weight| match slot.base.position {
            Some(_) => {
                self.limited_inventory() && !self.load().can_lift(weight, self.dangerous_pickups)
            }
            // The load counts it already.
            None => !self.keeps_loose(0),
        };
        if let Some(mag) = slot.target.installed {
            let gun = slot.gun.as_deref().context("not a gun")?;
            let (_, weight) = self.magazine_moves(gun, mag, load);
            next.eject_magazine(target, None);
            next.stow_ejected(slot.holder, heavy(weight))?;
        } else {
            let load = load.context("empty")?;
            let weight = self
                .item_definition(load.ammo)
                .context("missing ammunition")?
                .weight_for(load.rounds);
            let drop = heavy(weight);
            ensure!(
                !drop || self.can_drop_at(self.player),
                "no room for the rounds"
            );
            next.recover_rounds(slot.holder, load, drop)
                .map_err(|_| anyhow::anyhow!("no room for the rounds"))?;
        }
        next.invalidate_visibility();
        next.work(self.elapsed_cost(moves))?;
        *self = next;
        Ok(moves)
    }
}
