//! Flaming weapon ignition, extinguishing, ticking and melee heat rules,
//! matching BN `fireweapon_off_actor`, `fireweapon_on_actor` and `flag_FLAMING`.

use super::{
    active::ToolStop,
    uses::{UseDenial, UseReport, Used},
    World,
};
use crate::{
    catalog::{FireweaponOff, FireweaponOn},
    random::Random,
    world::gates,
    ItemDefinition, Point, UseRule, MOVES_PER_TURN,
};

const SECOND: u64 = MOVES_PER_TURN as u64;
const IGNITE: u64 = 0x6669_7265_7765_6170;
const AUTO_OUT: u64 = 0x6175_746f_5f6f_7574;
const FIRE_NOISE: u64 = 0x6669_7265_6e6f_6973;

/// The `fireweapon_on` rule on `def`, if it has one.
pub(in crate::world) fn fireweapon_on_rule(def: &ItemDefinition) -> Option<&FireweaponOn> {
    def.uses.values().find_map(|a| match &a.rule {
        UseRule::FireweaponOn(rule) => Some(rule),
        _ => None,
    })
}

/// Whether `def` has a `fireweapon_on` action (extinguished underwater even
/// without `WATER_EXTINGUISH`).
pub(in crate::world) fn has_fireweapon_on(def: &ItemDefinition) -> bool {
    fireweapon_on_rule(def).is_some()
}

/// The `auto_extinguish_chance` of `def`'s `fireweapon_on` rule, or 0.
pub(in crate::world) fn fireweapon_auto_chance(def: &ItemDefinition) -> u32 {
    fireweapon_on_rule(def).map_or(0, |r| r.auto_extinguish_chance)
}

impl<'a> World<'a> {
    pub(in crate::world) fn flaming_weapons_enabled(&self) -> bool {
        self.in_wave(gates::COMBAT_FLAMING_WEAPONS)
    }

    /// BN `fireweapon_off_actor::can_use` and `use`: requires fuel and dry
    /// surroundings, spends `moves` and `charges_per_use` even on failure, and
    /// converts + activates on `rng(0, 10) - damage_level(4) > success_chance`.
    pub(in crate::world::items) fn fireweapon_off(
        &self,
        id: u64,
        rule: &FireweaponOff,
    ) -> Option<Result<Used<'a>, UseDenial>> {
        if !self.flaming_weapons_enabled() {
            return None;
        }
        let from = self.items.batch(id)?.1.kind;
        let def = self.item_definition(from)?;
        let to = self.map.catalog().item_kind(&rule.target_id)?;
        let power = self.power(id);
        let level = power.map_or(0, |(_, level)| level);
        let cost = def.charges_per_use;
        if level == 0 {
            return Some(Err(UseDenial::Empty));
        }
        if level < cost {
            return Some(Err(UseDenial::NeedsCharges(cost)));
        }
        if self.oxygen().is_some() {
            return Some(Err(UseDenial::Underwater));
        }
        if self.conjured_seconds(id).is_some() {
            return Some(Err(UseDenial::Conjured));
        }
        let mut next = self.clone();
        if cost > 0 {
            let holder = match power {
                Some((holder, _)) => holder,
                None => return Some(Err(UseDenial::Empty)),
            };
            if !next.drain(holder, cost) {
                return Some(Err(UseDenial::Empty));
            }
        }
        let damage = self.items.batch(id)?.1.damage;
        let limit = self.damage_limit(from);
        let damage_level = i32::from(crate::catalog::damage_level(damage, limit));
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let roll = Random(seed ^ id.rotate_left(32) ^ IGNITE ^ self.elapsed_moves).below(11) as i32;
        if roll - damage_level <= rule.success_chance {
            return Some(Ok(Used {
                world: next,
                report: UseReport {
                    before: from,
                    after: from,
                    moves: rule.moves,
                    care: None,
                },
            }));
        }
        if rule.noise > 0 {
            let volume = rule.noise.min(u8::MAX as u32) as u8;
            next.noise(next.player, volume, next.elapsed_moves);
        }
        let worn = next.worn_armor_ids().any(|it| it == id);
        let wielded = next.weapon_instance() == Some(id);
        next.retype(id, to);
        if next
            .switch_tool(id, true, power.map(|(h, _)| h), None)
            .is_none()
        {
            return Some(Err(UseDenial::Empty));
        }
        if worn && next.dress_again().is_none() {
            return Some(Err(UseDenial::Equipped));
        }
        if wielded && next.weapon_stats(to).is_none() {
            return Some(Err(UseDenial::Equipped));
        }
        if next.check_item(id).is_err() {
            return Some(Err(UseDenial::KeepsState));
        }
        Some(Ok(Used {
            world: next,
            report: UseReport {
                before: from,
                after: to,
                moves: rule.moves,
                care: None,
            },
        }))
    }

    /// BN `fireweapon_on_actor::use` with `t == false`: manually shut off the
    /// flame and revert to the off item type.
    pub(in crate::world::items) fn fireweapon_on(
        &self,
        id: u64,
        _rule: &FireweaponOn,
    ) -> Option<Result<Used<'a>, UseDenial>> {
        if !self.flaming_weapons_enabled() {
            return None;
        }
        let from = self.items.batch(id)?.1.kind;
        let def = self.item_definition(from)?;
        let to = def
            .revert_to
            .as_deref()
            .and_then(|target| self.map.catalog().item_kind(target))?;
        let mut next = self.clone();
        next.set_running(id, None);
        next.eject_tool_cell(id);
        next.retype(id, to);
        if next.check_item(id).is_err() {
            return Some(Err(UseDenial::KeepsState));
        }
        Some(Ok(Used {
            world: next,
            report: UseReport {
                before: from,
                after: to,
                moves: 0,
                care: None,
            },
        }))
    }

    /// Per-second extinguish check for a running `fireweapon_on` item:
    /// underwater when carried, or `one_in(auto_extinguish_chance)`.
    pub(in crate::world) fn fireweapon_tick_stop(
        &self,
        id: u64,
        kind: super::Item,
        carried: bool,
        second: u64,
    ) -> Option<ToolStop> {
        if !self.flaming_weapons_enabled() {
            return None;
        }
        let rule = fireweapon_on_rule(self.item_definition(kind)?)?;
        if carried && self.oxygen().is_some() {
            return Some(ToolStop::Water);
        }
        if rule.auto_extinguish_chance > 0 {
            let seed = self.environment.as_ref().map_or(0, |e| e.seed);
            let roll = Random(seed ^ id.rotate_left(32) ^ AUTO_OUT ^ second)
                .below(u64::from(rule.auto_extinguish_chance));
            if roll == 0 {
                return Some(ToolStop::Auto);
            }
        }
        None
    }

    /// Emit crackling noise on each surviving second where
    /// `one_in(noise_chance)` hits and `noise > 0`.
    pub(in crate::world) fn fireweapon_tick_noise(
        &mut self,
        id: u64,
        kind: super::Item,
        at: Point,
        from: u64,
        end: u64,
    ) {
        if !self.flaming_weapons_enabled() {
            return;
        }
        let Some(rule) = self.item_definition(kind).and_then(fireweapon_on_rule) else {
            return;
        };
        if rule.noise == 0 {
            return;
        }
        let volume = rule.noise.min(u8::MAX as u32) as u8;
        let chance = u64::from(rule.noise_chance.max(1));
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        for second in from + 1..=end {
            if Random(seed ^ id.rotate_left(32) ^ FIRE_NOISE ^ second).below(chance) == 0 {
                self.noise(at, volume, second * SECOND);
            }
        }
    }
}
