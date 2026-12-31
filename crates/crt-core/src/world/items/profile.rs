//! Materialize character creation choices through the normal inventory indexes.
use std::{borrow::Cow, cmp::Reverse};

use anyhow::{ensure, Context, Result};

use super::{ammunition::Load, Item, ItemInstance, World};
use crate::world::{
    bn_save::{IN_HAND, MAX_NEW_OBJECTS},
    gates, ImportLimit, LimitExceeded,
};
use crate::Catalog;
use crate::{
    character::{
        CharacterProfile, NativeItemState, ScenarioOutfit, StartingEquipment, StartingItem,
    },
    Direction, Point,
};

mod packed;

struct Candidate {
    item: ItemInstance,
    wear: bool,
    wield: bool,
    prefer: bool,
    shield_side: Option<crate::Side>,
}

struct Outfit {
    origin: Point,
    candidates: Vec<Candidate>,
    issued: StartingEquipment,
    /// Native ground stacks can keep loose liquid in a basin or a drink
    /// standing in an open vessel.
    ground_liquids: bool,
    /// Pack stackable non-liquid materials (such as `paper`) up to `u16::MAX`
    /// charges per stack during mapgen settlement under `W_MAPGEN_RULES`.
    stack_materials: bool,
    /// Keep non-liquid solids nested inside factory-sealed preserving containers
    /// (`B_SEALED_CANS`) even outside BN save imports.
    seal_solids: bool,
    /// Only scenario starts use the profession's original equipment layout.
    scenario: Option<ScenarioOutfit>,
    /// Only a new profession requests a load. Imported and saved counts are exact.
    limit_gun_loads: bool,
    carrier_zone: String,
    carrier_path: Vec<usize>,
    carrier_targets: std::collections::BTreeMap<Vec<usize>, usize>,
}

