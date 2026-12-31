//! BN map::water_from samples once per draw. Never roll when inspecting
//! the source, selecting a bottle or reserving a recipe ingredient.
use super::World;
use crate::{random::Random, CombatCondition, Point, MOVES_PER_TURN};
use anyhow::{Context, Result};
use serde::Serialize;

/// Validate original bottles, tank contents and checkpoint records against
/// the same bounds as the corresponding water sources.
pub(in crate::world) fn max_water_poison(name: &str) -> u8 {
    match name {
        "water" => 4,
        "water_sewage" => 7,
        // BN `produce_sap`: one fill in ten.
        "maple_sap" => 1,
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct WaterPurification {
    pub tool: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery: Option<u64>,
    pub charges: u16,
    pub moves: u32,
}

impl World<'_> {
    /// Compare the physical liquid stacks even if the survivor performed
    /// a zero-cost drop between importing the world and saving it.
    pub(in crate::world) fn contaminated_vessels(
        &self,
    ) -> std::collections::BTreeMap<u64, super::LiquidStack> {
        self.items
            .batches
            .iter()
            .chain(&self.items.cargo)
            .map(|(&id, b)| (id, b))
            .chain(self.items.nested.batches())
            .chain(
                self.zones
                    .parked
                    .values()
                    .flat_map(|zone| &zone.ground.batches)
                    .map(|(&id, b)| (id, b)),
            )
            .filter_map(|(id, b)| {
                let tainted = |s: &super::LiquidStack| s.poison > 0 || !s.marks.is_none();
                Some((id, b.contents.filter(tainted)?))
            })
            .collect()
    }

    pub fn water_sources_enabled(&self) -> bool {
        self.settlement
            .as_ref()
            .is_some_and(|s| s.water_rolls.is_some())
    }

    /// Denominator of the terrain's one-in-N poison roll. A furniture
    /// source supplies the same raw water item without a poison roll.
    pub fn water_poison_chance(&self, p: Point) -> Option<u8> {
        if !self.water_sources_enabled() {
            return None;
        }
        match self.item_id(self.source_liquid(p)?) {
            "water_sewage" if self.map.at(p)?.terrain.id == "t_sewage" => Some(1),
            "water" => {
                let terrain = self.map.at(p)?.terrain;
                if terrain.site.liquid_source.as_deref() != Some("water") {
                    return None;
                }
                Some(
                    match (
                        terrain.flags.contains("DEEP_WATER"),
                        terrain.flags.contains("CURRENT"),
                    ) {
                        (true, true) => 20,
                        (true, false) => 4,
                        (false, true) => 10,
                        (false, false) => 3,
                    },
                )
            }
            _ => None,
        }
    }

    fn water_rolls(&mut self) -> &mut Random {
        self.settlement
            .as_mut()
            .and_then(|s| s.water_rolls.as_mut())
            .expect("water sources")
    }

    pub(in crate::world) fn draw_water_poison(&mut self, p: Point) -> u8 {
        match self.water_poison_chance(p) {
            None => 0,
            Some(1) => 1 + self.water_rolls().below(7) as u8,
            Some(n) if self.water_rolls().below(u64::from(n)) == 0 => {
                1 + self.water_rolls().below(4) as u8
            }
            Some(_) => 0,
        }
    }

    /// BN weather.cpp only tests the first ordinary rain in an empty
    /// container. The separate rain stream controls the collected volume.
    pub(in crate::world) fn check_funnel_water(&mut self, vessel: u64) {
        self.check_funnel_water_with(vessel, None);
    }

    pub(in crate::world) fn check_funnel_water_with(
        &mut self,
        vessel: u64,
        rng: Option<&mut crate::random::Random>,
    ) {
        if !self.water_sources_enabled() {
            return;
        }
        let roll = match rng {
            Some(r) => r.below(10),
            None => self.water_rolls().below(10),
        };
        if roll == 0 {
            self.mix_water_poison(vessel, 1);
        }
    }

    /// Keep the greater strength for a homogeneous CRT stack. Topping up
    /// or pouring into a clean portion must not disinfect the other water.
    pub(in crate::world) fn mix_water_poison(&mut self, vessel: u64, poison: u8) {
        if poison > 0 {
            let stack = self
                .items
                .isolate(vessel)
                .contents
                .as_mut()
                .expect("filled");
            stack.poison = stack.poison.max(poison);
        }
    }

    /// consumption.cpp applies one half-hour of food poisoning per level.
    /// A second roll can also cause acute poison for one minute per level.
    pub(in crate::world) fn consume_water_poison(&mut self, poison: u8) {
        if self.mutations().any(|m| m.food_poison_immune)
            || self.installed_bionics().any(|(b, _)| b.food_poison_immune)
        {
            return;
        }
        let needs = self.needs.as_mut().expect("consumed food");
        needs.sickness_seconds = (needs.sickness_seconds + u32::from(poison) * 1800).min(86400);
        if poison >= 2 + self.water_rolls().below(3) as u8 && self.combat_effects_enabled() {
            self.inflict(
                CombatCondition::Poisoned,
                self.elapsed_moves,
                u16::from(poison) * 60,
            );
        }
    }

    /// Like iuse::water_purifier, convert the whole vessel for at least
    /// one charge, using integer division even for partly filled vessels.
    pub fn water_purification(&self, vessel: u64) -> Option<WaterPurification> {
        if !self.water_sources_enabled() || self.hp == 0 {
            return None;
        }
        let stack = self.contents(vessel)?;
        let host = self.instance(vessel)?;
        let clean = self.map.catalog().item_definition("water_clean")?;
        if self.item_id(stack.kind) != "water"
            || host.position.is_some_and(|p| !self.can_access_items(p))
            || !clean.liquid
            || !clean.count_by_charges
            || !self.item_definition(host.kind)?.container.is_some_and(|s| {
                (s.seals || self.in_wave(crate::gates::ITEMS_FILL_BUCKETS))
                    && s.watertight
                    && clean.volume_for(stack.charges) <= s.capacity_ml
            })
        {
            return None;
        }
        let charges = (stack.charges / 8).max(1);
        let n = u32::from(charges);
        self.instances().find_map(|it| {
            let def = self.item_definition(it.kind)?;
            if it.id == vessel
                || it.equipped
                || it.position.is_some_and(|p| !self.can_access_items(p))
                || !def.use_actions.contains("WATER_PURIFIER")
                || self.conjured_seconds(it.id).is_some()
            {
                return None;
            }
            let battery = if def.count_by_charges {
                (self.pack_charges(it.id)? >= charges).then_some(None)?
            } else if self.tool_capacity(it.id) > 0 {
                (self.tool_charges(it.id)? >= n).then_some(None)?
            } else {
                Some(self.cell_for(it.id, n)?)
            };
            Some(WaterPurification {
                tool: it.id,
                battery,
                charges,
                moves: self.elapsed_cost(2 * MOVES_PER_TURN),
            })
        })
    }

    pub fn purify_water(&mut self, vessel: u64) -> Result<WaterPurification> {
        let plan = self
            .water_purification(vessel)
            .context("no accessible raw water or charged purifier")?;
        let clean = self
            .map
            .catalog()
            .item_kind("water_clean")
            .context("missing clean water")?;
        let mut next = self.clone();
        let n = u32::from(plan.charges);
        if let Some(cell) = plan.battery {
            anyhow::ensure!(next.draw_cell(cell, n), "empty purifier battery");
        } else if next.pack_charges(plan.tool).is_some() {
            next.consume_material(plan.tool, plan.charges);
        } else {
            next.spend_tool_charges(plan.tool, n);
        }
        let batch = next.items.isolate(vessel);
        // A mod can make raw water perishable and clean water shelf-stable.
        // Only perishable food may store prior rot or a cooling adjustment.
        if !self
            .map
            .catalog()
            .food_stats(clean)
            .is_some_and(|s| s.spoils_seconds > 0)
        {
            batch.born_at = batch.born_at.max(0);
            batch.rot_delta = 0;
        }
        let drink = batch.contents.as_mut().expect("checked water");
        drink.kind = clean;
        drink.poison = 0;
        next.validate_liquid_load(self.load())?;
        next.work(plan.moves)?;
        *self = next;
        Ok(plan)
    }
}
