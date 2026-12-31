//! Arm a bomb by hand: BN's `transform` into a tool that explodes when its
//! charges are gone. The charges become the fuse of the item, which burns in
//! the pack, in flight and on the ground alike (`world::ranged::imported`).

use anyhow::Result;

use super::{Item, UseReport, World};
use crate::{world::gates, Transform, UseRule};

impl World<'_> {
    /// Whether `to` is a lit bomb that this game can count down.
    pub(super) fn arms(&self, to: Item) -> bool {
        self.in_wave(gates::COMBAT_ARMED_BOMBS)
            && self.ranged_enabled()
            && self.map.catalog().thrown_tool(to).is_none()
            && self.lit_blast(to).is_some()
    }

    /// Whether BN asks how long this change shall wait.
    pub(super) fn asks_timer(&self, rule: &Transform) -> bool {
        let to = self.map.catalog().item_kind(&rule.target);
        rule.set_timer && rule.active && to.is_some_and(|to| self.arms(to))
    }

    /// Whether a use of the item starts the fuse of a bomb.
    pub fn use_arms(&self, id: u64, slot: usize) -> bool {
        self.use_action(id, slot).is_some_and(|(_, a)| {
            let UseRule::Transform(rule) = &a.rule else {
                return false;
            };
            let data = self.map.catalog();
            let pin = |to| self.incendiaries_enabled() && data.lit_preview(to).is_some();
            let to = data.item_kind(&rule.target);
            rule.active && to.is_some_and(|to| self.arms(to) || pin(to))
        })
    }

    /// Whether the type is a bomb that does nothing before a use arms it.
    pub fn unarmed_bomb(&self, kind: Item) -> bool {
        let data = self.map.catalog();
        let lit = |to| self.arms(to) || data.lit_preview(to).is_some();
        self.in_wave(gates::COMBAT_ARMED_BOMBS)
            && self.uses_of(kind).into_iter().flatten().any(|(_, a)| {
                matches!(&a.rule, UseRule::Transform(rule)
                    if rule.active && data.item_kind(&rule.target).is_some_and(lit))
            })
    }

    /// Whether a use of the item asks for a timer, as C4 does.
    pub fn use_asks_timer(&self, id: u64, slot: usize) -> bool {
        self.use_action(id, slot).is_some_and(
            |(_, a)| matches!(&a.rule, UseRule::Transform(rule) if self.asks_timer(rule)),
        )
    }

    /// Use an item whose timer is set to `turns`.
    pub fn use_item_timed(&mut self, id: u64, slot: usize, turns: u16) -> Result<UseReport> {
        anyhow::ensure!(turns > 0, "a timer needs some time");
        self.use_item_with(id, slot, None, Some(turns))
    }

    /// The seconds that a bomb burns after `rule`. Without an answer to the
    /// question for the timer it is the full charge of the type, as for the
    /// people of BN.
    pub(super) fn bomb_fuse(&mut self, to: Item, rule: &Transform, timer: Option<u16>) -> u16 {
        let full = self.item_definition(to).map_or(0, |def| def.tool_capacity);
        let charges = if rule.random_charges.len() > 1 {
            let mut rolls = self.ranged_state().rolls;
            let at = rolls.below(rule.random_charges.len() as u64 - 1) as usize;
            let (low, high) = (rule.random_charges[at], rule.random_charges[at + 1]);
            let span = u64::from(high.abs_diff(low)) + 1;
            let drawn = low.min(high).saturating_add(rolls.below(span) as i32);
            self.ranged_state().rolls = rolls;
            u32::try_from(drawn).unwrap_or(0)
        } else {
            let asked = rule.set_timer.then(|| timer.map_or(full, u32::from));
            rule.target_charges.or(asked).unwrap_or(full)
        };
        self.burning_turns(to, charges)
    }

    /// `item::process_tool` takes a charge only when the turns go past
    /// `turns_per_charge`, so a fuse burns one turn longer than its charges.
    fn burning_turns(&self, to: Item, charges: u32) -> u16 {
        let per = self
            .item_definition(to)
            .map_or(1, |def| def.turns_per_charge.max(1));
        let turns = charges.saturating_mul(per).saturating_add(1);
        u16::try_from(turns).unwrap_or(u16::MAX)
    }

    /// Whether a hand in this game can light the bomb `kind` so that `fuse`
    /// seconds are left at some time.
    pub(in crate::world) fn armed_by_hand(&self, kind: Item, fuse: u16) -> bool {
        if !self.arms(kind) {
            return false;
        }
        let data = self.map.catalog();
        let id = self.item_id(kind);
        let full = self.item_definition(kind).map_or(0, |d| d.tool_capacity);
        data.item_definitions()
            .flat_map(|def| def.uses.values())
            .filter_map(|action| match &action.rule {
                UseRule::Transform(rule) if rule.active && rule.target == id => Some(rule),
                _ => None,
            })
            .any(|rule| {
                let most = rule.random_charges.iter().max();
                let most = most.map(|&n| u32::try_from(n).unwrap_or(0));
                let most = most.or(rule.target_charges).unwrap_or(full);
                rule.set_timer || fuse <= self.burning_turns(kind, most)
            })
    }
}
