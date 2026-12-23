//! Temporary buffs are stored by their BN id. Static bonuses are recomputed
//! from the selected style, the actual weapon and the surrounding tiles.
use super::{Arts, Item, MartialStyle, World, MOVES_PER_TURN};
use crate::{
    catalog::{Buff, BuffEvent, BuffStat, Scaling},
    DamageType,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
const SECOND: u64 = MOVES_PER_TURN as u64;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stack {
    count: u8,
    until: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ActiveBuff<'a> {
    pub id: &'a str,
    pub stacks: u8,
    /// Static bonuses have no expiry. Timed bonuses use moves.
    pub remaining: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct DamageBonus {
    pub flat: i32,
    pub multiplier: f32,
    pub penetration: i32,
    pub armor: i32,
}
impl Default for DamageBonus {
    fn default() -> Self {
        Self {
            flat: 0,
            multiplier: 1.,
            penetration: 0,
            armor: 0,
        }
    }
}
#[derive(Default)]
pub(in crate::world) struct Bonuses {
    pub hit: f32,
    pub dodge: f32,
    pub blocks: i32,
    pub dodges: i32,
    pub block: i32,
    pub speed: i32,
    pub quiet: bool,
    pub stealthy: bool,
    pub throw_immune: bool,
    cost: i32,
    cost_factor: Option<f32>,
    damage: BTreeMap<DamageType, DamageBonus>,
}
impl Bonuses {
    pub(in crate::world) fn damage(&self, kind: DamageType) -> DamageBonus {
        self.damage.get(&kind).copied().unwrap_or_default()
    }
    pub(in crate::world) fn attack_cost(&self, cost: u32) -> u32 {
        let cost = cost.saturating_add_signed(self.cost);
        self.cost_factor
            .map_or(cost, |f| (cost as f32 * f) as u32)
            .max(1)
    }
    fn add(&mut self, w: &World<'_>, buff: &Buff, n: u8) {
        let survivor = w.survivor.expect("martial survivor");
        self.quiet |= buff.quiet;
        self.stealthy |= buff.stealthy;
        self.throw_immune |= buff.throw_immune;
        self.blocks += i32::from(buff.bonus_blocks) * i32::from(n);
        self.dodges += i32::from(buff.bonus_dodges) * i32::from(n);
        for b in &buff.bonuses {
            let base = match b.scaling {
                Scaling::Flat => 1,
                Scaling::Strength => survivor.strength,
                Scaling::Dexterity => survivor.dexterity,
                Scaling::Perception => w.perception(),
                Scaling::Intelligence => w.training().map_or(8, |t| t.stats.intelligence),
            };
            let scale = f32::from(b.scale) * f32::from(base) / 100.;
            // BN stacks the change relative to 1.0, then multiplies distinct effects.
            let factor = (1. + f32::from(n) * (scale - 1.)).max(0.);
            let flat = scale * f32::from(n);
            use BuffStat::*;
            match b.stat {
                Hit => self.hit += scale,
                Dodge => self.dodge += flat,
                Block => self.block += flat as i32,
                Speed => self.speed += flat as i32,
                Cost if b.multiply => *self.cost_factor.get_or_insert(1.) *= factor,
                Cost => self.cost += flat as i32,
                Damage(kind) if b.multiply => {
                    self.damage.entry(kind).or_default().multiplier *= factor
                }
                Damage(kind) => self.damage.entry(kind).or_default().flat += flat as i32,
                Armor(kind) => {
                    let entry = self.damage.entry(kind).or_default();
                    entry.armor = entry.armor.saturating_add(flat as i32);
                }
                Penetration(kind) => {
                    let entry = self.damage.entry(kind).or_default();
                    entry.penetration = entry.penetration.saturating_add(flat as i32);
                }
            }
        }
    }
}

impl Arts {
    pub(super) fn validate_buffs(&self, w: &World<'_>, style: Option<&MartialStyle>) -> Result<()> {
        if self.buffs.is_empty() && self.extra_guards == 0 {
            return Ok(());
        }
        ensure!(w.combat_effects_enabled(), "unexpected martial bonuses");
        if self.extra_guards > 0 {
            let cap = self
                .known
                .iter()
                .filter_map(|s| w.map.catalog().martial_style(s))
                .map(|s| {
                    s.buffs
                        .iter()
                        .map(|b| u32::from(b.bonus_blocks.max(0) as u16) * u32::from(b.max_stacks))
                        .sum::<u32>()
                })
                .max()
                .unwrap_or(0);
            ensure!(
                self.guarded == Some(w.elapsed_moves / SECOND)
                    && u32::from(self.extra_guards) <= cap,
                "invalid martial guard count"
            );
        }
        for (id, stack) in &self.buffs {
            let b = style
                .and_then(|s| s.buffs.iter().find(|b| b.id == *id))
                .context("unavailable martial buff")?;
            ensure!(
                b.event != BuffEvent::Static
                    && (1..=b.max_stacks).contains(&stack.count)
                    && self.unarmed.max(w.skill("unarmed")) >= b.unarmed
                    && w.survivor.is_some_and(|s| s.melee >= b.melee)
                    && stack.until > w.elapsed_moves
                    && stack.until - w.elapsed_moves <= u64::from(b.buff_duration) * SECOND,
                "invalid martial buff clock or stack"
            );
        }
        Ok(())
    }
}

impl<'a> World<'a> {
    fn buff_eligible(&self, style: &MartialStyle, b: &Buff, weapon: Option<Item>) -> bool {
        let Some(arts) = &self.arts else {
            return false;
        };
        if arts.unarmed.max(self.skill("unarmed")) < b.unarmed
            || !self.survivor.is_some_and(|s| s.melee >= b.melee)
        {
            return false;
        }
        if b.wall_adjacent && !self.martial_wall_adjacent() {
            return false;
        }
        if self.martial_conditions_enabled() {
            return self.martial_weapon_allowed(
                style,
                weapon,
                b.unarmed_allowed,
                b.unarmed_weapons_allowed,
                b.melee_allowed,
            );
        }
        let unarmed = b.unarmed_allowed && !style.strictly_melee;
        let Some(item) = weapon else {
            return unarmed;
        };
        let fist = self
            .item_definition(item)
            .is_some_and(|d| d.flags.contains("UNARMED_WEAPON"));
        (unarmed && fist && b.unarmed_weapons_allowed)
            || (b.melee_allowed && self.style_weapon(style, item))
    }

    pub(super) fn active_buffs(
        &self,
        weapon: Option<Item>,
        now: u64,
    ) -> impl Iterator<Item = (&'a Buff, u8, Option<u64>)> + '_ {
        self.martial_style()
            .filter(|_| self.combat_effects_enabled())
            .into_iter()
            .flat_map(move |s| {
                s.buffs.iter().filter_map(move |b| {
                    if !self.buff_eligible(s, b, weapon) {
                        return None;
                    }
                    if b.event == BuffEvent::Static {
                        return Some((b, 1, None));
                    }
                    let stack = self.arts.as_ref()?.buffs.get(&b.id)?;
                    if stack.until <= now {
                        return None;
                    }
                    Some((b, stack.count, Some(stack.until - now)))
                })
            })
    }

    pub fn martial_buffs(&self) -> Vec<ActiveBuff<'a>> {
        self.active_buffs(self.weapon(), self.elapsed_moves)
            .map(|(b, stacks, remaining)| ActiveBuff {
                id: &b.id,
                stacks,
                remaining,
            })
            .collect()
    }
    pub(in crate::world) fn martial_bonuses(&self, weapon: Option<Item>, now: u64) -> Bonuses {
        let mut total = Bonuses::default();
        for (b, n, _) in self.active_buffs(weapon, now) {
            total.add(self, b, n);
        }
        total
    }
    pub(in crate::world) fn current_bonuses(&self) -> Bonuses {
        self.martial_bonuses(self.weapon(), self.elapsed_moves)
    }
    /// Calculate with the buffs that a hit gives now, and take them back.
    /// BN has applied them before the natural attacks of the same blow.
    pub(in crate::world) fn with_hit_buffs<T>(
        &mut self,
        now: u64,
        calculate: impl FnOnce(&Self) -> T,
    ) -> T {
        let saved = self.arts.as_ref().map(|arts| arts.buffs.clone());
        self.trigger_buffs(BuffEvent::Hit, now, now + 1);
        let result = calculate(self);
        if let (Some(arts), Some(saved)) = (self.arts.as_mut(), saved) {
            arts.buffs = saved;
        }
        result
    }

    /// Check prerequisites against one snapshot, before applying any matching
    /// effect. A move cannot satisfy its own chained movement requirement.
    pub(in crate::world) fn trigger_buffs(&mut self, event: BuffEvent, now: u64, completion: u64) {
        if !self.combat_effects_enabled() {
            return;
        }
        let Some(s) = self.martial_style() else {
            return;
        };
        let weapon = self.weapon();
        let eligible: Vec<_> = s
            .buffs
            .iter()
            .filter(|b| {
                b.event == event
                    && self.buff_eligible(s, b, weapon)
                    && b.req_buffs.iter().all(|req| {
                        self.active_buffs(weapon, now)
                            .any(|(active, _, _)| active.id == *req)
                    })
            })
            .collect();
        let arts = self.arts.as_mut().expect("selected style");
        for b in eligible {
            let entry = arts
                .buffs
                .entry(b.id.clone())
                .or_insert(Stack { count: 0, until: 0 });
            if entry.until <= now {
                entry.count = 0;
            }
            entry.count = entry.count.saturating_add(1).min(b.max_stacks);
            entry.until = entry
                .until
                .max(completion.saturating_add(u64::from(b.buff_duration) * SECOND));
        }
    }
    pub(in crate::world) fn retire_buffs(&mut self) {
        if let Some(arts) = &mut self.arts {
            arts.buffs.retain(|_, s| s.until > self.elapsed_moves);
            if arts.guarded != Some(self.elapsed_moves / SECOND) {
                arts.extra_guards = 0;
            }
        }
    }
}
