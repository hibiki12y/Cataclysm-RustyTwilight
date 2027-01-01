//! Spells cast from tools, scrolls and bottled liquids.

use super::{Point, SpellReport, World};
use crate::{gates, world::injuries::remedies::LIQUID_SLOT, UseDenial, UseRule};
use anyhow::{ensure, Context, Result};

#[cfg(test)]
mod tests;

pub(super) struct ItemCast {
    pub(super) no_fail: bool,
    pub(super) pay_energy: bool,
    cost: Cost,
}

enum Cost {
    None,
    Dose(u64),
    Portion(u64),
    Charge(u64, u32),
}

impl ItemCast {
    pub(super) fn consume(&self, world: &mut World) -> Result<()> {
        match self.cost {
            Cost::None => {}
            Cost::Dose(item) => world.consume_material(item, 1),
            Cost::Portion(item) => world.remove_liquid_portions(item, 1),
            Cost::Charge(item, amount) => {
                let (holder, _) = world.power(item).context("missing item charges")?;
                ensure!(world.drain(holder, amount), "failed to spend item charges");
            }
        }
        Ok(())
    }
}

impl World<'_> {
    pub(super) fn standalone_item_spells(&self) -> bool {
        self.in_wave(gates::ITEMS_SPELL_TARGETS) && self.map.catalog().standalone_item_spells()
    }

    /// Whether a `cast_spell` item action requires picking a target square.
    pub fn cast_spell_needs_target(&self, item: u64, slot: usize) -> bool {
        let Some((_, action)) = self.use_action(item, slot) else {
            return false;
        };
        let UseRule::CastSpell(spec) = &action.rule else {
            return false;
        };
        let Some(spell) = self.spell(&spec.spell_id) else {
            return false;
        };
        let level = spec.level.clamp(0, i32::from(spell.level_cap)) as u8;
        if self.in_wave(gates::ITEMS_SPELL_TARGETS) {
            // BN activity_handlers::spellcasting_finish, including blasts
            // that can hit the caster as well as a distant tile.
            spell.range(level) > 0
                && !spell.targets.contains("none")
                && !spell.flags.contains("RANDOM_TARGET")
        } else {
            !spell.targets.contains("self")
                && !(spell.range(level) == 0
                    && (spell.targets.contains("none") || spell.targets.contains("ground")))
        }
    }

    /// BN's local gateway is a pseudo-item. It opens the nearby gate's
    /// destination list without granting the survivor player magic.
    pub fn item_uses_translocator(&self, item: u64, slot: usize) -> bool {
        self.in_wave(gates::ITEMS_SPELL_TARGETS)
            && self.use_action(item, slot).is_some_and(|(kind, action)| {
                self.item_id(kind) == "translocation_caster"
                    && matches!(&action.rule, UseRule::CastSpell(spec)
                        if self.spell(&spec.spell_id).is_some_and(|spell| spell.rite == Some(crate::Rite::Translocate)))
            })
    }

    /// Reason a `cast_spell` item action cannot currently be used, if any.
    pub fn cast_spell_item_denial(&self, item: u64, slot: usize) -> Option<crate::UseDenial> {
        if self.item_uses_translocator(item, slot) {
            return (!self
                .nearby_squares(self.player, 1)
                .any(|p| self.has_translocator_at(p)))
            .then_some(UseDenial::Incompatible);
        }
        if !self.in_wave(gates::ITEMS_CAST_SPELL) || self.magic.is_none() {
            return Some(UseDenial::Incompatible);
        }
        let (kind, action) = self.use_action(item, slot)?;
        let UseRule::CastSpell(spec) = &action.rule else {
            return Some(UseDenial::Incompatible);
        };
        if !self
            .spell(&spec.spell_id)
            .is_some_and(crate::Spell::supported)
        {
            return Some(UseDenial::Incompatible);
        }
        if spec.need_worn && !self.worn_armor_ids().any(|id| id == item) {
            return Some(UseDenial::NotWorn);
        }
        if spec.need_wielding && self.weapon_instance() != Some(item) {
            return Some(UseDenial::NotWielded);
        }
        let def = self.item_definition(kind)?;
        if slot >= LIQUID_SLOT {
            if self.contents(item).map_or(true, |c| c.charges == 0) {
                return Some(UseDenial::Empty);
            }
        } else if def.kind == "COMESTIBLE" {
            if self.instance(item).map_or(true, |i| i.count == 0) {
                return Some(UseDenial::Empty);
            }
        } else if def.charges_per_use > 0
            && !(self.in_wave(gates::ITEMS_SPELL_TARGETS)
                && def.flags.contains("USE_PLAYER_ENERGY"))
            && self
                .power(item)
                .map_or(true, |(_, held)| held < def.charges_per_use)
        {
            return Some(UseDenial::NeedsCharges(def.charges_per_use));
        }
        None
    }

    /// Cast a spell stored on an item (`use_action: "cast_spell"`, BN
    /// `cast_spell_actor::use`, `src/iuse_actor.cpp:2913-2954`, `#502`).
    pub fn cast_spell_from_item(
        &mut self,
        item: u64,
        slot: usize,
        target: Point,
    ) -> Result<SpellReport> {
        ensure!(
            self.in_wave(gates::ITEMS_CAST_SPELL),
            "item spell casting disabled"
        );
        let inst = self.instance(item).context("no such item")?;
        ensure!(inst.position.is_none(), "item is not carried");
        let (kind, action) = self.use_action(item, slot).context("no such action")?;
        let UseRule::CastSpell(spec) = &action.rule else {
            anyhow::bail!("item does not cast a spell");
        };
        if let Some(denial) = self.cast_spell_item_denial(item, slot) {
            anyhow::bail!("the item cannot be used now: {denial:?}");
        }
        let def = self.item_definition(kind).context("unknown item")?;
        let pay_energy = def.flags.contains("USE_PLAYER_ENERGY")
            || !self.in_wave(gates::ITEMS_SPELL_TARGETS)
                && self
                    .item_definition(inst.kind)
                    .is_some_and(|d| d.flags.contains("USE_PLAYER_ENERGY"));
        let spell = self.spell(&spec.spell_id).context("unknown spell")?;
        let level = spec.level.clamp(0, i32::from(spell.level_cap)) as u8;
        let cast = self.preview_spell_inner(&spec.spell_id, level, target, pay_energy, false)?;
        let cost = if self.in_wave(gates::ITEMS_SPELL_TARGETS) && pay_energy {
            Cost::None
        } else if slot >= LIQUID_SLOT {
            Cost::Portion(item)
        } else if def.kind == "COMESTIBLE" {
            Cost::Dose(item)
        } else if def.charges_per_use > 0 {
            Cost::Charge(item, def.charges_per_use)
        } else {
            Cost::None
        };
        self.finish_cast(
            spell,
            cast,
            Some(ItemCast {
                no_fail: spec.no_fail,
                pay_energy,
                cost,
            }),
        )
    }
}