impl World<'_> {
    /// Install a starting profile before play. Validate on a copy so a bad id,
    /// impossible quantity or late nested error cannot partly dress a survivor.
    /// Existing floor loot and all simulation clocks are preserved.
    pub fn equip_profile(&mut self, profile: &CharacterProfile) -> Result<StartingEquipment> {
        self.issue_profile(profile, Default::default(), |_| {}, None, true)
    }

    /// Reconstruct a saved outfit without interpreting its counts as new requests.
    pub fn equip_saved_profile(&mut self, profile: &CharacterProfile) -> Result<StartingEquipment> {
        self.equip_indexed_profile_with_carriers(profile, Default::default(), |_| {})
    }

    /// A new BN scenario starts empty-handed unless the profession marks
    /// an item for wielding. Keep the historical choice for saves and imports.
    pub fn equip_scenario_profile(
        &mut self,
        profile: &CharacterProfile,
    ) -> Result<StartingEquipment> {
        self.equip_scenario_outfit(profile, ScenarioOutfit::default())
    }

    /// Return the original outer and nested ids even when the survivor
    /// starts on a different floor from the one where the gear was issued.
    pub fn equip_scenario_outfit(
        &mut self,
        profile: &CharacterProfile,
        outfit: ScenarioOutfit,
    ) -> Result<StartingEquipment> {
        let issued = self.issue_profile(
            profile,
            Default::default(),
            |_| {},
            Some(outfit),
            !outfit.reject_overfilled_guns,
        )?;
        if outfit.transfer_overflow {
            self.hold_starting_gear(&issued.ground)?;
        }
        Ok(issued)
    }

    /// Take the overflow along to the floor where the survivor starts.
    /// [`Self::unpack_starting_gear`] puts it down there.
    pub fn hold_starting_gear(&mut self, ids: &[u64]) -> Result<()> {
        for &id in ids {
            self.collect(self.instance(id).context("missing starting equipment")?);
        }
        Ok(())
    }

    /// Put only the overflow from character creation at the survivor's feet.
    /// Keep physical ids, loaded batteries and contents across the transfer.
    pub fn unpack_starting_gear(&mut self, ids: &[u64]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        ensure!(self.elapsed_moves == 0, "already started");
        let dest = self.starting_gear_square()?;
        for &id in ids {
            let item = self.instance(id).context("missing starting equipment")?;
            ensure!(
                item.position.is_none() && !item.equipped,
                "invalid starting equipment"
            );
            self.place_carried(id, item.count, dest);
        }
        Ok(())
    }

    fn starting_gear_square(&self) -> Result<Point> {
        std::iter::once(self.player)
            .chain(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| self.player.neighbor(d)),
            )
            .find(|&pos| self.can_drop_at(pos))
            // Aboard an aircraft there is only air. What does not fit into
            // the pockets then falls.
            .or_else(|| {
                (self.in_wave(gates::V_FLIGHT) && self.map.elevation() > 0).then_some(self.player)
            })
            .context("no accessible square for starting equipment")
    }

    /// Record each outer object's physical id before sorting armor, choosing
    /// a weapon or spilling excess inventory to the ground.
    pub(in crate::world) fn equip_indexed_profile_with_carriers(
        &mut self,
        profile: &CharacterProfile,
        carrier_targets: std::collections::BTreeMap<Vec<usize>, usize>,
        outer: impl FnMut(u64),
    ) -> Result<StartingEquipment> {
        self.issue_profile(profile, carrier_targets, outer, None, false)
    }

    fn issue_profile(
        &mut self,
        profile: &CharacterProfile,
        carrier_targets: std::collections::BTreeMap<Vec<usize>, usize>,
        mut outer: impl FnMut(u64),
        scenario: Option<ScenarioOutfit>,
        limit_gun_loads: bool,
    ) -> Result<StartingEquipment> {
        ensure!(
            self.elapsed_moves == 0 && self.hp > 0 && self.inventory().next().is_none(),
            "starting equipment requires a new survivor with empty inventory"
        );
        let mut next = self.clone();
        // BN keeps the money of the profession on an account.
        if next.in_wave(crate::gates::W_PAYMENT) {
            next.set_bank_balance(profile.cash.into())?;
        }
        let survivor = profile.survivor(self.map.catalog());
        if self.injuries.is_none() {
            next.set_survivor(survivor)?;
            next.enable_injuries()?;
        } else {
            ensure!(
                self.survivor.is_some_and(|active| active
                    == crate::Survivor {
                        stamina: active.stamina,
                        ..survivor
                    }),
                "starting survivor mismatch"
            );
        }
        if !self.combat_enabled() {
            next.enable_combat()?;
        }
        if !self.ranged_enabled() {
            next.enable_ranged()?;
        }
        let origin = self.starting_gear_square()?;
        let mut outfit = Outfit {
            origin,
            candidates: Vec::new(),
            issued: StartingEquipment::default(),
            ground_liquids: false,
            stack_materials: false,
            seal_solids: next.in_wave(gates::B_SEALED_CANS),
            scenario,
            limit_gun_loads,
            carrier_zone: if carrier_targets.is_empty() {
                String::new()
            } else {
                self.active_zone().to_owned()
            },
            carrier_path: Vec::new(),
            carrier_targets,
        };
        for (index, item) in profile.items.iter().enumerate() {
            let first = outfit.candidates.len();
            let mut beside = Vec::new();
            let item = if outfit.packed() {
                let mut own = packed::lay_out(self.map.catalog(), item, 1, &mut beside);
                if next.gun_slings_enabled() {
                    packed::fit_slings(self.map.catalog(), &mut own);
                }
                Cow::Owned(own)
            } else {
                Cow::Borrowed(item)
            };
            outfit.carrier_path.push(index);
            let placed = outfit.place(&mut next, &item, 0, None);
            outfit.carrier_path.pop();
            placed?;
            for food in &beside {
                outfit.place(&mut next, food, 0, None)?;
            }
            let row = outfit
                .candidates
                .get(first)
                .context("missing outer profile item")?;
            outer(row.item.id);
            if next.items.profile_cages.contains_key(&index) {
                ensure!(
                    next.item_id(row.item.kind) == item.id,
                    "changed BN cage slot"
                );
                next.items
                    .profile_cages
                    .get_mut(&index)
                    .expect("initial cage")
                    .instance = Some(row.item.id);
            }
        }
        let issued = outfit.equip(&mut next);
        *self = next;
        Ok(issued)
    }

    /// Restore a BN ground stack using the same liquid, ammunition and charge
    /// rules as the survivor's gear, without collecting or wearing any of it.
    pub(in crate::world) fn place_bn_stack(
        &mut self,
        origin: Point,
        stack: &[StartingItem],
    ) -> Result<Vec<u64>> {
        self.place_bn_ground(origin, stack, false)
    }

    pub(super) fn place_found_stack(
        &mut self,
        origin: Point,
        stack: &[StartingItem],
        stack_materials: bool,
        seal_solids: bool,
    ) -> Result<Vec<u64>> {
        self.place_bn_ground_with(
            origin,
            stack,
            false,
            stack_materials,
            seal_solids,
            "",
            std::collections::BTreeMap::new(),
        )
    }

    /// With `basins`, loose liquid saved in a `LIQUIDCONT` square stays loose.
    /// Otherwise it is packaged in the liquid's default container.
    pub(in crate::world) fn place_bn_ground(
        &mut self,
        origin: Point,
        stack: &[StartingItem],
        basins: bool,
    ) -> Result<Vec<u64>> {
        self.place_bn_ground_indexed(origin, stack, basins, "", std::collections::BTreeMap::new())
    }

    pub(in crate::world) fn place_bn_ground_indexed(
        &mut self,
        origin: Point,
        stack: &[StartingItem],
        basins: bool,
        zone: &str,
        carrier_targets: std::collections::BTreeMap<Vec<usize>, usize>,
    ) -> Result<Vec<u64>> {
        let seal_solids = self.in_wave(gates::B_SEALED_CANS);
        self.place_bn_ground_with(
            origin,
            stack,
            basins,
            false,
            seal_solids,
            zone,
            carrier_targets,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn place_bn_ground_with(
        &mut self,
        origin: Point,
        stack: &[StartingItem],
        basins: bool,
        stack_materials: bool,
        seal_solids: bool,
        zone: &str,
        carrier_targets: std::collections::BTreeMap<Vec<usize>, usize>,
    ) -> Result<Vec<u64>> {
        ensure!(self.map.at(origin).is_some(), "BN stack outside the map");
        let mut outfit = Outfit {
            origin,
            candidates: vec![],
            issued: StartingEquipment::default(),
            ground_liquids: basins,
            stack_materials,
            seal_solids,
            scenario: None,
            limit_gun_loads: false,
            carrier_zone: if carrier_targets.is_empty() {
                String::new()
            } else {
                zone.to_owned()
            },
            carrier_path: Vec::new(),
            carrier_targets,
        };
        for (index, gear) in stack.iter().enumerate() {
            outfit.carrier_path.push(index);
            let placed = outfit.place(self, gear, 0, None);
            outfit.carrier_path.pop();
            placed?;
        }
        Ok(outfit.candidates.into_iter().map(|c| c.item.id).collect())
    }

    /// BN adds gifts without a pickup, weight check or equipment change.
    /// Resolve excess volume in grant order, keeping existing possessions
    /// instead of randomly dropping an unrelated stack during replay.
    pub(in crate::world) fn receive_native_supply(&mut self, id: u64) -> Result<()> {
        let item = self.instance(id).context("missing mission supply")?;
        let load = self.load();
        let volume = self.dimensions(item).1;
        if self.survivor.is_none() || volume <= load.storage_ml.saturating_sub(load.volume_ml) {
            self.collect(item);
        } else if !self.stow_native_supply(id, volume)? && !self.can_drop_at(self.player) {
            let dest = Direction::ALL
                .into_iter()
                .filter_map(|d| self.player.neighbor(d))
                .find(|&p| self.can_drop_at(p))
                .context("no space for mission supply")?;
            self.items.isolate(id);
            self.items.move_batch_to(id, Some(dest));
        }
        self.put_away_drink(id);
        Ok(())
    }

    /// Remaining fuel of an integral tool. An empty tool is still a physical object.
    pub fn tool_charges(&self, id: u64) -> Option<u32> {
        let (_, batch) = self.items.batch(id)?;
        let def = self.item_definition(batch.kind)?;
        let capacity = self.tool_capacity(id);
        (capacity > 0).then(|| {
            batch
                .stored_charges
                .unwrap_or(def.tool_initial.min(capacity))
        })
    }

    /// Resolve the exact holder before allocating a detachable magazine.
    fn starting_load(
        &mut self,
        id: u64,
        ammo: Item,
        mut quantity: Option<u16>,
        outfit: &mut Outfit,
    ) -> Result<Option<u64>> {
        let data = self.map.catalog();
        let kind = self.instance(id).expect("new item").kind;
        let gun = self.fitted_gun_stats(id);
        // Before packed outfits a water gun started beside its water. Existing
        // saves rebuild that start, so it must not fill the reservoir.
        let reservoir = gun
            .as_deref()
            .filter(|_| outfit.packed() || self.items.native_inventory);
        let Some(round) = data.ammo_for_holder(ammo, reservoir) else {
            return Ok(None);
        };
        if quantity == Some(0) {
            return Ok(None);
        }
        let required = quantity.unwrap_or(1);
        let (holder, capacity) = if let Some(gun) = gun.as_deref() {
            if self.accepts_round(gun, None, ammo) {
                // BN item::ammo_set limits a compatible load to the fixed magazine.
                // The profession's separate packs are independent of this request.
                if gun.integral() && required > gun.clip_size && outfit.limit_gun_loads {
                    quantity = Some(gun.clip_size);
                    outfit.issued.capped_loads.push((id, gun.clip_size));
                }
                (
                    id,
                    gun.clip_size.max(if gun.reload_and_shoot {
                        gun.ammo_to_fire
                    } else {
                        0
                    }),
                )
            } else {
                let selection = gun
                    .magazines
                    .get(&round.ammo_type)
                    .into_iter()
                    .flatten()
                    .filter_map(|name| {
                        let mag = data.item_kind(name)?;
                        let cap = data.magazine_stats(mag)?.capacity;
                        (cap >= required && self.accepts_round(gun, Some(mag), ammo))
                            .then_some((cap, name, mag))
                    })
                    .min();
                let Some((cap, _, mag)) = selection else {
                    return Ok(None);
                };
                let magazine = self.insert_items(mag, 1, None)?;
                self.install_magazine(id, magazine);
                (magazine, cap)
            }
        } else if let Some(mag) = data.magazine_stats(kind).filter(|m| m.accepts_ammo(round)) {
            (id, mag.capacity)
        } else {
            return Ok(None);
        };
        let rounds = quantity.unwrap_or(capacity);
        if rounds == 0 || rounds > capacity {
            return Ok(None);
        }
        self.items.ammo.loads.insert(holder, Load { ammo, rounds });
        Ok(Some(holder))
    }
}

/// Give the state of an imported row to the object that owns it.
fn issue_state(world: &mut World<'_>, id: u64, state: Option<&NativeItemState>) -> Result<()> {
    let Some(state) = state else {
        return Ok(());
    };
    // An object without a row of its own brings its whole damage in the state.
    if state.carried_damage > 0 {
        let kind = world
            .instance(id)
            .map(|item| item.kind)
            .context("missing item")?;
        ensure!(
            world.in_wave(crate::world::gates::B_EXACT_WEAR)
                && state.carried_damage <= world.damage_limit(kind),
            "invalid carried item wear"
        );
        world.items.isolate(id).damage = state.carried_damage;
    }
    world.update_item_state(id, |new| {
        *new = NativeItemState {
            magazine: None,
            carried_damage: 0,
            running: None,
            ..state.clone()
        }
    })?;
    if state.running.is_some() {
        ensure!(
            world.in_wave(crate::world::gates::B_ACTIVE_TOOLS),
            "active tools need the rules of B_ACTIVE_TOOLS"
        );
        world.set_running(id, state.running);
    }
    // Another place gives the damage of an item that has a row of its own.
    ensure!(
        state.carried_damage == 0 || world.wear_consistent(id),
        "invalid item wear"
    );
    Ok(())
}

impl Outfit {
    fn packed(&self) -> bool {
        self.scenario.is_some_and(|o| o.packed)
    }

    fn insert(
        &mut self,
        world: &mut World<'_>,
        kind: Item,
        count: u16,
        gear: &StartingItem,
        equip: bool,
    ) -> Result<u64> {
        ensure!(
            (self.candidates.len() as u64) < MAX_NEW_OBJECTS,
            "too many starting items"
        );
        let id = if world.items.native_inventory {
            world.insert_raw_items(kind, count, Some(self.origin))?
        } else {
            world.insert_items(kind, count, Some(self.origin))?
        };
        if let Some(seconds) = gear.rot_seconds.filter(|_| world.item_id(kind) == gear.id) {
            world.items.isolate(id).born_at =
                -i128::from(seconds) * i128::from(crate::MOVES_PER_TURN);
        }
        if let Some(uid) = gear
            .mission_uid
            .filter(|_| world.item_id(kind) == gear.id && gear.container.is_none())
        {
            ensure!(uid > 0 && gear.count == 1, "invalid native item tag");
            world
                .items
                .native_tags
                .entry(id)
                .or_default()
                .push((uid, kind, kind));
        }
        let item = world.instance(id).expect("new starting item");
        let auto = equip && !gear.flags.contains("no_auto_equip");
        let prefer = gear.flags.contains("auto_wield");
        self.candidates.push(Candidate {
            item,
            wear: auto && !prefer,
            wield: auto,
            prefer,
            shield_side: gear.shield_side,
        });
        Ok(id)
    }

    /// BN keeps the charges of a liquid poured into a basin as one loose
    /// item. Only plain charges qualify. Contaminated water, a mission tag
    /// or nested data keep the earlier import into the default vessel.
    fn basin_liquid(&self, world: &World<'_>, gear: &StartingItem, depth: u8) -> bool {
        let def = world
            .map
            .catalog()
            .item_kind(&gear.id)
            .and_then(|kind| world.item_definition(kind));
        self.ground_liquids
            && depth == 0
            && def.is_some_and(|d| d.liquid && d.count_by_charges && d.default_charges > 0)
            && gear.container.is_none()
            && gear.contents.is_empty()
            && gear.water_poison.is_none()
            && gear.water_marks.is_none()
            && !gear.native.as_ref().is_some_and(|s| s.tainted())
            && gear.mission_uid.is_none()
            && gear.damage.is_none()
            && gear.ammo.is_none()
            && gear.magazine.is_none()
            && gear.gun_mods.is_empty()
            && gear
                .charges
                .map_or(true, |n| (1..=i32::MAX as u32).contains(&n))
            && world
                .map
                .at(self.origin)
                .is_some_and(|cell| super::has_flag(cell, "LIQUIDCONT"))
    }

    /// Split a basin's liquid into packs like a pour in CRT and keep its age.
    fn place_basin_liquid(
        &mut self,
        world: &mut World<'_>,
        kind: Item,
        gear: &StartingItem,
    ) -> Result<()> {
        let born_at = gear
            .rot_seconds
            .map(|seconds| -i128::from(seconds) * i128::from(crate::MOVES_PER_TURN));
        let default = world
            .item_definition(kind)
            .map_or(1, |d| d.default_charges.max(1));
        let amount = gear.charges.unwrap_or(u32::from(default));
        // Whole packs in each pour, so no partial pack is left in the middle.
        let chunk = u16::MAX / default * default;
        for _ in 0..gear.count {
            let mut left = amount;
            while left > 0 {
                let n = u16::try_from(left).map_or(chunk, |n| n.min(chunk));
                left -= u32::from(n);
                for id in world.place_loose_liquid(self.origin, kind, n, born_at)? {
                    ensure!(
                        (self.candidates.len() as u64) < MAX_NEW_OBJECTS,
                        "too many starting items"
                    );
                    let item = world.instance(id).expect("new basin liquid");
                    self.candidates.push(Candidate {
                        item,
                        wear: false,
                        wield: false,
                        prefer: false,
                        shield_side: None,
                    });
                }
            }
        }
        Ok(())
    }

    fn place(
        &mut self,
        world: &mut World<'_>,
        gear: &StartingItem,
        depth: u8,
        pouch: Option<u64>,
    ) -> Result<()> {
        ensure!(
            depth < 32 && (1..=u32::from(u16::MAX)).contains(&gear.count),
            "invalid starting quantity or depth"
        );
        let data = world.map.catalog();
        let resolve = |id: &str| {
            data.item_kind(id)
                .with_context(|| format!("unknown starting item {id}"))
        };
        let kind = resolve(&gear.id)?;
        if gear.relic_turn.is_some() {
            ensure!(
                gear.count == 1
                    && gear.container.is_none()
                    && data
                        .definition_for_item(kind)
                        .is_some_and(|d| d.self_charge.is_some()),
                "invalid starting battery clock"
            );
        }
        if let Some(poison) = gear.water_poison {
            ensure!(
                gear.valid_water_poison(poison, world.in_wave(crate::world::gates::B_TAINTED_FOOD)),
                "invalid starting water contamination"
            );
        }
        if let Some(state) = &gear.native {
            ensure!(
                gear.count == 1 && (state.magazine.is_none() || gear.magazine.is_some()),
                "invalid starting item state"
            );
            ensure!(
                !state.carries_wear() || world.in_wave(crate::world::gates::B_EXACT_WEAR),
                "invalid starting item wear"
            );
            // The thousandths belong to a whole damage that is somewhere.
            ensure!(
                state.wear == 0 || gear.damage.is_some() || state.carried_damage > 0,
                "invalid starting item wear"
            );
            ensure!(
                state
                    .magazine
                    .as_deref()
                    .map_or(true, |m| m.wear == 0 || m.carried_damage > 0),
                "invalid starting magazine wear"
            );
        }
        if gear.shield_side.is_some() {
            let splint = data.splint(kind).is_some() && world.in_wave(crate::gates::SM_TREATMENT);
            ensure!(
                (splint || world.shield_gear && data.shield_gear(kind).is_some())
                    && depth == 0
                    && gear.count == 1
                    && gear.flags.is_empty()
                    && gear.container.is_none(),
                "invalid starting shield side"
            );
        }
        // An accurized gun of the save needs no garment sizing.
        let gun = world.gun_upkeep()
            && data
                .definition_for_item(kind)
                .is_some_and(|d| d.kind == "GUN");
        // A world without tailoring cannot keep a reinforcement.
        let alterations = gear
            .alterations
            .filter(|a| !a.reinforced || gun || world.tailoring_enabled());
        if let Some(a) = alterations {
            // With a liquid in it, the reinforcement is that of the vessel.
            let holder = gear.container.as_deref().map(resolve).transpose()?;
            let kind = holder.unwrap_or(kind);
            // A reinforced weapon, of which a pack of sticks can hold many.
            let weapon = a.reinforced && world.can_reinforce_weapon(kind);
            ensure!(
                if weapon {
                    !a.fitted && a.size.is_none() && gear.damage.is_none()
                } else {
                    (gun && a.reinforced || world.garment_sizing_enabled() && !a.reinforced)
                        && gear.count == 1
                        && holder.is_none()
                } && world.valid_alterations(kind, gear.damage.unwrap_or(0), a),
                "invalid native garment size or fit"
            );
        }
        if let Some(state) = &gear.robot {
            // A BN import places its stacks before the campaign enables the
            // rules. BnSave::validate and the snapshot then require them.
            ensure!(
                (world.robot_item_state_enabled() || world.items.native_inventory)
                    && (depth == 0 || world.in_wave(crate::gates::ROBOT_CONTAINED_ITEMS))
                    && gear.count == 1
                    && gear.container.is_none()
                    && gear.damage.is_none()
                    && gear.contents.is_empty()
                    && world.valid_robot_item(kind, state),
                "invalid robot item state"
            );
        }
        if let Some(rot) = gear.rot_seconds {
            ensure!(
                rot != 0
                    && i128::from(rot) >= world.minimum_food_rot()
                    && data.food_stats(kind).is_some_and(|f| f.spoils_seconds > 0),
                "unexpected rot on nonperishable item"
            );
        }
        let def = data
            .definition_for_item(kind)
            .context("missing starting item definition")?;
        if let Some(mask) = gear.gas_mask {
            ensure!(
                gear.count == 1
                    && gear.container.is_none()
                    && data.gas_mask_filter(kind).is_some()
                    && gear.charges.is_some_and(
                        |n| n <= def.tool_capacity && mask.valid_charge(n, def.charges_per_use)
                    ),
                "invalid starting gas mask"
            );
        }
        let ammo = gear.ammo.as_deref().map(resolve).transpose()?;
        let magazine = gear.magazine.as_deref().map(resolve).transpose()?;
        let parts = gear
            .gun_mods
            .iter()
            .map(|part| resolve(&part.id))
            .collect::<Result<Vec<_>>>()?;
        let configured = if self.packed() {
            world.assembled_by(kind, &parts, crate::catalog::GunModRules::Auxiliary)
        } else {
            world.assembled(kind, &parts)
        };
        if !parts.is_empty() {
            ensure!(
                (world.gun_mods_enabled() || self.packed())
                    && gear.count == 1
                    && gear.container.is_none()
                    && configured.is_ok(),
                "invalid starting gun modifications: {:?}",
                configured.as_ref().err()
            );
        }
        if let Some(state) = gear.gun_condition {
            ensure!(
                world.gun_reliability_enabled() && gear.count == 1 && gear.container.is_none(),
                "unexpected starting gun condition"
            );
            state.validate(
                configured
                    .as_deref()
                    .ok()
                    .context("condition without a gun")?
                    .reliability,
                world.gun_upkeep(),
            )?;
        }
        if let Some(mode) = &gear.fire_mode {
            let barrel = mode.strip_prefix(super::AUX_MODE_PREFIX).is_some_and(|id| {
                world.auxiliary_guns_enabled()
                    && parts.iter().any(|&part| world.item_id(part) == id)
            });
            ensure!(
                (barrel || world.burst_fire_enabled())
                    && gear.count == 1
                    && gear.container.is_none()
                    && mode != "DEFAULT"
                    && configured
                        .as_deref()
                        .is_ok_and(|gun| barrel || gun.modes.contains_key(mode)),
                "invalid starting firing mode"
            );
        }
        if let Some(mag) = magazine {
            let gun = configured
                .as_deref()
                .ok()
                .context("magazine outside a gun")?;
            let stats = data
                .magazine_stats(mag)
                .context("invalid starting magazine")?;
            ensure!(
                gun.accepts_magazine(world.item_id(mag))
                    && gear.container.is_none()
                    && match ammo {
                        Some(round) =>
                            world.accepts_round(gun, Some(mag), round)
                                && gear
                                    .charges
                                    .is_some_and(|n| (1..=u32::from(stats.capacity)).contains(&n)),
                        None => gear.charges.is_none(),
                    },
                "invalid starting magazine or rounds"
            );
        }
        if self.basin_liquid(world, gear, depth) {
            return self.place_basin_liquid(world, kind, gear);
        }
        let package = gear.container.as_deref().or(if def.liquid {
            def.default_container.as_deref()
        } else {
            None
        });
        let vessel = package.map(resolve).transpose()?;
        let opened = gear.flags.contains("bn_opened");
        let sealed = gear.flags.contains("bn_sealed");
        let standing = vessel
            .filter(|_| def.liquid && gear.container.is_some())
            .and_then(|kind| data.definition_for_item(kind))
            .filter(|host| world.open_ground_vessel(host));
        for _ in 0..gear.count {
            let outer = vessel
                .map(|v| self.insert(world, v, 1, gear, true))
                .transpose()?;
            let held = gear.container.as_ref().and(outer);
            if let (Some(host), Some(a)) = (held, alterations) {
                world.items.isolate(host);
                world.items.alterations.insert(host, a);
            }
            if let Some(host) = outer.filter(|_| gear.container.is_some()) {
                issue_state(world, host, gear.native.as_ref())?;
            }
            let uses = gear
                .charges
                .unwrap_or(u32::from(def.default_charges.max(1)));
            if sealed || opened || standing.is_some() {
                let host = outer.context("missing BN factory-sealed vessel")?;
                ensure!(
                    gear.container.is_some()
                        && gear.contents.is_empty()
                        && !(opened && sealed)
                        && gear.damage.is_none()
                        && ammo.is_none(),
                    "invalid sealed contents"
                );
                let n = u16::try_from(uses)?;
                let child = if let Some(vessel) = standing {
                    ensure!(
                        (self.ground_liquids || gear.flags.contains(IN_HAND))
                            && depth == 0
                            && !sealed
                            && !opened
                            && super::fits_liquid(vessel, def, n),
                        "invalid open drink"
                    );
                    world.insert_liquid(host, kind, n)?
                } else {
                    world.place_factory_drink(host, kind, n, opened)?
                };
                self.issued.liquids.push(child);
                let (poison, marks) = gear.liquid_taint();
                world.taint_liquid(host, poison, marks);
                world.items.isolate(host).born_at =
                    -i128::from(gear.rot_seconds.unwrap_or_default())
                        * i128::from(crate::MOVES_PER_TURN);
                continue;
            }
            if def.liquid && def.count_by_charges {
                if let Some(host) = outer {
                    let capacity = world.remaining_charges(host, kind);
                    if capacity > 0 {
                        let mut remaining = uses;
                        ensure!(remaining > 0, "empty starting liquid");
                        let mut host = host;
                        loop {
                            let n = u16::try_from(remaining).map_or(capacity, |n| n.min(capacity));
                            self.issued.liquids.push(world.place_liquid(host, kind, n)?);
                            let (poison, marks) = gear.liquid_taint();
                            world.taint_liquid(host, poison, marks);
                            if let Some(seconds) = gear.rot_seconds {
                                world.items.isolate(host).born_at =
                                    -i128::from(seconds) * i128::from(crate::MOVES_PER_TURN);
                            }
                            remaining -= u32::from(n);
                            if remaining == 0 {
                                break;
                            }
                            host =
                                self.insert(world, vessel.expect("outer vessel"), 1, gear, true)?;
                        }
                        for (child_index, child) in gear.contents.iter().enumerate() {
                            self.carrier_path.push(child_index);
                            let placed = self.place(world, child, depth + 1, None);
                            self.carrier_path.pop();
                            placed?;
                        }
                        continue;
                    }
                }
            }
            ensure!(
                gear.water_poison.is_none(),
                "contaminated water requires a vessel"
            );
            // A batch of bandages counts applications, up to 16 bits.
            let count = if kind == Item::Bandage {
                u16::try_from(uses).unwrap_or(u16::MAX)
            } else {
                1
            };
            ensure!(count > 0, "empty starting pack");
            let candidate = self.candidates.len();
            let id = self.insert(world, kind, count, gear, outer.is_none())?;
            if let Some(&carrier_index) = self.carrier_targets.get(&self.carrier_path) {
                ensure!(
                    gear.count == 1 && gear.container.is_none() && gear.contents.is_empty(),
                    "invalid BN animal carrier"
                );
                world
                    .items
                    .pending_carriers
                    .push(crate::world::bn_save::PendingCarrier {
                        index: carrier_index,
                        zone: self.carrier_zone.clone(),
                        instance: id,
                    });
            }
            if gear.container.is_none() {
                issue_state(world, id, gear.native.as_ref())?;
            }
            if kind == Item::Bandage {
                let mut left = uses - u32::from(count);
                while left > 0 {
                    let n = u16::try_from(left).unwrap_or(u16::MAX);
                    let next = self.insert(world, kind, n, gear, false)?;
                    world.items.native.divide(id, next);
                    left -= u32::from(n);
                }
            }
            if let Some(mask) = gear.gas_mask {
                world.items.isolate(id).gas_mask = Some(mask);
                if mask.active && gear.charges == Some(0) {
                    world.items.expiring_filters.push(id);
                }
            }
            if let Some(a) = alterations.filter(|_| gear.container.is_none()) {
                world.items.isolate(id);
                world.items.alterations.insert(id, a);
            }
            if let Some(state) = &gear.robot {
                world.items.isolate(id);
                world.items.robot_items.insert(id, state.clone());
            }
            if let Some(damage) = gear.damage {
                let max = data
                    .combat_durability(kind)
                    .or_else(|| def.fist_weapon.filter(|_| world.fist_gear).map(|(_, d)| d))
                    .map_or(0, |d| d.max_damage)
                    .max(world.armor_profile(kind).map_or(0, |d| d.max_damage))
                    // The BN loader places ground stacks before enabling the weather.
                    .max(
                        data.respirator(kind)
                            .filter(|_| {
                                world.items.native_inventory && def.use_actions.contains("GASMASK")
                            })
                            .map_or(0, |(_, p, _)| p.max_damage),
                    )
                    .max(world.additional_damage_limit(kind))
                    .max(def.pet_armor.as_ref().map_or(0, |a| a.max_damage))
                    .max(if world.advanced_gun_mods_enabled() {
                        def.gun_durability.map_or(0, |d| d.max_damage)
                    } else {
                        0
                    });
                let stack =
                    def.stackable && world.in_wave(crate::world::gates::ITEMS_GUN_UPKEEP_WEAPONS);
                ensure!(
                    count == 1
                        && (gear.count == 1 || stack)
                        && (!def.count_by_charges || stack)
                        && outer.is_none()
                        && (1..=max).contains(&damage),
                    "invalid starting item wear"
                );
                world.items.isolate(id).damage = damage;
                ensure!(world.wear_consistent(id), "invalid starting item wear");
            }
            for (part, &kind) in gear.gun_mods.iter().zip(&parts) {
                ensure!(
                    part.count == 1
                        && part.contents.is_empty()
                        && part.gun_mods.is_empty()
                        && part.fire_mode.is_none()
                        && part.gun_condition.is_none()
                        && part.magazine.is_none()
                        && world.starting_barrel(kind, part).is_some()
                        && part.container.is_none()
                        && part.flags.is_empty()
                        && part.shield_side.is_none()
                        && part.gas_mask.is_none()
                        && part.rot_seconds.is_none()
                        && part.water_poison.is_none()
                        && part.water_marks.is_none()
                        && !part.alterations.is_some_and(|a| a.reinforced),
                    "invalid nested gun modification"
                );
                let holder = world.insert_items(kind, 1, None)?;
                if let Some(damage) = part.damage {
                    ensure!(
                        (1..=world
                            .weapon_durability(kind)
                            .map_or(0, |d| d.max_damage)
                            .max(world.additional_damage_limit(kind)))
                            .contains(&damage),
                        "invalid gunmod wear"
                    );
                    world.items.isolate(holder).damage = damage;
                }
                issue_state(world, holder, part.native.as_ref())?;
                let sturdy = part
                    .alterations
                    .filter(|a| a.reinforced && world.tailoring_enabled());
                if let Some(a) = sturdy {
                    ensure!(
                        !a.fitted
                            && a.size.is_none()
                            && part.damage.is_none()
                            && world.can_reinforce_weapon(kind),
                        "invalid gunmod reinforcement"
                    );
                    world.items.isolate(holder);
                    world.items.alterations.insert(holder, a);
                }
                world.install_mod(id, holder);
                self.issued.installed.push(holder);
                if let Some(load) = world.starting_barrel(kind, part).flatten() {
                    world.items.ammo.loads.insert(holder, load);
                }
            }
            if let Some(state) = gear.gun_condition {
                world.items.isolate(id);
                world.items.ammo.condition.insert(id, state);
            }
            if let Some(mode) = &gear.fire_mode {
                // A save names the barrel by its mod, the game by its item.
                let mode = match mode.strip_prefix(super::AUX_MODE_PREFIX) {
                    Some(part) => world
                        .gun_mods(id)
                        .find(|&(_, kind)| world.item_id(kind) == part)
                        .map(|(holder, _)| super::firing::format_aux_mode(holder))
                        .context("missing underbarrel gun")?,
                    None => mode.clone(),
                };
                world.items.isolate(id);
                world.items.ammo.modes.insert(id, mode);
            }
            if let Some(mag) = magazine {
                let holder = world.insert_items(mag, 1, None)?;
                let state = gear.native.as_ref().and_then(|s| s.magazine.as_deref());
                issue_state(world, holder, state)?;
                world.install_magazine(id, holder);
                self.issued.installed.push(holder);
                if let Some(ammo) = ammo {
                    let rounds = u16::try_from(gear.charges.context("missing round count")?)?;
                    world.items.ammo.loads.insert(holder, Load { ammo, rounds });
                }
            } else if let Some(cell) = def.battery {
                if let Some(turn) = gear.relic_turn {
                    world.items.isolate(id).relic_turn = Some(turn);
                }
                if let Some(level) = gear.charges {
                    world.items.isolate(id).stored_charges = Some(level.min(cell.capacity));
                }
            } else if def.tool_capacity > 0 {
                let capacity = world.tool_capacity(id);
                if let Some(level) = gear.charges.filter(|_| capacity > 0) {
                    world.items.isolate(id).stored_charges = Some(level.min(capacity));
                }
            } else if kind != Item::Bandage && def.count_by_charges {
                let mut left = uses;
                ensure!(left > 0, "empty starting pack");
                let mut pack = id;
                let max = if self.stack_materials && super::found::is_charge_stackable(data, kind) {
                    u16::MAX
                } else {
                    pack_size(data, kind)
                };
                while left > 0 {
                    let n = u16::try_from(left).map_or(max, |n| n.min(max));
                    if n != def.default_charges {
                        world.items.portions.insert(pack, n);
                    }
                    left -= u32::from(n);
                    if left > 0 {
                        pack = self.insert(world, kind, 1, gear, false)?;
                        world.items.native.divide(id, pack);
                        // BN keeps one wear value for the whole stack.
                        if let Some(damage) = gear.damage {
                            world.items.isolate(pack).damage = damage;
                        }
                        if let Some(a) = alterations {
                            world.items.isolate(pack);
                            world.items.alterations.insert(pack, a);
                        }
                    }
                }
            } else if let Some(round) = ammo {
                let n = gear.charges.map(u16::try_from).transpose()?;
                match world.starting_load(id, round, n, self)? {
                    Some(holder) if holder != id => self.issued.installed.push(holder),
                    Some(_) => {}
                    None if n != Some(0) => {
                        let loose = StartingItem {
                            id: world.item_id(round).to_owned(),
                            count: 1,
                            charges: gear.charges,
                            ..Default::default()
                        };
                        self.place(world, &loose, depth + 1, None)?;
                    }
                    None => {}
                }
            }
            for (child_index, child) in gear.contents.iter().enumerate() {
                if world.fit_starting_toolmod(id, kind, child)? {
                    continue;
                }
                if world.tool_running(id)
                    && world.holds_cell(id)
                    && world.running_cell(id).is_none()
                    && def.tool_cells.contains(&child.id)
                {
                    let cell_kind = resolve(&child.id)?;
                    let cell_id = world.insert_items(cell_kind, 1, None)?;
                    if let Some(cell) = world.item_definition(cell_kind).and_then(|d| d.battery) {
                        if let Some(level) = child.charges {
                            world.items.isolate(cell_id).stored_charges =
                                Some(level.min(cell.capacity));
                        }
                    }
                    world.install_magazine(id, cell_id);
                    world.mark_loaded_cell(id);
                    continue;
                }
                // BN stores a mission file inside its digital medium. Keep
                // the medium's physical ID when the drive is moved or dropped.
                if let Some(files) = world.items.analysis_files.as_mut().filter(|_| {
                    child.id == crate::community::ANALYSIS_FILE
                        && child.mission_uid.is_none()
                        && def.flags.contains("DIGITAL_STORAGE")
                }) {
                    ensure!(
                        child.count == 1 && child.contents.is_empty(),
                        "invalid BN analysis file"
                    );
                    let (_, count) = files.entry(id).or_insert((kind, 0));
                    *count = count.checked_add(1).context("too many BN analysis files")?;
                } else if let Some(uid) = child.mission_uid.filter(|_| {
                    def.flags.contains("DIGITAL_STORAGE")
                        && data
                            .item_definition(&child.id)
                            .is_some_and(|d| d.flags.contains("DIGITAL"))
                }) {
                    let file = resolve(&child.id)?;
                    ensure!(
                        uid > 0 && child.count == 1 && child.contents.is_empty(),
                        "invalid BN mission file"
                    );
                    world
                        .items
                        .native_tags
                        .entry(id)
                        .or_default()
                        .push((uid, file, kind));
                } else {
                    world.record_digital_file(id, child)?;
                    let first = self.candidates.len();
                    self.carrier_path.push(child_index);
                    // BN contents-group names the holder of each spare. Pass
                    // only this outer item's id to its own direct children.
                    let pouch = (depth == 0
                        && outer.is_none()
                        && self
                            .scenario
                            .is_some_and(|o| !o.loose_magazines && !o.packed))
                    .then_some(id);
                    let placed = self.place(world, child, depth + 1, pouch);
                    self.carrier_path.pop();
                    placed?;
                    self.keep_inside(world, id, def, child, first, depth)?;
                }
            }
            // A container-item names this copy's holder. Place the charged
            // cell or loaded gun before testing storage space. A pouch names
            // its own spares through contents-group instead.
            let (host, pairs) = if let Some(host) = held.filter(|&host| {
                self.scenario.is_some_and(|o| !o.loose_guns)
                    && depth == 0
                    && data.gun_stats(kind).is_some()
                    && world.can_holster(host, id)
            }) {
                (host, &mut self.issued.holstered)
            } else if let Some(host) = held.filter(|&host| {
                self.scenario.is_some_and(|o| !o.loose_cells)
                    && depth == 0
                    && def.battery.is_some()
                    && world.empty_tool_cell_slot(host).is_some()
                    && world.tool_takes(host, kind)
            }) {
                (host, &mut self.issued.device_cells)
            } else if let Some(host) = pouch.filter(|&host| {
                outer.is_none()
                    && def.battery.is_none()
                    && !def.flags.contains("SPEEDLOADER")
                    && data.magazine_stats(kind).is_some()
                    && world.can_holster(host, id)
            }) {
                (host, &mut self.issued.pouched)
            } else {
                continue;
            };
            world.nest_starting_item(host, id)?;
            self.candidates.remove(candidate);
            pairs.push((host, id));
        }
        Ok(())
    }

    /// Keep the objects of a BN row, from `first` on, inside their holder.
    fn keep_inside(
        &mut self,
        world: &mut World<'_>,
        holder: u64,
        def: &crate::ItemDefinition,
        row: &StartingItem,
        first: usize,
        depth: u8,
    ) -> Result<()> {
        let data = world.map.catalog();
        let inner = data
            .item_definition(&row.id)
            .context("missing nested item")?;
        let sealed_can = self.seal_solids && super::found::seals_solids(def);
        if ((world.items.native_inventory && world.in_wave(gates::ITEMS_NESTED_STORAGE_IMPORT))
            || self.packed()
            || sealed_can)
            && super::nesting::stays_inside(def, inner, row)
        {
            // These include what already left a holder further down.
            for own in self.candidates.split_off(first) {
                if world.bound_outside(own.item.id) {
                    self.candidates.push(own);
                } else {
                    // Preserved solids store age relative to zero until the seal
                    // breaks (`thaw_batch` adds `elapsed_moves` on unsealing).
                    if sealed_can && row.rot_seconds.is_none() {
                        world.items.isolate(own.item.id).born_at = 0;
                    }
                    if self.packed() && depth == 0 {
                        self.record_pair(world, holder, own.item);
                    }
                    world.nest_starting_item(holder, own.item.id)?;
                }
            }
        }
        Ok(())
    }

    fn equip(mut self, world: &mut World<'_>) -> StartingEquipment {
        // BN can save two overlapping outer garments. When masks are
        // available during import, keep the protective suit on the survivor.
        // Earlier campaigns selected the garment with the most storage.
        let protect = world.items.native_inventory && world.environment.is_some();
        let mut armor: Vec<_> = self
            .candidates
            .iter()
            .filter(|c| c.wear)
            .filter_map(|c| {
                Some((
                    c.item,
                    world.armor_instance_stats(c.item.id)?,
                    c.shield_side,
                ))
            })
            .collect();
        // CRT wears one garment per layer and part. Split items take only
        // the places that are still free, so every garment that was worn
        // before still is. `items-power-armor` can drop this when garments
        // share a layer.
        armor.sort_by_key(|(it, stats, _)| {
            let def = world.item_definition(it.kind).expect("gear");
            Reverse((
                // A plate goes on after its carrier.
                !def.flags.contains(crate::catalog::ARMOR_PLATE),
                protect && def.flags.contains("GAS_PROOF"),
                !stats.is_split(),
                def.storage_ml,
            ))
        });
        // BN never weighs what a profession brings, so a new start may be as
        // heavy as anything else that the survivor picks up.
        let heavy = self.packed() && world.lifts_overload();
        let mut load = world.load();
        // Splints are no armor. Each limb takes one.
        for c in self.candidates.iter().filter(|c| c.wear) {
            let splint = world.map.catalog().splint(c.item.kind);
            let splint = splint.filter(|_| world.in_wave(crate::gates::SM_TREATMENT));
            let (Some(splint), Some(side)) = (splint, c.shield_side) else {
                continue;
            };
            let limb = match (splint.arm, side) {
                (true, crate::Side::Left) => crate::BodyPart::ArmL,
                (true, crate::Side::Right) => crate::BodyPart::ArmR,
                (false, crate::Side::Left) => crate::BodyPart::LegL,
                (false, crate::Side::Right) => crate::BodyPart::LegR,
            };
            let weight = world.dimensions(c.item).0;
            if !world.splinted(limb) && load.can_lift(weight, heavy) {
                world.collect(c.item);
                world.items.worn = world.items.worn.splinted_with(c.item.id, limb);
                load.weight_mg += weight;
            }
        }
        for (it, stats, side) in armor {
            let weight = world.dimensions(it).0;
            let clash = world.incompatible_gear(it) && !world.has_sling(it.id);
            if world.free_armor_slot_for(it.id, it.kind, stats)
                && !world.lacks_plate_room(it.kind)
                && !world.needs_container(it.kind)
                && !clash
                && load.can_lift(weight, heavy)
            {
                world.collect(it);
                world.items.worn = world.wearing(it.id, stats);
                if let Some(side) = side {
                    world.set_shield_side(it.id, side);
                }
                load.weight_mg += weight;
            }
        }
        world.order_starting_holsters(&self.issued.holstered);
        self.issued.worn = world.worn_armor_ids().collect();
        load = world.load();
        let mut weapons = self
            .candidates
            .iter()
            .filter(|c| c.wield && (c.prefer || self.scenario.is_none()))
            .filter(|c| {
                !world.items.equipped(c.item.id)
                    && (world.weapon_stats(c.item.kind).is_some()
                        || self.scenario.is_some() && world.held_tool_stats(c.item.kind).is_some()
                        || c.prefer && world.grip_stats(c.item.kind).is_some())
                    && !world.needs_container(c.item.kind)
                    && !world.incompatible_gear(c.item)
                    && load.can_lift(world.dimensions(c.item).0, heavy)
            });
        let weapon = match self.scenario {
            Some(_) => weapons.next(),
            None => weapons.min_by_key(|c| {
                (
                    !c.prefer,
                    !world
                        .ranged_weapon(c.item.id)
                        .is_some_and(|gun| gun.rounds > 0),
                    Reverse(
                        world
                            .item_definition(c.item.kind)
                            .map_or(0, |d| i64::from(d.bashing) + i64::from(d.cutting)),
                    ),
                )
            }),
        };
        if let Some(c) = weapon {
            if world.weapon_stats(c.item.kind).is_none()
                && world.held_tool_stats(c.item.kind).is_some()
            {
                world.items.profession_tool = Some((c.item.id, c.item.kind));
            }
            world.collect(c.item);
            world.items.equip_weapon(Some(c.item.id));
            self.issued.wielded = Some(c.item.id);
            load.weight_mg += world.dimensions(c.item).0;
        }
        for Candidate { item, .. } in self.candidates {
            if world.items.equipped(item.id) {
                continue;
            }
            let (weight, volume) = world.dimensions(item);
            // A full vessel that the hands cannot hold here stands on the floor.
            if !world.needs_container(item.kind)
                && !world.holds_standing_drink(item.id)
                && load.can_store(weight, volume, heavy)
            {
                world.collect(item);
                load.weight_mg += weight;
                load.volume_ml += volume;
                self.issued.carried.push(item.id);
            } else {
                self.issued.ground.push(item.id);
            }
        }
        self.issued
    }
}

/// How many charges one pack holds outside of a vessel or basin: 65,535 for
/// bandages and ammunition, else the default charges of the type.
pub(in crate::world) fn pack_size(data: &Catalog, kind: Item) -> u16 {
    if kind == Item::Bandage || data.ammo_stats(kind).is_some() {
        return u16::MAX;
    }
    data.definition_for_item(kind)
        .map_or(1, |d| d.default_charges.max(1))
}

/// Charges of a record of a counted type, and the number of packs that hold
/// them outside of a vessel.
fn packs(data: &Catalog, kind: Item, charges: u32) -> u64 {
    u64::from(charges.div_ceil(u32::from(pack_size(data, kind))).max(1))
}

/// The fewest ids that `Outfit::place` can use for this record. It never
/// exceeds what placement really uses, so a world that fits is accepted.
pub(in crate::world) fn least_objects(data: &Catalog, gear: &StartingItem) -> u64 {
    let Some(kind) = data.item_kind(&gear.id) else {
        return 1;
    };
    let Some(def) = data.definition_for_item(kind) else {
        return 1;
    };
    let charges = gear
        .charges
        .unwrap_or(u32::from(def.default_charges.max(1)));
    let sealed = gear.flags.contains("bn_sealed") || gear.flags.contains("bn_opened");
    let counted = def.count_by_charges && def.tool_capacity == 0 && def.battery.is_none();
    let mut own = if sealed {
        2
    } else if def.liquid && counted {
        let vessel = gear
            .container
            .as_deref()
            .or(def.default_container.as_deref())
            .and_then(|id| data.item_definition(id)?.container);
        let room = vessel.map_or(0, |slot| {
            u128::from(slot.capacity_ml) * u128::from(def.stack_size)
                / (def.volume_ml as u128).max(1)
        });
        let room = u32::try_from(room).map_or(u32::MAX, |n| n.min(u32::from(u16::MAX)));
        if room == 0 {
            packs(data, kind, charges)
        } else {
            let poured = 2 * u64::from(charges.div_ceil(room).max(1));
            // A basin keeps the liquid loose; the square is not known here.
            if gear.container.is_none() && def.default_charges > 0 {
                poured.min(u64::from(
                    charges.div_ceil(u32::from(def.default_charges)).max(1),
                ))
            } else {
                poured
            }
        }
    } else {
        let outer = u64::from(gear.container.is_some());
        outer
            + if kind == Item::Bandage || counted {
                packs(data, kind, charges)
            } else {
                1
            }
    };
    own += gear.gun_mods.len() as u64 + u64::from(gear.magazine.is_some());
    // A digital medium keeps its files without ids of their own.
    let storage = def.flags.contains("DIGITAL_STORAGE");
    own = own.saturating_mul(u64::from(gear.count));
    gear.contents
        .iter()
        .filter(|child| {
            !(storage
                && (child.mission_uid.is_some() || child.id == crate::community::ANALYSIS_FILE))
        })
        .fold(own, |sum, child| {
            sum.saturating_add(least_objects(data, child).saturating_mul(u64::from(gear.count)))
        })
}

/// JSON text of the item variables that placement copies onto packs.
pub(in crate::world) fn state_text(data: &Catalog, gear: &StartingItem) -> u64 {
    let size = |state: &NativeItemState| {
        let state = NativeItemState {
            vars: state.vars.clone(),
            conjured: state.conjured,
            ..Default::default()
        };
        state.nonempty().map_or(0, |state| {
            serde_json::to_string(&state).map_or(u64::MAX, |text| text.len() as u64)
        })
    };
    let own = gear.native.as_ref().map_or(0, |state| {
        let copies = data
            .item_kind(&gear.id)
            .filter(|_| gear.container.is_none())
            .filter(|&kind| {
                data.definition_for_item(kind).is_some_and(|d| {
                    d.count_by_charges && d.tool_capacity == 0 && d.battery.is_none()
                })
            })
            .map_or(1, |kind| {
                let charges = gear.charges.unwrap_or(1);
                packs(data, kind, charges)
            });
        size(state)
            .saturating_mul(copies)
            .saturating_add(state.magazine.as_deref().map_or(0, size))
    });
    gear.gun_mods
        .iter()
        .chain(&gear.contents)
        .fold(own, |sum, child| {
            sum.saturating_add(state_text(data, child))
        })
}

impl World<'_> {
    /// An import may issue at most half of the ids that a save can hold.
    /// Play and campaigns of earlier rules are not limited here.
    pub(in crate::world) fn check_new_objects(&self, last_id: u64) -> Result<()> {
        if self.elapsed_moves == 0
            && self.in_wave(gates::B_IMPORT_LIMITS)
            && last_id > MAX_NEW_OBJECTS
        {
            return Err(LimitExceeded {
                limit: ImportLimit::Objects,
                max: MAX_NEW_OBJECTS,
            }
            .into());
        }
        Ok(())
    }
}
