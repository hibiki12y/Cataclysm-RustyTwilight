//! Store physical batches, not the derived inventory counts, ground piles or
//! load. Rebuild those indexes from checked disjoint ranges on restoration.

use super::{active, native::wear_fits};
use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{
    ammunition::{Installed, Load},
    Batch, Ground, Item, Items, LiquidStack, World,
};
use crate::{fingerprint::Fingerprint, gates, BodyPart, Catalog, Map, Point, Side};

const MAX_OBJECTS: u64 = 1 << 20;

fn is_zero(n: &i128) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Inventory {
    pub(in crate::world) last_id: u64,
    carried: Vec<Record>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cargo: Vec<Record>,
    weapon: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attack: Option<String>,
    worn: Vec<u64>,
    shield_side: Option<Side>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    splints: Vec<WornSplint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    layer_order: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    craft: Option<crate::crafting::CraftActivity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workshop: Option<super::crafting::Workshop>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    moved_media: BTreeMap<u64, u64>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WornSplint {
    item: u64,
    limb: BodyPart,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Object {
    id: u64,
    kind: String,
    count: u16,
    position: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    liquid: Option<(u64, String, u16)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    water_poison: Option<u8>,
    #[serde(default, skip_serializing_if = "crate::Marks::is_none")]
    water_marks: crate::Marks,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    charges: Option<u32>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    relic_turn: Option<u64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    gas_mask: Option<super::GasMask>,
    damage: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provenance: Option<super::crafting::History>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    alterations: Option<crate::crafting::Alterations>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    robot: Option<crate::character::RobotItemState>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    native: Option<crate::character::NativeItemState>,
    #[serde(default, skip_serializing_if = "is_zero")]
    born_at: i128,
    /// Only a native food bonus can move the rot clock past the present.
    #[serde(default, skip_serializing_if = "is_zero")]
    freshness_bonus_moves: i128,
    #[serde(default, skip_serializing_if = "is_zero")]
    rot_delta: i128,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Record {
    object: Object,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    magazine: Option<Object>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gun_mods: Vec<Object>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fire_mode: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    preferred_ammo: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gun_condition: Option<crate::GunCondition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    load: Option<(String, u16)>,
    /// Loaded rounds of installed auxiliary barrels: `(mod_id, ammo_id, rounds)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    aux_loads: Vec<(u64, String, u16)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    loose: Option<u16>,
    /// Solid items inside, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    contents: Vec<Record>,
}

/// Track ranges, never allocate by id. A long game may have very few live
/// objects and large gaps left by spent items.
#[derive(Default)]
pub(in crate::world) struct Ids {
    ranges: BTreeMap<u64, u64>,
    live: u64,
}

impl Ids {
    /// A consumed object owns its number even after it leaves the world.
    pub(in crate::world) fn spent(&mut self, id: u64, last: u64) -> Result<()> {
        self.claim(id, 1, last)
    }

    pub(in crate::world) fn reserve(&mut self, first: u64, count: u16, last: u64) -> Result<()> {
        self.claim(first, count, last)?;
        self.live += u64::from(count);
        ensure!(self.live <= MAX_OBJECTS, "too many live items");
        Ok(())
    }

    fn claim(&mut self, first: u64, count: u16, last: u64) -> Result<()> {
        ensure!(first > 0 && count > 0, "empty item range");
        let end = first
            .checked_add(u64::from(count) - 1)
            .context("item id overflow")?;
        ensure!(
            end <= last
                && self
                    .ranges
                    .range(..=end)
                    .next_back()
                    .map_or(true, |(_, &prior)| prior < first),
            "overlapping or unallocated item id {first}"
        );
        self.ranges.insert(first, end);
        Ok(())
    }
}

pub(in crate::world) fn resolve(data: &Catalog, id: &str) -> Result<Item> {
    // A terrain-only scenario can use the seven built-in ids without a
    // corresponding catalog kind. Never reinterpret a missing dynamic id.
    data.item_kind(id)
        .or_else(|| Item::ALL.into_iter().find(|i| i.builtin_id() == Some(id)))
        .with_context(|| format!("unknown saved item {id}"))
}

impl World<'_> {
    /// Hash each live type once, in BN name order. Parked maps, installed
    /// magazines and a monster's pre-rolled loot can introduce new types
    /// after character creation. A catalog index may change between runs.
    pub(in crate::world) fn item_rules(&self) -> Result<u64> {
        let data = self.map.catalog();
        ensure!(
            self.items
                .ammo
                .preferred
                .iter()
                .all(|(&weapon, &source)| self.preference_fits(weapon, source)),
            "missing or incompatible ammunition preference"
        );
        let parked = self.zones.parked.values();
        let mut kinds = BTreeMap::new();
        let mut add = |kind| {
            kinds.insert(data.item_id(kind), kind);
        };
        let mut count = 0u64;
        for batch in self
            .items
            .batches
            .values()
            .chain(self.items.cargo.values())
            .chain(parked.clone().flat_map(|z| z.ground.batches.values()))
            .chain(self.items.ammo.installed.values().map(|mag| &mag.batch))
            .chain(
                self.items
                    .ammo
                    .mods
                    .values()
                    .flatten()
                    .map(|part| &part.batch),
            )
            .chain(self.items.nested.batches().map(|(_, b)| b))
        {
            add(batch.kind);
            if self.gun_mods_enabled() {
                for kind in data.integral_mods(batch.kind) {
                    add(kind);
                }
            }
            count += u64::from(batch.units());
            if let Some(stack) = batch.contents {
                add(stack.kind);
                count += 1;
            }
            ensure!(count <= MAX_OBJECTS, "too many live items");
        }
        for load in self.items.ammo.loads.values() {
            add(load.ammo);
        }
        // Ingredients inside unfinished work may occur nowhere else.
        for kind in self.unfinished_kinds() {
            add(kind);
        }
        let inside = self.contained_creatures();
        let actors = self.zombies.iter().chain(parked.flat_map(|z| &z.monsters));
        for actor in actors.chain(inside) {
            for &(kind, _) in actor.death_loot() {
                add(kind);
            }
        }
        for part in self.items.native.toolmod_ids() {
            add(resolve(data, part)?);
        }
        for bomb in self.saved_ranged().iter().flat_map(|r| &r.explosives) {
            add(resolve(data, &bomb.item_id)?);
        }
        // Parts of a fragile weapon need their definitions, also when no
        // loose copy is left.
        for name in self.fragile_part_kinds() {
            add(resolve(data, &name)?);
        }
        let mut hash = Fingerprint::new();
        if self.gun_mods_enabled() {
            hash.record(&"BN gun modifications")?;
            if self.advanced_gun_mods_enabled() {
                hash.record(&"BN difficult attachments and mounted recoil")?;
                if self.burst_fire_enabled() {
                    hash.record(&"BN firing modes")?;
                    if self.gun_reliability_enabled() {
                        hash.record(&"BN gun reliability")?;
                        if self.gun_wear_enabled() {
                            hash.record(&"BN gunmod wear, rust and found guns")?;
                        }
                    }
                }
            }
        }
        if let Some(workshop) = &self.items.workshop {
            // The workshop stream position and original inputs affect the
            // next outcome even if all visible objects are identical.
            hash.record(&(
                "BN repair and component recovery",
                workshop,
                &self.items.provenance,
            ))?;
        }
        if self.tailoring_enabled() {
            hash.record(&("BN garment fit and reinforcement", &self.items.alterations))?;
        }
        if self.food_temperature_enabled() {
            hash.record(&"BN temperature-dependent food rot")?;
        }
        if self.items.native_inventory {
            hash.record(&"BN item state")?;
        }
        if self.needs.is_some() {
            hash.record(&data.needs_rates())?;
        }
        if self.parasites_enabled() {
            hash.record(&"BN foodborne parasites")?;
            for m in data.mutations().filter(|m| m.food_parasite_immune) {
                hash.record(&("mutation", &m.id))?;
            }
            for b in data.bionics().filter(|b| b.food_parasite_immune) {
                hash.record(&("bionic", &b.id))?;
            }
        }
        if self.disease_progression_enabled() {
            // An empty pack may already have disappeared. Its action, dose,
            // flags and serving stats still matter when resuming an illness.
            hash.record(&"BN oral disease treatments")?;
            for def in data.item_definitions() {
                if let Some(dose) = def.medicine {
                    hash.record(&(def, dose))?;
                }
            }
        }
        if self.in_wave(crate::gates::SM_TREATMENT) && self.injuries.is_some() {
            // A dressing whose last pack is used up still binds its rules.
            self.record_treatment_rules(&mut hash)?;
        }
        if self.incendiaries_enabled() {
            hash.record(&("BN incendiaries", data.thrown_rules()?))?;
        }
        for (id, kind) in kinds {
            let definition = self.item_definition(kind);
            if self.burns_fuel() {
                hash.record(&definition.map(|d| &d.materials))?;
            }
            if self.in_wave(super::super::gates::ITEMS_GUN_UPKEEP_WEAPONS) {
                hash.record(&definition.map(|d| (d.chip_resistance, d.stackable)))?;
            }
            if self.tailoring_enabled() {
                hash.record(&definition.map(|d| d.reinforceable))?;
            }
            if self.smart_purification_enabled() {
                hash.record(&definition.map(|d| d.soft))?;
            }
            if let Some(split) = self.split_armor(kind) {
                let cloth = definition.map(|d| (d.wet_loss, d.wind_resist));
                hash.record(&("BN split armor", split.soft, cloth))?;
            }
            if self.tracks_seals() || !self.items.nested.is_empty() {
                hash.record(&definition.map(|d| {
                    (
                        d.preserves,
                        d.opened_package,
                        &d.unseals_into,
                        d.unseals_into
                            .as_deref()
                            .and_then(|name| data.item_definition(name)),
                    )
                }))?;
            }
            if self.training.is_some() {
                hash.record(
                    &definition.map(|d| (d.tool_capacity, d.tool_initial, &d.default_container)),
                )?;
            }
            hash.record(&(
                id,
                definition,
                self.weapon_stats(kind),
                self.armor_stats(kind),
            ))?;
            if self.needs.is_some() {
                hash.record(&data.food_stats(kind))?;
            }
            if self.combat_enabled() {
                hash.record(&(
                    self.weapon_durability(kind),
                    self.armor_profile(kind),
                    definition.map(|d| d.conductive),
                ))?;
            }
            if self.gun_mods_enabled() {
                if self.advanced_gun_mods_enabled() {
                    hash.record(&(
                        data.gun_stats(kind)
                            .map(|g| (g.legacy_durability, g.wear_dispersion)),
                        data.gun_mod_stats(kind).map(|m| m.difficult),
                    ))?;
                }
                hash.record(&(
                    data.gun_mod_stats(kind),
                    data.gun_stats(kind).map(|g| &g.mounts),
                    definition.map(|d| &d.weapon_categories),
                ))?;
                // What the sizes of a sawn gun read besides the above.
                if self.in_wave(gates::ITEMS_METAL_CUTTING) {
                    let part = data.gun_mod_stats(kind).is_some();
                    let bare = definition.is_some_and(|d| part && d.no_volume);
                    let old = data.gun_stats(kind).map_or(0, |g| g.mounts.old_barrel_ml);
                    if bare || old > 0 {
                        hash.record(&(bare, old))?;
                    }
                }
                if self.gun_slings_enabled() {
                    hash.record(&data.gun_mod_stats(kind).map(|m| m.armor))?;
                }
            }
            if self.gun_reliability_enabled() {
                hash.record(&(
                    data.gun_stats(kind).map(|g| g.reliability),
                    data.ammo_stats(kind).map(|a| a.effects),
                    data.gun_mod_stats(kind).map(|m| m.waterproof),
                ))?;
            }
            if self.gun_wear_enabled() {
                hash.record(&(
                    data.gun_mod_stats(kind).and_then(|m| m.wear),
                    data.gun_stats(kind)
                        .map(|g| (&g.default_magazine, &g.default_ammo)),
                    data.magazine_stats(kind)
                        .map(|m| (&m.default_ammo, m.count)),
                    data.gun_stats(kind)
                        .map(|g| g.reliability.effects.skips_mod_wear),
                    data.ammo_stats(kind)
                        .map(|a| (a.loudness, a.effects.skips_mod_wear)),
                    definition.map(|d| (d.max_damage, d.materials.contains("iron"))),
                ))?;
            }
            if self.burst_fire_enabled() {
                hash.record(&(
                    data.gun_stats(kind).map(|g| (&g.modes, g.attack_time)),
                    data.gun_mod_stats(kind)
                        .map(|m| (&m.modes, m.mode_difficulty)),
                ))?;
            }
            if self.active_tools_enabled() {
                if let Some(d) = definition.filter(|d| active::is_tool(d)) {
                    hash.record(&(
                        "BN running tool",
                        (d.turns_per_charge, d.power_draw, d.charges_per_use),
                        (d.tool_capacity, d.tool_initial, &d.tool_cells),
                        (&d.revert_to, &d.flags, active::refusal(d)),
                    ))?;
                    let cells = self.cells_of(d);
                    if d.tool_cells.is_empty() && !cells.is_empty() {
                        let label = if d.mana_cells.is_empty()
                            || !self.in_wave(crate::gates::ITEMS_SPELL_TARGETS)
                        {
                            "BN gas cells"
                        } else {
                            "BN mana crystals"
                        };
                        hash.record(&(label, cells))?;
                    }
                }
            }
            if self.grades_shots() {
                hash.record(&(
                    data.gun_stats(kind)
                        .map(|g| g.reliability.effects.grading()),
                    data.ammo_stats(kind).map(|a| a.effects.grading()),
                    self.item_definition(kind)
                        .map(|d| (d.flags.contains("NO_DAMAGE"), d.liquid)),
                ))?;
            }
            if self.in_wave(crate::world::gates::SM_SENSES) {
                hash.record(&(
                    data.gun_stats(kind)
                        .map(|g| (g.loudness, g.mounts.suppressed)),
                    data.ammo_stats(kind).map(|a| a.loudness),
                ))?;
            }
            if self.toolmods_enabled() {
                if let Some(d) = definition {
                    if d.tool_mod.is_some() || !d.tool_ammo.is_empty() {
                        hash.record(&(
                            "BN tool modifications",
                            &d.tool_mod,
                            &d.tool_ammo,
                            &d.own_cells,
                        ))?;
                    }
                }
            }
            self.record_uses(kind, &mut hash)?;
            self.record_relic_rules(kind, &mut hash)?;
            if self.ranged_enabled() {
                hash.record(&(
                    data.gun_stats(kind),
                    data.ammo_stats(kind),
                    data.magazine_stats(kind),
                    data.explosion_stats(kind),
                    data.thrown_damage(kind),
                ))?;
            }
        }
        if self.in_wave(crate::world::gates::NPC_COMBAT_SHOOTING) {
            hash.record(&data.even_good())?;
        }
        Ok(hash.finish())
    }

    fn save_object(&self, id: u64, batch: Batch) -> Object {
        let clock = batch.rot_clock(self);
        Object {
            id,
            kind: self.item_id(batch.kind).to_owned(),
            count: batch.count,
            position: batch.position,
            charges: batch.stored_charges,
            relic_turn: batch.relic_turn,
            gas_mask: batch.gas_mask.filter(|_| self.fungal_infections_enabled()),
            damage: batch.damage,
            provenance: self.items.provenance.get(&id).cloned(),
            alterations: self.items.alterations.get(&id).copied(),
            robot: self.items.robot_items.get(&id).cloned(),
            native: self.items.native.record(id).cloned(),
            born_at: batch.born_at.min(clock),
            freshness_bonus_moves: (batch.born_at - clock).max(0),
            rot_delta: batch.rot_delta
                + self.items.food_clock.as_ref().map_or(0, |c| c.pending(id)),
            water_poison: batch.contents.map(|s| s.poison).filter(|&n| n > 0),
            water_marks: batch.contents.map(|s| s.marks).unwrap_or_default(),
            liquid: batch
                .contents
                .map(|l| (l.id, self.item_id(l.kind).to_owned(), l.charges)),
        }
    }

    fn save_record(&self, (id, batch): (u64, Batch)) -> Record {
        let ammo = &self.items.ammo;
        let magazine = ammo
            .installed
            .get(&id)
            .map(|mag| self.save_object(mag.id, mag.batch));
        let holder = magazine.as_ref().map_or(id, |m| m.id);
        Record {
            object: self.save_object(id, batch),
            magazine,
            fire_mode: ammo.modes.get(&id).cloned(),
            preferred_ammo: self.preferred_ammo(id),
            gun_condition: ammo.condition.get(&id).copied(),
            gun_mods: ammo
                .mods
                .get(&id)
                .into_iter()
                .flatten()
                .map(|m| self.save_object(m.id, m.batch))
                .collect(),
            load: ammo
                .loads
                .get(&holder)
                .map(|load| (self.item_id(load.ammo).to_owned(), load.rounds)),
            aux_loads: ammo
                .mods
                .get(&id)
                .into_iter()
                .flatten()
                .filter_map(|m| {
                    let load = ammo.loads.get(&m.id)?;
                    Some((m.id, self.item_id(load.ammo).to_owned(), load.rounds))
                })
                .collect(),
            loose: self.items.portions.get(&id).copied(),
            contents: self
                .items
                .nested
                .children(id)
                .iter()
                .map(|&child| {
                    let batch = *self.items.nested.get(child).expect("listed child");
                    self.save_record((child, batch))
                })
                .collect(),
        }
    }

    pub(in crate::world) fn save_inventory(&self) -> Inventory {
        Inventory {
            last_id: self.items.last_id,
            carried: self
                .items
                .batches()
                .filter(|(_, b)| b.position.is_none())
                .map(|it| self.save_record(it))
                .collect(),
            cargo: self
                .items
                .cargo
                .iter()
                .map(|(&id, &b)| self.save_record((id, b)))
                .collect(),
            weapon: self.items.weapon,
            attack: self.items.attack.clone(),
            worn: self.worn_armor_ids().collect(),
            shield_side: self.shield_side(),
            layer_order: self.items.worn.order().to_vec(),
            splints: self
                .splints()
                .iter()
                .map(|&(item, limb)| WornSplint { item, limb })
                .collect(),
            craft: self.items.craft.clone(),
            workshop: self.items.workshop.clone(),
            moved_media: self.items.moved_media.clone(),
        }
    }

    pub(in crate::world) fn save_ground(&self, parked: Option<&Ground>) -> Vec<Record> {
        let batches = parked.map_or(&self.items.batches, |g| &g.batches);
        batches
            .iter()
            .filter(|(_, b)| b.position.is_some())
            .map(|(&id, &batch)| self.save_record((id, batch)))
            .collect()
    }

    fn restore_object(&mut self, obj: &Object, ids: &mut Ids, installed: bool) -> Result<Batch> {
        let data = self.map.catalog();
        let kind = resolve(data, &obj.kind)?;
        let def = self.item_definition(kind);
        let loose_liquid = def.is_some_and(|d| d.liquid && d.count_by_charges);
        ensure!(
            def.is_some() || kind == Item::Battery,
            "missing item definition {}",
            obj.kind
        );
        ensure!(
            obj.born_at == 0
                || (obj.liquid.is_none()
                    && (1..=i128::from(self.elapsed_moves)).contains(&obj.born_at)
                    && self.tracks_transform_age(kind))
                || (self.needs.is_some()
                    && obj.born_at <= i128::from(self.elapsed_moves)
                    && (obj.born_at >= 0
                        || self.items.native_inventory
                        || self.ingredient_age_enabled()
                        || self.corpse_decay_enabled())
                    && (obj.liquid.is_some() || data.food_stats(kind).is_some())),
            "invalid food age"
        );
        let mut batch = Batch {
            born_at: obj.born_at,
            rot_delta: obj.rot_delta,
            kind,
            position: obj.position,
            count: obj.count,
            contents: None,
            stored_charges: obj.charges,
            relic_turn: obj.relic_turn,
            gas_mask: obj.gas_mask,
            damage: obj.damage,
        };
        ids.reserve(obj.id, batch.units(), self.items.last_id)?;
        ensure!(
            obj.count > 0 && (!installed || (obj.count == 1 && obj.position.is_none())),
            "invalid object count or installed magazine"
        );
        let parts = obj.native.as_ref().map_or(&[][..], |s| &s.toolmods);
        let capacity = self
            .fitted_kind(kind, parts)
            .map_or(0, |tool| tool.capacity);
        match (obj.charges, def.and_then(|d| d.battery)) {
            (None, None) => {}
            (Some(level), Some(cell)) if level <= cell.capacity => {}
            (Some(level), None) if batch.units() == 1 && capacity > 0 && level <= capacity => {}
            _ => anyhow::bail!("invalid stored charge for {}", obj.kind),
        }
        if let Some(turn) = obj.relic_turn {
            self.check_relic_clock(kind, turn)?;
        }
        if let Some(mask) = obj.gas_mask {
            ensure!(!installed && obj.count == 1, "invalid gas mask state");
            self.check_gas_mask(kind, mask, obj.charges)?;
        }
        if obj.damage > 0 {
            ensure!(
                obj.damage <= self.marked_limit(kind) && batch.units() == 1,
                "invalid item damage"
            );
        }
        if let Some(n) = obj.water_poison {
            ensure!(
                self.water_sources_enabled()
                    && obj
                        .liquid
                        .as_ref()
                        .is_some_and(|(_, name, _)| (1..=super::max_water_poison(name))
                            .contains(&n)
                            || n > 0 && self.in_wave(crate::world::gates::B_TAINTED_FOOD)),
                "invalid water contamination"
            );
        }
        ensure!(
            (obj.water_marks.is_none() || obj.liquid.is_some())
                && (obj.water_marks.is_none() && !obj.native.as_ref().is_some_and(|s| s.tainted())
                    || self.in_wave(crate::world::gates::B_TAINTED_FOOD)),
            "invalid taint"
        );
        if let Some((id, name, charges)) = &obj.liquid {
            let host = def.context("missing container")?;
            let slot = host.container.context("liquid without a container")?;
            let liquid = resolve(data, name)?;
            let content = self.item_definition(liquid).context("missing liquid")?;
            ensure!(
                batch.units() == 1
                    && super::fits_liquid(host, content, *charges)
                    && (slot.seals
                        || host.unseals_into.is_some()
                        || self.tracks_seals() && host.opened_package
                        || (obj.position.is_some() || self.items.upright)
                            && self.open_ground_vessel(host)),
                "invalid container contents"
            );
            ids.reserve(*id, 1, self.items.last_id)?;
            batch.contents = Some(LiquidStack {
                id: *id,
                kind: liquid,
                charges: *charges,
                poison: obj.water_poison.unwrap_or(0),
                marks: obj.water_marks,
            });
        }
        if batch.born_at < 0 {
            let edible = batch.contents.map_or(kind, |liquid| liquid.kind);
            ensure!(
                batch.born_at >= -(i128::from(i32::MAX) * i128::from(crate::MOVES_PER_TURN))
                    && data.food_stats(edible).is_some_and(|s| s.spoils_seconds > 0
                        && (self.items.native_inventory
                            || self.corpse_decay_enabled()
                            || -batch.born_at
                                <= i128::from(s.spoils_seconds)
                                    * i128::from(crate::MOVES_PER_TURN))),
                "invalid initial food age"
            );
        }
        if self.tracks_seals()
            && def.is_some_and(|d| d.preserves && d.unseals_into.is_some())
            && batch.contents.is_some()
        {
            ensure!(batch.born_at <= 0, "invalid sealed food age");
        }
        if obj.freshness_bonus_moves != 0 {
            let edible = batch.contents.map_or(kind, |liquid| liquid.kind);
            ensure!(
                self.needs.is_some()
                    && batch.born_at == batch.rot_clock(self)
                    && data
                        .food_stats(edible)
                        .is_some_and(|s| s.spoils_seconds > 0)
                    && (1..=-self.minimum_food_rot() * i128::from(crate::MOVES_PER_TURN))
                        .contains(&obj.freshness_bonus_moves),
                "invalid initial food bonus"
            );
            batch.born_at += obj.freshness_bonus_moves;
        }
        batch.validate_rot(self)?;
        if obj.gas_mask.is_some_and(|mask| mask.active) && obj.charges == Some(0) {
            self.items.expiring_filters.push(obj.id);
        }
        let limit = self.quantity_limit();
        self.items
            .add_total(kind, u32::from(obj.count), limit)
            .context("saved quantity overflow")?;
        if obj.position.is_none() && !installed {
            let q = self.items.quantities.get_mut(&kind).expect("reserved kind");
            q.carried += u32::from(obj.count);
        }
        if let Some(altered) = obj.alterations {
            ensure!(
                batch.units() == 1 && self.valid_alterations(kind, batch.damage, altered),
                "invalid fitted or reinforced garment"
            );
            self.items.alterations.insert(obj.id, altered);
        }
        if let Some(state) = &obj.robot {
            ensure!(
                self.robot_item_state_enabled()
                    && !installed
                    && batch.units() == 1
                    && batch.contents.is_none()
                    && self.valid_robot_item(kind, state),
                "invalid robot item state"
            );
            self.items.robot_items.insert(obj.id, state.clone());
        }
        if let Some(state) = &obj.native {
            ensure!(
                self.in_wave(1)
                    && (state.fuse.is_none() || self.in_wave(2))
                    && (state.cuffs.is_none() || self.combat_tools_enabled())
                    && (state.counter.is_none() || self.in_wave(gates::B_ACTIVE_TOOLS))
                    && (state.fuse.is_none()
                        || data.lit_preview(kind).is_none()
                        || self.in_wave(gates::COMBAT_INCENDIARIES))
                    && (state.rounds.is_none()
                        || (self.in_wave(gates::COMBAT_INCENDIARIES)
                            && data.thrown_tool(kind)
                                == Some(crate::catalog::ThrownTool::FirecrackerPack)
                            && state.fuse.is_some()))
                    && (!state.singed() || self.burns_fuel())
                    && (!state.carries_import_state()
                        || self.in_wave(crate::world::gates::ITEMS_IMPORT_STATE))
                    && (state.dropped.is_none() || self.in_wave(gates::BAG_GROUPS))
                    && (state.owner.is_none() && state.old_owner.is_none()
                        || self.ownership_enabled())
                    && (!state.heats_food || self.in_wave(super::super::gates::ITEMS_FOOD_HEATING))
                    && (state.radio_channel.is_none() || self.in_wave(gates::ITEMS_RADIO_CONTROL))
                    && (state.recipes.is_empty() && state.books.is_empty()
                        || self.in_wave(crate::world::gates::B_ITEM_LABELS))
                    && batch.units() == 1
                    && (!loose_liquid
                        || self.genome_dna(kind)
                        || (self.in_wave(crate::world::gates::ITEMS_SPILL_RECOVERY)
                            && state.only_taint()))
                    && state.valid()
                    && self.valid_faults(kind, state)
                    && (state.clothing_mods.is_empty()
                        || (self.in_wave(gates::ITEMS_CLOTHING_MODS)
                            && state
                                .clothing_mods
                                .iter()
                                .all(|flag| data.clothing_mods().iter().any(|m| m.flag == *flag))))
                    && state.magazine.is_none()
                    && state.carried_damage == 0
                    && (!state.carries_wear() || self.in_wave(crate::world::gates::B_EXACT_WEAR))
                    && wear_fits(batch.damage, state.wear, self.marked_limit(kind)),
                "invalid item state"
            );
            if state.craft.is_some() {
                self.check_unfinished_item(kind, state)?;
            }
            self.check_toolmods(kind, &state.toolmods, batch.units() == 1 && !installed)?;
            if let Some(used) = state.running {
                // A mod can have taken the reservoir away.
                let charges = obj.charges.or((capacity == 0).then_some(0));
                self.check_running(kind, installed, used, charges)?;
            }
            self.items.native.insert(obj.id, state.clone());
        }
        if let Some(history) = &obj.provenance {
            ensure!(
                self.items.workshop.is_some() && batch.units() == 1,
                "unexpected crafted component history"
            );
            history.validate(self, data.recipe_catalog()?, &obj.kind, 0)?;
            self.items.provenance.insert(obj.id, history.clone());
        }
        Ok(batch)
    }

    /// A state of a running tool that play can reach.
    pub(super) fn check_running(
        &self,
        kind: Item,
        installed: bool,
        used: u32,
        charges: Option<u32>,
    ) -> Result<()> {
        let def = self.item_definition(kind).context("running non-item")?;
        if self.in_wave(gates::ITEMS_RUNNING_EFFECTS)
            && !installed
            && (!def.emits.is_empty() || self.lit_canister(kind))
            && def.countdown_interval > 0
        {
            ensure!(used < def.countdown_interval, "invalid emitter countdown");
            return Ok(());
        }
        ensure!(
            self.active_tools_enabled()
                && !installed
                && active::is_tool(def)
                && (self.refused_run(def).is_none() || self.externally_powered(kind))
                && active::left_running(self.map.catalog(), self.item_id(kind))
                && (self.map.catalog().thrown_tool(kind).is_none()
                    || self.in_wave(gates::COMBAT_INCENDIARIES)),
            "this item cannot run"
        );
        let most = if def.turns_per_charge > 0 {
            def.turns_per_charge
        } else if def.power_draw > 0 {
            999_999
        } else {
            0
        };
        ensure!(used <= most, "invalid used part of a charge");
        ensure!(
            def.tool_capacity == 0 || charges.is_some(),
            "a running tool without its charge"
        );
        Ok(())
    }

    fn restore_record(&mut self, rec: &Record, ids: &mut Ids) -> Result<Batch> {
        let batch = self.restore_outer(rec, ids)?;
        // What lies inside the item is in no hand.
        self.items.upright = false;
        self.items.restoring_weapon = false;
        self.restore_contents(rec, batch, 0, ids)?;
        Ok(batch)
    }

    /// The items inside `rec`, which is at `level`. Only the shape is checked,
    /// because BN writes overfull containers, contents in items without a
    /// container slot, buckets, sealed packages and digital media.
    fn restore_contents(
        &mut self,
        rec: &Record,
        parent: Batch,
        level: usize,
        ids: &mut Ids,
    ) -> Result<()> {
        if rec.contents.is_empty() {
            return Ok(());
        }
        ensure!(
            self.in_wave(crate::gates::ITEMS_NESTED_STORAGE_CORE),
            "items inside items need the rules of wave {}",
            crate::gates::ITEMS_NESTED_STORAGE_CORE
        );
        let id = rec.object.id;
        ensure!(
            level + 1 < super::nesting::MAX_LEVEL,
            "items are nested too deep"
        );
        ensure!(
            parent.units() == 1
                && parent.contents.is_none()
                && !self
                    .item_definition(parent.kind)
                    .is_some_and(|d| d.count_by_charges),
            "invalid item with contents"
        );
        for child in &rec.contents {
            let batch = self.restore_outer(child, ids)?;
            let loose = self
                .item_definition(batch.kind)
                .is_some_and(|d| d.liquid && d.count_by_charges);
            ensure!(
                batch.position.is_none() && batch.units() == 1 && !loose,
                "invalid item inside another"
            );
            ensure!(
                child
                    .object
                    .native
                    .as_ref()
                    .map_or(true, |s| s.fuse.is_none()),
                "a lit explosive cannot be inside another item"
            );
            ensure!(
                !self.tool_running(child.object.id),
                "a running tool cannot be inside another item"
            );
            ensure!(
                child.object.robot.is_none() || self.in_wave(crate::gates::ROBOT_CONTAINED_ITEMS),
                "robot item inside container needs wave {}",
                crate::gates::ROBOT_CONTAINED_ITEMS
            );
            // A nested item is not in the pocket.
            self.items
                .quantities
                .get_mut(&batch.kind)
                .expect("restored item")
                .carried -= u32::from(batch.count);
            self.items.nested.insert(id, child.object.id, batch);
            self.restore_contents(child, batch, level + 1, ids)?;
        }
        Ok(())
    }

    fn restore_outer(&mut self, rec: &Record, ids: &mut Ids) -> Result<Batch> {
        let batch = self.restore_object(&rec.object, ids, false)?;
        let id = rec.object.id;
        let data = self.map.catalog();
        // A death can place rounds or a detached, loaded magazine even
        // on a map that has no player shooting or reload actions.
        let salvaged = self.death_effects_enabled();
        // A running tool holds the cell that powers it.
        let parts = rec.object.native.as_ref().map_or(&[][..], |s| &s.toolmods);
        let fitted = self.fitted_kind(batch.kind, parts);
        let takes_cell = fitted.is_some_and(|t| t.capacity == 0 && !t.cells.is_empty());
        let tool = data.definition_for_item(batch.kind).filter(|_| {
            takes_cell
                && rec
                    .object
                    .native
                    .as_ref()
                    .is_some_and(|s| s.running.is_some())
        });
        let draws = tool
            .is_some_and(|d| d.power_draw > 0 || d.turns_per_charge > 0 || d.charges_per_use > 0);
        ensure!(
            !rec.object.native.as_ref().is_some_and(|s| s.loaded_cell)
                || (tool.is_some() && rec.magazine.is_some()),
            "loaded cell without a running tool and its cell"
        );
        ensure!(
            !draws || rec.magazine.is_some(),
            "a running tool without its cell"
        );
        // Fuel in a running tool's magazine is saved as the load.
        let mut load = rec.load.as_ref();
        if let Some(mag) = rec.magazine.as_ref().filter(|_| tool.is_some()) {
            let fuel = fitted.is_some_and(|t| t.fuel);
            ensure!(
                batch.units() == 1 && (fuel || rec.load.is_none()) && rec.loose.is_none(),
                "unexpected ammunition state"
            );
            let cell = self.restore_object(mag, ids, true)?;
            ensure!(
                fitted.is_some_and(|t| t.cells.contains(&mag.kind))
                    && cell.stored_charges.is_some() != fuel,
                "invalid cell of a running tool"
            );
            if let Some((name, rounds)) = load.take() {
                self.restore_fuel(mag.id, cell.kind, name, *rounds)?;
            }
            self.items.ammo.installed.insert(
                id,
                Installed {
                    id: mag.id,
                    batch: cell,
                },
            );
        }
        // A broken tile drops its loose rounds too, such as a few nails.
        let covered = self.in_wave(crate::world::gates::COMBAT_COVER_DAMAGE);
        let rec_magazine = rec.magazine.as_ref().filter(|_| tool.is_none());
        // By-products of construction merge into stacks above the pack size.
        let built = self.settlement_enabled()
            && self.in_wave(crate::world::gates::ITEMS_DECONSTRUCTION_CONDITIONS);
        if rec_magazine.is_some() || load.is_some() {
            let detached = rec_magazine.is_none() && data.magazine_stats(batch.kind).is_some();
            ensure!(
                (self.ranged_enabled() || salvaged && detached) && batch.units() == 1,
                "unexpected ammunition state"
            );
        }
        // Taking a tile apart stacks more than a pack of rounds on one square.
        let taken = self.settlement_enabled() && self.takedowns_open();
        if let Some(rounds) = rec.loose {
            ensure!(
                rounds > 0
                    && batch.units() == 1
                    // A transfer or a haul can merge rounds past one pack.
                    && (((self.ranged_enabled()
                        || salvaged
                        || covered
                        || built
                        || taken
                        || self.in_wave(gates::UI_ADVANCED_INVENTORY)
                        // Fuel that a refuel joined into one stack.
                        || self.in_wave(gates::ITEMS_FURNITURE_TOOLS))
                        && data.ammo_stats(batch.kind).is_some())
                        || (self.needs.is_some()
                            && data
                                .food_stats(batch.kind)
                                .is_some_and(|s| rounds <= s.portions))
                        || (batch.kind != Item::Bandage
                            && data.definition_for_item(batch.kind).is_some_and(|d| {
                                d.count_by_charges
                                    && (rounds <= d.default_charges
                                        || (self.in_wave(gates::W_MAPGEN_RULES)
                                            && super::found::is_charge_stackable(data, batch.kind))
                                        || (self.in_wave(gates::ITEMS_WIELD_STACK)
                                            && (!self.in_wave(gates::ITEMS_WIELD_STACK_CHECK)
                                                || (self.items.restoring_weapon
                                                    && !d.liquid
                                                    && batch.position.is_none()))))
                            })))
                    && rec.magazine.is_none()
                    && rec.load.is_none(),
                "invalid remaining charges"
            );
            self.items.portions.insert(id, rounds);
        }
        if !rec.gun_mods.is_empty() {
            ensure!(
                self.gun_mods_enabled() && batch.units() == 1 && rec.loose.is_none(),
                "unexpected gun modifications"
            );
            let mut mods = Vec::new();
            for part in &rec.gun_mods {
                let batch = self.restore_object(part, ids, true)?;
                ensure!(
                    batch.contents.is_none() && data.gun_mod_stats(batch.kind).is_some(),
                    "invalid installed gun modification"
                );
                mods.push(Installed { id: part.id, batch });
            }
            self.items.ammo.mods.insert(id, mods);
        }
        // A turret holds guns that no hand can fire, as stowed items.
        let turret = self.items.mounted.is_some_and(|m| m.0 == id);
        let configured = if turret {
            self.assembled_on_mount(batch.kind, &self.mod_kinds(id))
        } else {
            self.assembled(batch.kind, &self.mod_kinds(id))
        };
        ensure!(
            rec.gun_mods.is_empty() || configured.is_ok(),
            "incompatible gun modifications"
        );
        let gun = if self.gun_mods_enabled() {
            configured.as_deref().ok()
        } else if turret {
            data.mounted_gun(batch.kind).map(|(_, gun)| gun)
        } else {
            data.gun_stats(batch.kind)
        };
        if let Some(state) = rec.gun_condition {
            ensure!(
                self.gun_reliability_enabled() && batch.units() == 1,
                "unexpected gun condition"
            );
            let gun = gun.context("condition without gun")?;
            state.validate(gun.reliability, self.gun_upkeep())?;
            self.items.ammo.condition.insert(id, state);
        }
        if !rec.aux_loads.is_empty() {
            ensure!(
                self.auxiliary_guns_enabled() && batch.units() == 1,
                "unexpected auxiliary barrel load"
            );
            for (mod_id, ammo_name, rounds) in &rec.aux_loads {
                let (_, aux) = self
                    .auxiliary_spec(id, *mod_id)
                    .context("unknown auxiliary barrel load")?;
                let ammo_kind = data
                    .item_kind(ammo_name)
                    .context("unknown auxiliary ammo")?;
                let ammo_stats = data
                    .ammo_stats(ammo_kind)
                    .context("unknown auxiliary ammo stats")?;
                ensure!(
                    *rounds > 0
                        && *rounds <= aux.clip_size
                        && aux.ammo.is_some()
                        && aux.ammo.as_deref() == Some(ammo_stats.ammo_type.as_str()),
                    "invalid auxiliary barrel load"
                );
                ensure!(
                    self.items
                        .ammo
                        .loads
                        .insert(
                            *mod_id,
                            Load {
                                ammo: ammo_kind,
                                rounds: *rounds,
                            },
                        )
                        .is_none(),
                    "duplicate auxiliary barrel load"
                );
            }
        }
        if let Some(source) = rec.preferred_ammo {
            ensure!(
                self.ranged_enabled()
                    && gun.is_some()
                    && batch.units() == 1
                    && source != id
                    && (1..=self.items.last_id).contains(&source),
                "invalid ammunition preference"
            );
            self.items.ammo.preferred.insert(id, source);
        }
        if let Some(mode) = &rec.fire_mode {
            let aux_ok = self.auxiliary_guns_enabled()
                && super::firing::parse_aux_mode(mode)
                    .is_some_and(|mid| self.auxiliary_spec(id, mid).is_some());
            ensure!(
                batch.units() == 1
                    && mode != "DEFAULT"
                    && (aux_ok
                        || (self.burst_fire_enabled()
                            && gun.is_some_and(|g| g.modes.contains_key(mode)))),
                "invalid saved firing mode"
            );
            self.items.ammo.modes.insert(id, mode.clone());
        }
        let mut holder = id;
        let mut magazine = None;
        if let Some(mag) = rec_magazine {
            let gun = gun.context("magazine without gun")?;
            let inserted = self.restore_object(mag, ids, true)?;
            ensure!(
                gun.accepts_magazine(&mag.kind) && data.magazine_stats(inserted.kind).is_some(),
                "invalid installed magazine"
            );
            holder = mag.id;
            magazine = Some(inserted.kind);
            self.items.ammo.installed.insert(
                id,
                Installed {
                    id: mag.id,
                    batch: inserted,
                },
            );
        }
        if let Some((name, rounds)) = load {
            let ammo = resolve(data, name)?;
            let capacity = if let Some(gun) = gun {
                ensure!(
                    self.accepts_round(gun, magazine, ammo),
                    "incompatible ammunition"
                );
                if let Some(mag) = magazine {
                    data.magazine_stats(mag)
                        .context("invalid magazine")?
                        .capacity
                } else if gun.reload_and_shoot {
                    gun.clip_size.max(gun.ammo_to_fire)
                } else {
                    gun.clip_size
                }
            } else {
                let mag = data
                    .magazine_stats(batch.kind)
                    .context("load without a magazine")?;
                let ammo_stats = data.ammo_stats(ammo).context("invalid ammunition")?;
                ensure!(mag.accepts_ammo(ammo_stats), "incompatible magazine load");
                mag.capacity
            };
            ensure!(
                *rounds > 0 && *rounds <= capacity,
                "invalid loaded round count"
            );
            self.items.ammo.loads.insert(
                holder,
                Load {
                    ammo,
                    rounds: *rounds,
                },
            );
        }
        Ok(batch)
    }

    /// Whether the save could hold this carried item as it is now. A rule that
    /// changes an item asks here instead of repeating the checks above.
    pub(super) fn check_item(&self, id: u64) -> Result<()> {
        let (first, batch) = self.items.batch(id).context("missing item")?;
        let record = self.save_record((first, batch));
        let mut empty = self.clone();
        empty.items = Items {
            native_inventory: self.items.native_inventory,
            exact_wrecks: self.items.exact_wrecks,
            food_clock: self.items.food_clock.as_ref().map(|_| Default::default()),
            workshop: self.items.workshop.clone(),
            last_id: self.items.last_id,
            ..Default::default()
        };
        empty.items.restoring_weapon = self.items.weapon == Some(id);
        empty.restore_record(&record, &mut Ids::default()).map(drop)
    }

    pub(in crate::world) fn restore_ground(
        &mut self,
        records: &[Record],
        map: &Map<'_>,
        ids: &mut Ids,
    ) -> Result<Ground> {
        let mut temp = Items::default();
        for rec in records {
            let position = rec.object.position.context("missing ground position")?;
            ensure!(map.at(position).is_some(), "item outside zone");
            self.items.restoring_weapon = false;
            let batch = self.restore_record(rec, ids)?;
            temp.insert_batch(rec.object.id, batch);
        }
        let ground_id = self.items.next_ground_id();
        temp.batches.stamp(ground_id);
        Ok(Ground {
            batches: temp.batches,
            stacks: temp.ground,
        })
    }

    pub(in crate::world) fn restore_inventory(
        &mut self,
        saved: &Inventory,
        ids: &mut Ids,
    ) -> Result<()> {
        if let Some(job) = &saved.craft {
            ensure!(
                job.batch > 0
                    && !job.recipe.is_empty()
                    && !job.zone.is_empty()
                    && self.valid_craft_work(job)
                    && job
                        .started
                        .checked_add(u64::from(job.worked))
                        .is_some_and(|n| n <= self.elapsed_moves),
                "invalid crafting progress"
            );
        }
        // The item that became the job is gone, but it keeps its number.
        if let Some(id) = saved.craft.as_ref().and_then(|job| job.imported) {
            ensure!(
                self.in_wave(gates::B_CRAFT_IN_PROGRESS_RESUME),
                "invalid crafting progress"
            );
            ids.spent(id, saved.last_id)?;
        }
        self.validate_workshop(saved.workshop.as_ref(), saved.last_id)?;
        self.items = Items {
            native_inventory: self.items.native_inventory,
            profession_tool: self.items.profession_tool,
            exact_wrecks: self.items.exact_wrecks,
            native_tags: std::mem::take(&mut self.items.native_tags),
            analysis_files: self.items.analysis_files.take(),
            food_clock: self.items.food_clock.as_ref().map(|_| Default::default()),
            craft: saved.craft.clone(),
            workshop: saved.workshop.clone(),
            last_id: saved.last_id,
            ..Default::default()
        };
        for (&id, &origin) in &saved.moved_media {
            ensure!(
                self.keeps_records(origin) && origin < id && id <= saved.last_id,
                "invalid moved item records"
            );
            self.carry_records(id, origin);
        }
        for rec in &saved.carried {
            ensure!(
                rec.object.position.is_none(),
                "carried item has a ground position"
            );
            let held = saved.weapon == Some(rec.object.id);
            self.items.upright = held;
            self.items.restoring_weapon = held;
            let batch = self.restore_record(rec, ids)?;
            self.items.insert_batch(rec.object.id, batch);
        }
        for rec in &saved.cargo {
            if self.in_wave(crate::world::gates::VEH_TURRET_MANUAL) {
                self.items.mounted = Some((rec.object.id, Item::Bandage));
            }
            // `check_held_drinks` asks for the hand once the residents are here.
            self.items.upright = true;
            self.items.restoring_weapon = false;
            let b = self.restore_record(rec, ids)?;
            self.items.mounted = None;
            ensure!(
                b.position.is_none() && b.units() == 1,
                "invalid cargo batch"
            );
            self.items
                .quantities
                .get_mut(&b.kind)
                .expect("restored item")
                .carried -= u32::from(b.count);
            self.items.cargo.insert(rec.object.id, b);
        }
        for &id in saved.weapon.iter().chain(&saved.worn) {
            let batch = self
                .items
                .batches
                .get(&id)
                .context("missing equipped item")?;
            ensure!(
                batch.units() == 1 && !self.items.equipped(id),
                "item equipped twice or shared"
            );
            let kind = batch.kind;
            if Some(id) == saved.weapon {
                ensure!(
                    self.implant_weapon().is_none()
                        && (self.can_hold_pickup(id, kind) || self.item_id(kind) == "e_handcuffs"),
                    "invalid wielded weapon"
                );
                self.items.equip_weapon(Some(id));
            } else {
                let stats = self
                    .armor_instance_stats(id)
                    .context("invalid worn armor")?;
                ensure!(
                    self.free_armor_slot_for(id, kind, stats),
                    "overlapping armor"
                );
                self.items.worn = self.wearing(id, stats);
            }
        }
        for &WornSplint { item, limb } in &saved.splints {
            let batch = self
                .items
                .batches
                .get(&item)
                .context("missing worn splint")?;
            ensure!(
                batch.units() == 1 && !self.items.equipped(item),
                "item equipped twice or shared"
            );
            let splint = self.map.catalog().splint(batch.kind).filter(|splint| {
                self.in_wave(crate::gates::SM_TREATMENT)
                    && splint.arm == matches!(limb, BodyPart::ArmL | BodyPart::ArmR)
                    && (splint.arm || matches!(limb, BodyPart::LegL | BodyPart::LegR))
            });
            ensure!(
                splint.is_some() && !self.splinted(limb) && !self.mutation_blocks_gear(batch.kind),
                "invalid worn splint"
            );
            self.items.worn = self.items.worn.splinted_with(item, limb);
        }
        self.restore_layer_order(&saved.layer_order)?;
        if let Some(id) = &saved.attack {
            ensure!(
                self.weapon_attacks().any(|a| a.id == *id),
                "invalid selected weapon attack"
            );
            self.items.attack = Some(id.clone());
        }
        ensure!(
            self.worn_armor_ids().eq(saved.worn.iter().copied())
                && self.shield_side().is_some() == saved.shield_side.is_some(),
            "invalid clothing order or shield side"
        );
        if let Some(side) = saved.shield_side {
            self.set_shield_side(self.shield_instance().context("missing shield")?, side);
        }
        Ok(())
    }
}
