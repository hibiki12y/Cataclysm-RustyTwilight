//! Clothing modification with a tailoring tool (BN `sew_advanced_actor`), the
//! stat changes of the mods (`get_mod_val`), tailoring practice on a garment
//! that needs no work (`repair_item_actor`) and the furniture `sew_advanced`
//! fake-tool lookup (`use_furn_fake_item`).
//! Stored in [`crate::character::NativeItemState::clothing_mods`].

use super::{gear_denial::GearDenial, holsters::SewSpec, World};
use crate::catalog::{ClothingMod, ClothingModType, DamageType};
use crate::crafting::{Component, Requirements};
use crate::world::gates;
use crate::{BodyPart, ItemDefinition, Point};
use anyhow::Result;

/// Aggregated BN `clothing_mod` adjustments for one garment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModDeltas {
    pub acid: f32,
    pub fire: f32,
    pub bash: f32,
    pub cut: f32,
    pub bullet: f32,
    pub encumbrance: f32,
    pub warmth: f32,
    pub storage_ml: f32,
}

/// How an attempt to install a mod ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModOutcome {
    Installed,
    /// Installed, with all of the thread gone.
    InstalledCostly,
    FailedMaterial,
    FailedDamaged,
    Destroyed,
}

/// What one attempt did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModReport {
    pub outcome: ModOutcome,
    pub moves: u32,
    /// Charges of the tool that are gone.
    pub thread: u32,
}

/// What a mod asks of the survivor for one garment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SewOffer {
    pub installed: bool,
    /// The material item and how many of it.
    pub material: String,
    pub count: u16,
    pub thread: u32,
}

/// BN's 30 seconds for one attempt in good light.
const SEW_MOVES: u32 = 3000;

