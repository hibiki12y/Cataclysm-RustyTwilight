//! Load from physical items. Equipped gear still weighs something, but only
//! stowed items occupy space and only worn clothing provides storage.

use std::collections::BTreeMap;

use serde::Serialize;

use super::items::Worn;
use super::sleep::one_in;
use super::suffer::{stream, Suffering};
use super::{gates, Item, ItemInstance, LiquidStack, Survivor, World, WorldNews, MOVES_PER_TURN};
use crate::CombatCondition;

/// BN `Character::suffer_while_awake`: more than four times the capacity, of
/// the survivor or of the mount, throws the survivor down each second.
pub(super) const COLLAPSE: Suffering = Suffering {
    name: "overload",
    wave: gates::CARRY_OVERLOAD,
    applies: |w| {
        w.combat_effects_enabled() && !w.in_sleep_state() && !w.passed_out() && w.crushed_by_load()
    },
    act: |w, second, _| {
        let from = second * u64::from(MOVES_PER_TURN);
        w.inflict_from(from, CombatCondition::Downed, w.elapsed_moves, 2);
    },
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Load {
    pub weight_mg: u64,
    pub volume_ml: u64,
    pub capacity_mg: u64,
    pub storage_ml: u64,
}

impl Load {
    /// Character::can_pick_weight allows up to four times capacity when the
    /// player explicitly accepts dangerous pickups.
    pub fn can_lift(self, weight_mg: u64, dangerous: bool) -> bool {
        let limit = if dangerous {
            self.capacity_mg.saturating_mul(4)
        } else {
            self.capacity_mg
        };
        self.weight_mg
            .checked_add(weight_mg)
            .is_some_and(|total| total <= limit)
    }

    pub fn can_store(self, weight_mg: u64, volume_ml: u64, dangerous: bool) -> bool {
        self.can_lift(weight_mg, dangerous)
            && self
                .volume_ml
                .checked_add(volume_ml)
                .is_some_and(|total| total <= self.storage_ml)
    }

    fn excess(self, factor: u32) -> u32 {
        let extra = self.weight_mg.saturating_sub(self.capacity_mg);
        if extra == 0 {
            return 0;
        }
        let value = u128::from(extra) * u128::from(factor) / u128::from(self.capacity_mg.max(1));
        u32::try_from(value).unwrap_or(u32::MAX)
    }

    /// Extra points in the base walking burn rate per 100 movement points.
    pub fn overburden_percent(self) -> u32 {
        self.excess(100)
    }

    pub(super) fn speed_penalty(self) -> u32 {
        self.excess(25)
    }

    /// Character::recalc_speed_bonus truncates the penalty, then
    /// Creature::get_speed floors the resulting speed at a quarter of base.
    pub fn speed(self) -> u32 {
        MOVES_PER_TURN
            .saturating_sub(self.speed_penalty())
            .max(MOVES_PER_TURN / 4)
    }

    /// CRT tracks elapsed hundredths of a second. Round up per action, keeping
    /// the original movement cost for stamina even when less than 100 moves
    /// are available each second.
    pub fn elapsed(self, moves: u32) -> u32 {
        if self.weight_mg <= self.capacity_mg {
            return moves;
        }
        let elapsed =
            (u64::from(moves) * u64::from(MOVES_PER_TURN)).div_ceil(u64::from(self.speed()));
        u32::try_from(elapsed).unwrap_or(u32::MAX)
    }
}

impl Survivor {
    /// Creature::weight_capacity for a medium human plus Character's strength bonus.
    pub fn weight_capacity_mg(self) -> u64 {
        weight_capacity_mg(self.strength)
    }
}

pub(in crate::world) fn weight_capacity_mg(strength: u8) -> u64 {
    (13 + u64::from(strength) * 4) * 1_000_000
}

impl World<'_> {
    /// Whether a pickup may load the survivor up to four times the capacity.
    /// BN asks its option `DANGEROUS_PICKUPS` only for other new items, such
    /// as a crafted one.
    pub(in crate::world) fn lifts_overload(&self) -> bool {
        self.dangerous_pickups || self.in_wave(gates::CARRY_OVERLOAD)
    }

    /// Whether the survivor can put this weight from the ground into something
    /// that he carries. BN fills containers and reloads without a look at it.
    pub(in crate::world) fn takes_up(&self, weight_mg: u64) -> bool {
        !self.limited_inventory()
            || self.in_wave(gates::ITEMS_UNWEIGHED)
            || self.load().can_lift(weight_mg, self.dangerous_pickups)
    }

    /// BN `Character::i_add_or_drop`: what comes out of something stays in the
    /// pack only up to the plain capacity. `weight_mg` is not yet in the load.
    pub(in crate::world) fn keeps_loose(&self, weight_mg: u64) -> bool {
        !self.limited_inventory()
            || !self.in_wave(gates::ITEMS_UNWEIGHED)
            || self.load().can_lift(weight_mg, self.dangerous_pickups)
    }

    /// Whether [`COLLAPSE`] keeps the survivor on the ground.
    pub(in crate::world) fn pinned_by_load(&self) -> bool {
        self.in_wave(COLLAPSE.wave) && (COLLAPSE.applies)(self)
    }

    /// Whether the load of the survivor or of the mount is above BN's limit.
    pub(in crate::world) fn crushed_by_load(&self) -> bool {
        if let Some(mount) = self.ridden_animal() {
            return self.overloads(mount);
        }
        let load = self.load();
        self.survivor.is_some() && load.weight_mg > load.capacity_mg.saturating_mul(4)
    }

    /// BN `Character::burn_move_stamina`: a step with too much weight can hurt
    /// a survivor without breath or with a bad back.
    pub(super) fn strain_under_load(&mut self, load: Load, breathless: bool) {
        if load.weight_mg <= load.capacity_mg
            || !self.in_wave(gates::CARRY_OVERLOAD)
            || !(breathless || self.has_mutation("BADBACK"))
        {
            return;
        }
        let Some(seed) = self.environment.as_ref().map(|e| e.seed) else {
            return;
        };
        // 1 in 25 at first, and more often for each half of the capacity.
        let halves = load.weight_mg.saturating_mul(5) / (load.capacity_mg / 2).max(1);
        let chance = 35_i32.saturating_sub(i32::try_from(halves).unwrap_or(i32::MAX));
        let mut rolls = stream(seed, "overload_strain", self.elapsed_moves);
        if !one_in(&mut rolls, chance.max(1)) {
            return;
        }
        self.tell_news(WorldNews::Strained);
        // One more pain for every 800 grams, up to 100.
        let excess = (load.weight_mg - load.capacity_mg) / 800_000;
        let pain = self.injuries().map_or(0, |h| h.pain());
        if excess > u64::from(pain) && pain < 100 && !self.has_mutation("NOPAIN") {
            self.spell_pain(-1);
        }
    }

    /// BN `pickup::do_pickup` says once that the load is too much now.
    /// `before` is the load at the start of the action.
    pub(super) fn note_overburden(&mut self, before: Load) {
        if self.last_pickups.is_empty()
            || before.weight_mg > before.capacity_mg
            || !self.in_wave(gates::CARRY_OVERLOAD)
            || self.has_news(&WorldNews::Overburdened)
        {
            return;
        }
        let load = self.load();
        if load.weight_mg > load.capacity_mg {
            self.tell_news(WorldNews::Overburdened);
        }
    }

    /// Actual milligrams and milliliters for one instance, including the
    /// remaining uses of a partially consumed or split bandage pack.
    pub fn dimensions(&self, instance: ItemInstance) -> (u64, u64) {
        self.physical_dimensions(
            instance.id,
            instance.kind,
            instance.count,
            self.contents(instance.id),
        )
    }

    pub(super) fn physical_dimensions(
        &self,
        id: u64,
        kind: Item,
        count: u16,
        contents: Option<LiquidStack>,
    ) -> (u64, u64) {
        if self.vehicle_assembly_enabled() && self.item_id(kind) == "generic_folded_vehicle" {
            if let Some(size) = self.folded_dimensions(id) {
                return size;
            }
        }
        if let Some(size) = self.unfinished_dimensions(id) {
            return size;
        }
        let mut base = self.batch_dimensions(kind, count, contents);
        if self.item_id(kind) == "chicken_cage" {
            base.0 = base.0.saturating_add(self.carried_cat_weight(id, count));
        }
        base.0 = base.0.saturating_add(self.occupant_weight(id, count));
        self.add_contents(id, kind, &mut base);
        self.add_toolmods(id, kind, &mut base);
        self.ammunition_dimensions(id, kind, base)
    }

    /// The weight of everything inside, and its volume if the item is a
    /// flexible container. A rigid one keeps its own volume.
    fn add_contents(&self, id: u64, kind: Item, size: &mut (u64, u64)) {
        if self.add_bn_contents(id, kind, size) {
            return;
        }
        let flexible = self
            .item_definition(kind)
            .and_then(|def| def.container)
            .is_some_and(|slot| !slot.rigid);
        for &child_id in self.items.nested_children(id) {
            let Some((weight, volume)) = self.nested_dimensions(child_id) else {
                continue;
            };
            size.0 = size.0.saturating_add(weight);
            if flexible {
                size.1 = size.1.saturating_add(volume);
            }
        }
    }

    fn batch_dimensions(
        &self,
        item: Item,
        count: u16,
        contents: Option<LiquidStack>,
    ) -> (u64, u64) {
        let Some(def) = self.item_definition(item) else {
            // Terrain-only fixtures may omit the mission battery definition.
            return (0, 0);
        };
        // Physical ammunition packs can override these initial dimensions.
        let (charges, units) = if item == Item::Bandage {
            (count, 1)
        } else {
            (def.default_charges.max(1), u64::from(count))
        };
        let mut weight = def.weight_for(charges).saturating_mul(units);
        let mut volume = def.volume_for(charges).saturating_mul(units);
        if let Some(stack) = contents {
            let liquid = self.item_definition(stack.kind).expect("placed liquid");
            weight = weight.saturating_add(liquid.weight_for(stack.charges));
            if def.container.is_some_and(|slot| !slot.rigid) {
                volume = volume.saturating_add(liquid.volume_for(stack.charges));
            }
        }
        (weight, volume)
    }

    /// Count each carried batch once. Pack volumes round independently, so
    /// summing the total number of applications first would lose precision.
    pub fn load(&self) -> Load {
        self.load_with(self.weapon_instance(), &self.items.worn, None)
    }

    /// An upper bound avoids replaying routes on maps where even collecting
    /// everything along the way cannot reduce walking speed.
    pub(super) fn pickups_can_slow(&self, load: Load) -> bool {
        if self.survivor.is_none() || self.manual_pickup {
            return false;
        }
        let mut full = load;
        for (first, batch) in self.items.batches().filter(|(_, b)| b.position.is_some()) {
            full.weight_mg = full.weight_mg.saturating_add(
                self.physical_dimensions(first, batch.kind, batch.count, batch.contents)
                    .0,
            );
        }
        // Compare raw penalties. Faster survivors can still slow down
        // beyond the point where a normal survivor reaches the speed floor.
        full.speed_penalty() > load.speed_penalty()
    }

    pub(super) fn load_with(&self, weapon: Option<u64>, worn: &Worn, dropped: Option<u64>) -> Load {
        let mut load = Load {
            capacity_mg: self.survivor.map_or(u64::MAX, |mut s| {
                s.strength = self.implant_strength(s.strength);
                (s.weight_capacity_mg() as f64 * self.mutation_effects().weight_capacity_modifier)
                    .round() as u64
            }),
            storage_ml: worn
                .ids()
                .filter_map(|id| {
                    let def = self.item_definition(self.instance(id)?.kind)?;
                    Some(self.garment_storage_ml(id, def))
                })
                .fold(self.shell_storage(), u64::saturating_add),
            ..Load::default()
        };
        if self.in_wave(super::gates::WORN_WEIGHT_CAPACITY_BONUS) {
            for id in worn.ids() {
                if let Some(def) = self
                    .instance(id)
                    .and_then(|inst| self.item_definition(inst.kind))
                {
                    load.capacity_mg = load
                        .capacity_mg
                        .saturating_add(def.weight_capacity_bonus_mg);
                }
            }
        }
        for (b, n) in self.installed_bionics() {
            load.capacity_mg = load
                .capacity_mg
                .saturating_add(b.lift_mg.saturating_mul(u64::from(n)));
            load.storage_ml = load
                .storage_ml
                .saturating_add(b.storage_ml.saturating_mul(u64::from(n)));
        }
        // BN counts ammunition in the extended arm as part of the wielded
        // weapon. Its shells take no pocket space until they are unloaded.
        if let Some((ammo, rounds)) = self
            .shotgun_shells()
            .filter(|_| self.shotgun_arm().is_some())
        {
            let def = self.item_definition(ammo).expect("loaded shotgun shells");
            load.weight_mg = load.weight_mg.saturating_add(def.weight_for(rounds));
        }
        if self.has_artifact_effect(crate::catalog::ArtifactPassive::CarryMore) {
            load.capacity_mg = load.capacity_mg.saturating_add(22_500_000);
        }
        if self.piloting_mech() {
            if let Some(bonus) = self
                .ridden_animal()
                .and_then(|m| m.definition)
                .map(|d| d.mech_str_bonus)
                .filter(|&n| n != 0)
            {
                load.capacity_mg = (u64::from(bonus) + 10) * 4_000_000;
            }
        }
        #[cfg(feature = "lua")]
        for modifier in self
            .selected_rpg_mutations()
            .filter_map(|m| m.selection.packmule_modifier)
        {
            load.storage_ml = (load.storage_ml as f64 * f64::from(modifier)) as u64;
        }
        // The gear takes no space, except that a proposed swap can pick one
        // unit of a batch. Filled containers and already equipped units have
        // their own batch.
        let gear: BTreeMap<u64, bool> = dropped
            .map(|id| (id, true))
            .into_iter()
            .chain(weapon.into_iter().chain(worn.ids()).filter_map(|id| {
                let first = self.items.batch(id)?.0;
                (dropped != Some(first)).then_some((first, false))
            }))
            .collect();
        let all = self.carried_sum();
        let (mut weight_mg, mut volume_ml) = (all.weight_mg, all.volume_ml);
        for (first, gone) in gear {
            let batch = self.items.batch(first).filter(|(id, _)| *id == first);
            let Some((_, batch)) = batch.filter(|(_, b)| b.position.is_none()) else {
                continue;
            };
            let (weight, volume) =
                self.physical_dimensions(first, batch.kind, batch.count, batch.contents);
            volume_ml = volume_ml.saturating_sub(volume);
            if gone {
                weight_mg = weight_mg.saturating_sub(weight);
            } else {
                volume_ml = volume_ml
                    .saturating_add(self.batch_dimensions(batch.kind, batch.count - 1, None).1);
            }
        }
        load.weight_mg = load.weight_mg.saturating_add(weight_mg);
        load.volume_ml = load.volume_ml.saturating_add(volume_ml);
        load
    }

    /// Check an equipment change before mutating the slots. Dropping the worn
    /// jacket removes its storage without moving the jacket into the inventory.
    pub(super) fn fits_equipment(
        &self,
        weapon: Option<u64>,
        worn: &Worn,
        dropped: Option<u64>,
    ) -> bool {
        if self.survivor.is_none() {
            return true;
        }
        let projected = self.load_with(weapon, worn, dropped);
        projected.volume_ml <= projected.storage_ml
    }

    /// Check the base kind without contents. Use `pickup_preview` for a physical item.
    pub fn can_lift(&self, kind: Item, count: u16, dangerous: bool) -> bool {
        self.survivor.is_none()
            || self
                .load()
                .can_lift(self.batch_dimensions(kind, count, None).0, dangerous)
    }

    /// Check base mass and volume without contents. Scenarios without a
    /// survivor keep their unlimited inventory.
    pub fn can_store(&self, kind: Item, count: u16, dangerous: bool) -> bool {
        let (weight, volume) = self.batch_dimensions(kind, count, None);
        self.survivor.is_none() || self.load().can_store(weight, volume, dangerous)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Point, Survivor, Wave};
    use serde_json::json;

    /// What: direct `children(id)` traversal in `add_contents` matches a naive
    /// recursive `nested(id).filter(|c| c.depth == 1)` walk across 3 nesting
    /// levels for both rigid and flexible containers.
    /// Why: `[SAFE-2]` eliminates `O(L * N)` `Nests::tree()` `Vec` allocations.
    /// How: nest `inner` (with a `rock`) inside `mid` inside `outer` and assert
    /// exact weight and volume agreement between both implementations.
    #[test]
    fn add_contents_direct_children_matches_tree_traversal() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
                {"type":"CONTAINER","id":"flex_outer","name":"sack","weight":"100 g","volume":"500 ml","contains":"5 L","seals":true,"rigid":false},
                {"type":"CONTAINER","id":"rigid_mid","name":"box","weight":"200 g","volume":"2 L","contains":"2 L","seals":true,"rigid":true},
                {"type":"CONTAINER","id":"flex_inner","name":"pouch","weight":"50 g","volume":"100 ml","contains":"1 L","seals":true,"rigid":false},
                {"type":"GENERIC","id":"rock","name":"rock","weight":"300 g","volume":"250 ml"}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        let outer = w
            .give_starting_item(data.item_kind("flex_outer").unwrap())
            .unwrap();
        let mid = w
            .give_starting_item(data.item_kind("rigid_mid").unwrap())
            .unwrap();
        let inner = w
            .give_starting_item(data.item_kind("flex_inner").unwrap())
            .unwrap();
        let rock = w
            .give_starting_item(data.item_kind("rock").unwrap())
            .unwrap();
        w.put_in(rock, inner).unwrap();
        w.put_in(inner, mid).unwrap();
        w.put_in(mid, outer).unwrap();

        fn naive(w: &World<'_>, id: u64) -> (u64, u64) {
            let it = w
                .instance(id)
                .map(|i| (i.kind, i.count, w.contents(id)))
                .unwrap_or_else(|| {
                    let b = w.items.nested_batch(id).unwrap();
                    (b.kind, b.count, b.contents)
                });
            let mut size = w.batch_dimensions(it.0, it.1, it.2);
            let flexible = w
                .item_definition(it.0)
                .and_then(|d| d.container)
                .is_some_and(|c| !c.rigid);
            for child in w.nested(id).filter(|c| c.depth == 1) {
                let (cw, cv) = naive(w, child.id);
                size.0 += cw;
                if flexible {
                    size.1 += cv;
                }
            }
            size
        }

        let got = w.load();
        let expected = naive(&w, outer);
        assert_eq!((got.weight_mg, got.volume_ml), expected);
        // `rigid_mid` hides `inner` + `rock` volume, while `flex_outer` adds `rigid_mid` volume.
        assert_eq!(expected, (650_000, 2_500));
    }

    /// Checks `#499`: worn armor and enchanted belts add `weight_capacity_bonus`
    /// (including `copy-from` overrides) to carry capacity only while worn and
    /// only in `WORN_WEIGHT_CAPACITY_BONUS`, preserving pre-gate `0.250.0`.
    #[test]
    fn worn_weight_capacity_bonus_applies_only_in_wave() {
        use crate::{Catalog, MapSpec, Point, Survivor, Wave, World};
        use serde_json::json;

        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
                {"type":"ARMOR","id":"belt","name":{"str":"belt"},"weight":"200 g","volume":"250 ml",
                 "covers":["torso"],"coverage":10,"material_thickness":1,"storage":"15 L","weight_capacity_bonus":"10 kg"},
                {"type":"ARMOR","id":"exo_base","name":{"str":"exo base"},"weight":"5 kg","volume":"10 L",
                 "covers":["legs"],"coverage":100,"material_thickness":1,"weight_capacity_bonus":"25 kg"},
                {"type":"ARMOR","id":"exo_heavy","copy-from":"exo_base","name":{"str":"exo heavy"},
                 "weight_capacity_bonus":"55 kg"}
            ])
            .to_string(),
        )
        .unwrap();
        let build = |wave| {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w
        };

        let mut w = build(Wave::CURRENT);
        let base_cap = w.load().capacity_mg;
        let belt = w
            .give_starting_item(data.item_kind("belt").unwrap())
            .unwrap();
        let exo = w
            .give_starting_item(data.item_kind("exo_heavy").unwrap())
            .unwrap();
        assert_eq!(w.load().capacity_mg, base_cap);
        w.apply(crate::Action::ToggleInstance(belt));
        assert!(w.worn_armor_ids().any(|id| id == belt));
        assert_eq!(w.load().capacity_mg, base_cap + 10_000_000);
        w.apply(crate::Action::ToggleInstance(exo));
        assert!(w.worn_armor_ids().any(|id| id == exo));
        assert_eq!(w.load().capacity_mg, base_cap + 65_000_000);

        let mut old = build(Wave::of_release("0.250.0").unwrap());
        let obelt = old
            .give_starting_item(data.item_kind("belt").unwrap())
            .unwrap();
        old.apply(crate::Action::ToggleInstance(obelt));
        assert!(old.worn_armor_ids().any(|id| id == obelt));
        assert_eq!(old.load().capacity_mg, base_cap);
    }
}