impl World<'_> {
    /// Installed `clothing_mod` definitions on garment `id`.
    /// Empty before `gates::ITEMS_CLOTHING_MODS`.
    pub fn clothing_mods_of(&self, id: u64) -> Vec<&ClothingMod> {
        if !self.in_wave(gates::ITEMS_CLOTHING_MODS) {
            return Vec::new();
        }
        let Some(state) = self.item_state(id) else {
            return Vec::new();
        };
        let data = self.map().catalog();
        state
            .clothing_mods
            .iter()
            .filter_map(|flag| data.clothing_mod(flag))
            .collect()
    }

    /// Total BN `clothing_mod` stat adjustments for garment `id`.
    pub fn clothing_mod_stats(&self, id: u64) -> ModDeltas {
        let mut out = ModDeltas::default();
        if !self.in_wave(gates::ITEMS_CLOTHING_MODS) {
            return out;
        }
        let mods = self.clothing_mods_of(id);
        if mods.is_empty() {
            return out;
        }
        // A resident's clothes lie in the store of held items.
        let Some(item) = self.instance(id).or_else(|| self.cargo_item(id)) else {
            return out;
        };
        let Some(def) = self.item_definition(item.kind) else {
            return out;
        };
        let Some(armor) = self.armor_stats(item.kind) else {
            return out;
        };
        let thickness = f32::from(armor.protection);
        let coverage = f32::from(armor.coverage);
        let volume_ml = def.volume_ml as f32;
        for m in mods {
            out.acid += m.delta(ClothingModType::Acid, thickness, coverage, volume_ml);
            out.fire += m.delta(ClothingModType::Fire, thickness, coverage, volume_ml);
            out.bash += m.delta(ClothingModType::Bash, thickness, coverage, volume_ml);
            out.cut += m.delta(ClothingModType::Cut, thickness, coverage, volume_ml);
            out.bullet += m.delta(ClothingModType::Bullet, thickness, coverage, volume_ml);
            out.encumbrance +=
                m.delta(ClothingModType::Encumbrance, thickness, coverage, volume_ml);
            out.warmth += m.delta(ClothingModType::Warmth, thickness, coverage, volume_ml);
            out.storage_ml += m.delta(ClothingModType::Storage, thickness, coverage, volume_ml);
        }
        out
    }

    /// BN `item::get_warmth`: the warmth of garment `id` with its mods.
    pub(in crate::world) fn garment_warmth(&self, id: u64, def: &ItemDefinition) -> i16 {
        let extra = self.clothing_mod_stats(id).warmth;
        (f32::from(def.warmth) + extra) as i16
    }

    /// What the mods of the bedding on `at` add to BN `floor_item_warmth`.
    pub(in crate::world) fn bedding_mod_warmth(&self, at: Point) -> i64 {
        if !self.in_wave(gates::ITEMS_CLOTHING_MODS) {
            return 0;
        }
        self.instances()
            .filter(|it| it.position == Some(at))
            .filter_map(|it| {
                let def = self.item_definition(it.kind)?;
                let stats = self.armor_stats(it.kind)?;
                let covers = [BodyPart::Torso, BodyPart::LegL, BodyPart::LegR]
                    .into_iter()
                    .any(|part| stats.covers_on(part, None));
                let warmth = |w: i16| 60 * i64::from(w) * def.volume_ml / 2500;
                (covers && def.volume_ml > 250)
                    .then(|| warmth(self.garment_warmth(it.id, def)) - warmth(def.warmth))
            })
            .sum()
    }

    /// BN `item::get_storage`: a mod counts in quarters of a litre.
    pub(in crate::world) fn garment_storage_ml(&self, id: u64, def: &ItemDefinition) -> u64 {
        let extra = (self.clothing_mod_stats(id).storage_ml.round() as i64) * 250;
        def.storage_ml.saturating_add_signed(extra)
    }

    /// The resistance of garment `id` of one kind, with what its mods add to
    /// the `base` of its material. A stab meets 0.8 of the cut resistance.
    pub(in crate::world) fn modded_resistance(
        &self,
        id: u64,
        damage: DamageType,
        base: u16,
    ) -> u16 {
        let mods = self.clothing_mod_stats(id);
        let extra = match damage {
            DamageType::Bash => mods.bash,
            DamageType::Cut => mods.cut,
            DamageType::Stab => 0.8 * mods.cut,
            DamageType::Bullet => mods.bullet,
            DamageType::Acid => mods.acid,
            DamageType::Heat => mods.fire,
            _ => 0.,
        };
        base.saturating_add(extra.round().max(0.) as u16)
    }

    /// The tailoring data of the carried tool `id`.
    pub fn sewing_spec(&self, id: u64) -> Option<SewSpec> {
        if !self.in_wave(gates::ITEMS_CLOTHING_MODS) {
            return None;
        }
        let kind = self.instance(id).filter(|it| it.position.is_none())?.kind;
        let specs = self.holster_specs()?;
        specs.sewing.get(self.item_id(kind)).cloned()
    }

    /// What BN asks before the list of clothes opens.
    pub fn sewing_ready(&self, tool: u64) -> Result<SewSpec, GearDenial> {
        if !self.in_wave(gates::ITEMS_CLOTHING_MODS) {
            return Err(GearDenial::Closed);
        }
        if self.hp == 0 {
            return Err(GearDenial::Dead);
        }
        let spec = self.sewing_spec(tool).ok_or(GearDenial::NotSewingTool)?;
        if self.is_riding() {
            return Err(GearDenial::Mounted);
        }
        let deep = self
            .map
            .at(self.player)
            .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"));
        if deep && self.boarded_vehicle().is_none() {
            return Err(GearDenial::Underwater);
        }
        if !self.can_see_fine_details() {
            return Err(GearDenial::TooDark);
        }
        Ok(spec)
    }

    /// BN's filter: carried armor, no gun, made of a material of the tool.
    fn sews(&self, spec: &SewSpec, tool: u64, garment: u64) -> bool {
        tool != garment
            && self.instance(garment).is_some_and(|it| {
                it.position.is_none()
                    && self.item_definition(it.kind).is_some_and(|def| {
                        matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR")
                            && def.materials.iter().any(|m| spec.materials.contains(m))
                    })
            })
    }

    /// The carried clothes that `tool` can change.
    pub fn sewing_garments(&self, tool: u64) -> Vec<u64> {
        let Some(spec) = self.sewing_spec(tool) else {
            return Vec::new();
        };
        self.instances()
            .map(|it| it.id)
            .filter(|&id| self.sews(&spec, tool, id))
            .collect()
    }

    /// The charges that the tool holds.
    pub fn sewing_thread(&self, tool: u64) -> u32 {
        self.tool_charges(tool)
            .or_else(|| self.battery(tool).map(|cell| cell.charges))
            .unwrap_or(0)
    }

    /// One row of BN's menu: what installing or destroying `mod_id` on
    /// `garment` asks, or why it cannot be done.
    pub fn sewing_offer(
        &self,
        tool: u64,
        garment: u64,
        mod_id: &str,
    ) -> Result<SewOffer, GearDenial> {
        let spec = self.sewing_ready(tool)?;
        if !spec.mods.iter().any(|m| m == mod_id) {
            return Err(GearDenial::Incompatible);
        }
        if !self.sews(&spec, tool, garment) {
            return Err(GearDenial::NotGarment);
        }
        let data = self.map.catalog();
        let cm = data.clothing_mod(mod_id).ok_or(GearDenial::Incompatible)?;
        let item = self.instance(garment).ok_or(GearDenial::Gone)?;
        let def = self.item_definition(item.kind).ok_or(GearDenial::Gone)?;
        let volume = self.dimensions(item).1;
        let count = u16::try_from(volume / 750 + 1).unwrap_or(u16::MAX);
        let thread = u32::try_from(volume / 125 + 10).unwrap_or(u32::MAX);
        let mut material = cm.item.clone();
        if cm.use_base_material {
            let recipes = data.recipe_catalog().map_err(|_| GearDenial::Closed)?;
            let own = def
                .materials
                .iter()
                .filter(|m| spec.materials.contains(*m))
                .find_map(|m| recipes.repair_part(m));
            if let Some(own) = own {
                material = own.to_owned();
            }
        }
        let has = |flag: &str| {
            self.item_state(garment)
                .is_some_and(|s| s.clothing_mods.contains(flag))
        };
        let installed = has(&cm.flag);
        let offer = SewOffer {
            installed,
            material,
            count,
            thread,
        };
        if installed {
            return Ok(offer);
        }
        if cm.restricted && !self.accepts_mod(def, cm) {
            return Err(GearDenial::Incompatible);
        }
        let resizes = |flag: &str| matches!(flag, "resized_large" | "resized_small");
        if resizes(&cm.flag) && (has("resized_large") || has("resized_small")) {
            return Err(GearDenial::AlreadyResized);
        }
        if self.sewing_thread(tool) < thread {
            return Err(GearDenial::Thread { need: thread });
        }
        if self
            .sewing_material(&offer.material, count, garment)
            .is_none()
        {
            return Err(GearDenial::Material {
                item: offer.material,
                need: count,
            });
        }
        Ok(offer)
    }

    /// BN `valid_mods` of the armor, with the resizing that its cut allows.
    fn accepts_mod(&self, def: &ItemDefinition, cm: &ClothingMod) -> bool {
        let listed = self.holster_specs().is_some_and(|specs| {
            specs
                .valid_mods
                .get(&def.id)
                .is_some_and(|mods| mods.contains(&cm.flag) || mods.contains(&cm.id))
        });
        let has = |flag| def.flags.contains(flag);
        listed
            || cm.flag == "resized_large" && has("VARSIZE") && !has("OVERSIZE")
            || cm.flag == "resized_small" && !has("UNDERSIZE") && has("OVERSIZE")
    }

    /// The material that an attempt would take, from the bag or close by.
    fn sewing_material(
        &self,
        item: &str,
        count: u16,
        garment: u64,
    ) -> Option<crate::crafting::Consumption> {
        let recipes = self.map.catalog().recipe_catalog().ok()?;
        let needs = Requirements {
            components: vec![vec![Component {
                id: item.to_owned(),
                count: i32::from(count),
                recoverable: false,
            }]],
            ..Default::default()
        };
        let usage = self.check_requirements(recipes, &needs, 1).ok()?;
        (!usage.components.iter().any(|c| c.id == garment)).then_some(usage)
    }

    fn drain_thread(&mut self, tool: u64, charges: u32) {
        let left = self.sewing_thread(tool).saturating_sub(charges);
        self.items.isolate(tool).stored_charges = Some(left);
    }

    /// BN `sew_advanced_actor::use` for a mod that the garment does not have:
    /// thirty seconds, practice, and dice against damage and waste.
    pub fn install_clothing_mod(
        &mut self,
        tool: u64,
        garment: u64,
        mod_id: &str,
    ) -> Result<ModReport> {
        let offer = self.sewing_offer(tool, garment, mod_id)?;
        if offer.installed {
            return Err(GearDenial::AlreadyInstalled.into());
        }
        let spec = self.sewing_ready(tool)?;
        let flag = self
            .map
            .catalog()
            .clothing_mod(mod_id)
            .ok_or(GearDenial::Incompatible)?
            .flag
            .clone();
        let moves = (SEW_MOVES as f32 * self.fine_vision()) as u32;
        let others = self.clothing_mods_of(garment).len() as i64;
        let mut usage = self
            .sewing_material(&offer.material, offer.count, garment)
            .ok_or(GearDenial::Gone)?;
        // The thread is paid for by the outcome alone.
        usage.tools.clear();
        let mut next = self.clone();
        let practice = u32::from(offer.count) * 3 + 3;
        next.practice(&spec.skill, practice, 10);
        let skill = u64::from(next.skill(&spec.skill));
        let dexterity = next.spell_survivor().map_or(8, |s| u64::from(s.dexterity));
        let perception = u64::from(next.perception());
        let mut roll: i64 = 0;
        for _ in 0..3 {
            roll += 1 + next.wear_rolls.below(2 + skill) as i64;
        }
        roll += next.wear_rolls.below(dexterity / 2 + 1) as i64;
        roll += next.wear_rolls.below(perception / 2 + 1) as i64;
        roll -= others * 10;
        let (outcome, thread) = match roll {
            i64::MIN..=8 => {
                let destroyed = next.sewing_damage(garment)?;
                let outcome = if destroyed {
                    ModOutcome::Destroyed
                } else {
                    ModOutcome::FailedDamaged
                };
                (outcome, offer.thread / 2)
            }
            9..=10 => (ModOutcome::FailedMaterial, offer.thread),
            11..=14 => (ModOutcome::InstalledCostly, offer.thread),
            _ => (ModOutcome::Installed, offer.thread / 2),
        };
        let installed = matches!(outcome, ModOutcome::Installed | ModOutcome::InstalledCostly);
        if installed {
            next.update_item_state(garment, |state| {
                state.clothing_mods.insert(flag);
            })?;
        }
        next.drain_thread(tool, thread);
        if installed || outcome == ModOutcome::FailedMaterial {
            next.apply_consumption(&usage);
        }
        next.invalidate_visibility();
        let cost = next.elapsed_cost(moves);
        next.work(cost)?;
        *self = next;
        Ok(ModReport {
            outcome,
            moves,
            thread,
        })
    }

    /// BN `item::inc_damage` on the garment. True if that destroyed it.
    /// One level of damage, or the end of an item past its last one.
    pub(in crate::world) fn sewing_damage(&mut self, id: u64) -> Result<bool> {
        let kind = self.instance(id).ok_or(GearDenial::Gone)?.kind;
        let before = self.item_damage(id);
        if self.garment_reinforced(id) {
            self.absorb_reinforcement(id, 1);
            return Ok(false);
        }
        let limit = self.repair_limit(kind);
        if before < limit {
            let after = before.saturating_add(self.wear_step(kind)).min(limit);
            self.set_wear_units(id, after);
            #[cfg(feature = "lua")]
            self.lua_durability(id, kind, before, after);
            return Ok(false);
        }
        if self.items.weapon == Some(id) {
            self.items.equip_weapon(None);
        }
        self.items.worn.remove(id);
        self.items.isolate(id);
        self.spill_at_item(id);
        self.release_toolmods(id, true, self.player)?;
        self.items.consume_one(id);
        Ok(true)
    }

    /// Destroy an installed mod through the tool, as BN does: it is free and
    /// gives nothing back.
    pub fn remove_clothing_mod(&mut self, tool: u64, garment: u64, mod_id: &str) -> Result<()> {
        if !self.sewing_offer(tool, garment, mod_id)?.installed {
            return Err(GearDenial::NotInstalled.into());
        }
        let flag = self
            .map
            .catalog()
            .clothing_mod(mod_id)
            .ok_or(GearDenial::Incompatible)?
            .flag
            .clone();
        let resized = matches!(flag.as_str(), "resized_large" | "resized_small");
        self.update_item_state(garment, |state| {
            state.clothing_mods.remove(&flag);
        })?;
        // A garment from a BN save keeps the size beside the flag.
        if resized {
            if let Some(alterations) = self.items.alterations.get_mut(&garment) {
                alterations.size = None;
                if *alterations == Default::default() {
                    self.items.alterations.remove(&garment);
                }
            }
        }
        self.invalidate_visibility();
        Ok(())
    }

    /// Whether BN would offer practice on `garment` in place of a repair:
    /// nothing is left to mend, fit or reinforce.
    pub fn sewing_practice_offered(&self, garment: u64) -> bool {
        self.in_wave(gates::ITEMS_CLOTHING_MODS)
            && self.armor_damage(garment) == Some(0)
            && self.next_adjustment(garment).is_none()
    }

    /// BN `repair_item_actor` with `RT_PRACTICE`: one attempt with a repair
    /// tool and a spare of the material, which stays. The tool loses its
    /// charges, and a bad roll damages the garment. Returns the moves.
    pub fn practice_sewing(&mut self, garment: u64) -> Result<u32> {
        if !self.in_wave(gates::ITEMS_CLOTHING_MODS) {
            return Err(GearDenial::Closed.into());
        }
        if self.hp == 0 {
            return Err(GearDenial::Dead.into());
        }
        if !self.can_see_fine_details() {
            return Err(GearDenial::TooDark.into());
        }
        let item = self.instance(garment).ok_or(GearDenial::Gone)?;
        if item.position.is_some() {
            return Err(GearDenial::NotCarried.into());
        }
        if !self.sewing_practice_offered(garment) {
            return Err(GearDenial::NeedsWork.into());
        }
        let data = self.map.catalog();
        let def = data
            .definition_for_item(item.kind)
            .ok_or(GearDenial::NotGarment)?;
        let recipes = data.recipe_catalog()?;
        let found = recipes
            .repairs(def, true)
            .into_iter()
            .filter(|choice| choice.actor.skill == "tailor")
            .find_map(|choice| {
                let usage = self.check_requirements(recipes, &choice.needs, 1).ok()?;
                let spent = usage.components.iter().any(|c| c.id == garment);
                (!spent).then_some((choice.actor, usage))
            });
        let Some((actor, mut usage)) = found else {
            return Err(GearDenial::NotSewingTool.into());
        };
        let skill = self.skill("tailor");
        if skill >= actor.trains_to {
            return Err(GearDenial::NothingToLearn.into());
        }
        let (difficulty, _) = self.repair_difficulty(recipes, &def.id, &Default::default());
        let quality = f32::from(actor.quality) / 10.;
        let dexterity = self.spell_survivor().map_or(8, |s| s.dexterity);
        // RT_PRACTICE is as hard as the recipe twice.
        let damage = (2. * f32::from(difficulty)
            - f32::from(skill) * (1. + quality)
            - f32::from(dexterity) / 5.)
            / 100.;
        let (moves, trains_to) = (actor.moves, actor.trains_to);
        usage.components.clear();
        let mut next = self.clone();
        next.apply_consumption(&usage);
        next.practice(
            "tailor",
            u32::from(difficulty.max(1)),
            trains_to.saturating_sub(1),
        );
        if (next.wear_rolls.uniform() as f32) > 1. - damage.clamp(0., 1.) {
            next.sewing_damage(garment)?;
        }
        next.invalidate_visibility();
        let cost = next.elapsed_cost(moves);
        next.work(cost)?;
        *self = next;
        Ok(moves)
    }

    /// Whether a furniture tile at or adjacent to `at` supplies a `sew_advanced`
    /// fake tool (`use_furn_fake_item`, e.g. a sewing machine furniture).
    pub fn furn_sew_advanced_available(&self, at: Point) -> bool {
        if !self.in_wave(gates::ITEMS_CLOTHING_MODS) {
            return false;
        }
        let tools = self.map().catalog().furniture_tools();
        crate::Direction::ALL
            .into_iter()
            .filter_map(|d| at.neighbor(d))
            .chain(std::iter::once(at))
            .any(|p| {
                self.map().at(p).and_then(|c| c.furniture).is_some_and(|f| {
                    tools.of(&f.id).any(|tool_id| {
                        self.map()
                            .catalog()
                            .item_definition(tool_id)
                            .is_some_and(|d| {
                                d.use_actions.contains("sew_advanced")
                                    || d.uses.values().any(|u| u.action == "sew_advanced")
                            })
                    })
                })
            })
    }
}

#[cfg(test)]
#[path = "clothing_mods_tests.rs"]
mod tests;
