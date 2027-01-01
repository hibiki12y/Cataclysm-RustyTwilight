//! The spell rules of wave 1: who a spell accepts, which tiles it reaches,
//! how well it hits and what a random list of extra spells casts.
//!
//! Older campaigns keep the rules in `targeting` and `resolve_effect`. The
//! effects of [`Rite`] are read and checked in the catalog. The first rule
//! that plays one belongs in a module below this one.
use super::{chain::Staged, Point, Spell, SpellEffect, SpellHit, SpellPreview, SpellReport, World};
use crate::{
    BodyPart, CombatCondition, DamageReport, DamageType, DamageUnit, MonsterAttitude, Outcome,
    SpellShape,
};
use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;

mod body;
mod shapes;
mod world;
pub(in crate::world) use world::Conjured;

/// Acid stays on a monster for at most this long.
const CORROSION: u32 = 30;

/// Who a spell would affect among the creatures the caster can see.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct SpellReach {
    pub foes: Vec<Point>,
    pub friends: Vec<Point>,
    pub caster: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Occupant {
    Caster,
    /// An index into the monsters.
    Monster(usize),
    /// The id of a survivor, and whether the survivor is an enemy.
    Npc(u32, bool),
}

/// BN counts the acid timer down to zero and still burns on that last turn.
/// Keep that turn in the stored time, so a stored effect is never at zero.
pub(super) fn corrosion_seconds(seconds: u32) -> u32 {
    seconds.min(CORROSION) + 1
}

/// Fresh acid burns more often: 20% to 50% of the turns, and 10% at the end.
fn corrosion_chance(stored: u32) -> u64 {
    u64::from((stored.saturating_sub(1) / 5 + 1).min(5))
}

impl<'a> World<'a> {
    /// Rule wave 1 with the extended spell pack.
    pub(in crate::world) fn exact_spells(&self) -> bool {
        self.in_wave(1) && (self.map.catalog().extended_spells() || self.standalone_item_spells())
    }

    /// The definition of a spell in this campaign.
    pub(in crate::world) fn spell(&self, id: &str) -> Option<&'a Spell> {
        let data = self.map.catalog();
        data.later_spell(id, |wave| self.in_wave(wave))
            .or_else(|| data.spell(id))
    }

    /// The playable definition of `id` in this campaign's wave, if supported.
    pub fn playable_spell(&self, id: &str) -> Option<&'a Spell> {
        self.map
            .catalog()
            .playable_spell(id, |wave| self.in_wave(wave))
    }

    /// Every spell that a character of this campaign can know.
    pub fn playable_spells(&self) -> impl Iterator<Item = &'a Spell> + '_ {
        let data = self.map.catalog();
        data.spells().filter(|s| s.supported()).chain(
            data.later_spells(|wave| self.in_wave(wave))
                .filter_map(|(spell, learnable)| learnable.then_some(spell)),
        )
    }

    pub(super) fn occupant(&self, p: Point) -> Option<Occupant> {
        if p == self.player {
            return Some(Occupant::Caster);
        }
        if let Some(index) = self.zombies.iter().position(|m| m.position == p) {
            return Some(Occupant::Monster(index));
        }
        self.npc_at(p).map(|n| Occupant::Npc(n.id, n.hostile))
    }

    /// An empty tile needs `ground`. A creature needs its own kind of target,
    /// and then the ground below it does not matter. A creature that is not a
    /// friend counts as hostile, even one that would never attack.
    pub(super) fn spell_accepts(&self, spell: &Spell, p: Point) -> bool {
        let limited = spell.rules.as_ref().map_or(&[][..], |r| &r.targets[..]);
        let (kind, listed) = match self.occupant(p) {
            None => return spell.targets.contains("ground"),
            Some(Occupant::Caster) => ("self", limited.is_empty()),
            Some(Occupant::Npc(_, hostile)) => {
                (if hostile { "hostile" } else { "ally" }, limited.is_empty())
            }
            Some(Occupant::Monster(index)) => {
                let m = &self.zombies[index];
                (
                    if m.attitude(self.player) == MonsterAttitude::Friend {
                        "ally"
                    } else {
                        "hostile"
                    },
                    limited.is_empty() || limited.iter().any(|id| id == m.kind.id()),
                )
            }
        };
        listed && spell.targets.contains(kind)
    }

    /// The accepted tiles within the shape of the spell, west to east.
    pub(super) fn spell_cells(&self, spell: &Spell, cast: SpellPreview) -> Vec<Point> {
        let shape = spell.rules.as_ref().map_or(SpellShape::Blast, |r| r.shape);
        let open = spell.flags.contains("IGNORE_WALLS");
        let mut cells = self.shape_cells(shape, cast, open);
        cells.retain(|&p| self.spell_accepts(spell, p));
        cells
    }

    /// Collect the tiles where the spell or one of its extra spells would act
    /// on a creature. Random targets are unknown, so they are left out.
    fn chain_cells(&self, spell: &Spell, cast: SpellPreview, cells: &mut Vec<Point>) {
        if matches!(
            spell.effect,
            Some(SpellEffect::Attack(_) | SpellEffect::Heal | SpellEffect::Enchant)
        ) {
            cells.extend(self.spell_cells(spell, cast));
        }
        for step in spell.rules.iter().flat_map(|r| &r.followups) {
            let child = self.spell(&step.id).expect("validated child");
            if !child.flags.contains("RANDOM_TARGET") {
                let target = if step.hit_self {
                    self.player
                } else {
                    cast.target
                };
                let area = self.child_area(child, step.level(cast.level, child), target);
                self.chain_cells(child, area, cells);
            }
        }
    }

    /// Who the spell would affect at `target`. A random list names everyone
    /// that one of its entries could reach.
    pub fn spell_reach(&self, id: &str, target: Point) -> Result<SpellReach> {
        let cast = self.preview_spell(id, target)?;
        if !self.exact_spells() {
            return Ok(SpellReach {
                foes: self.spell_targets(id, target)?,
                ..SpellReach::default()
            });
        }
        let spell = self.spell(id).expect("known spell");
        let mut cells = Vec::new();
        self.chain_cells(spell, cast, &mut cells);
        shapes::sort(&mut cells);
        let mut reach = SpellReach::default();
        for p in cells {
            match self.occupant(p) {
                Some(Occupant::Caster) => reach.caster = true,
                Some(_) if !self.can_see(p) => {}
                Some(Occupant::Monster(index)) => {
                    if self.zombies[index].attitude(self.player) == MonsterAttitude::Friend {
                        reach.friends.push(p);
                    } else {
                        reach.foes.push(p);
                    }
                }
                Some(Occupant::Npc(_, true)) => reach.foes.push(p),
                Some(Occupant::Npc(_, false)) => reach.friends.push(p),
                None => {}
            }
        }
        Ok(reach)
    }

    fn spell_roll(&mut self, (lo, hi): (i32, i32)) -> i32 {
        let span = (i64::from(hi) - i64::from(lo)).unsigned_abs();
        if span == 0 {
            return lo;
        }
        let rolls = &mut self.magic.as_mut().expect("caster").rolls;
        (i64::from(lo.min(hi)) + rolls.below(span + 1) as i64) as i32
    }

    /// Hit everyone on the accepted tiles. A random amount is rolled again
    /// for each of them, and each hit deals 90% to 110% of it.
    pub(super) fn strike_cells(
        &mut self,
        spell: &Spell,
        kind: DamageType,
        cast: SpellPreview,
        power: i32,
        cells: &[Point],
        result: &mut SpellReport,
    ) -> Result<()> {
        let error = spell
            .accuracy(cast.level)
            .map_or(0., |percent| f64::from(100 - percent) / 100.);
        // BN counts the occupants before the first hit. A death must not
        // redistribute damage among the remaining creatures.
        let divisor = if spell.flags.contains("DIVIDE_DAMAGE") {
            cells
                .iter()
                .filter(|&&p| self.occupant(p).is_some())
                .count()
                .max(1) as i32
        } else {
            1
        };
        let mut first = Some(power);
        for &p in cells {
            // An earlier victim can burst, end the cast with its caster or
            // change who stands here.
            if self.hp == 0 {
                break;
            }
            let Some(who) = self.occupant(p).filter(|_| self.spell_accepts(spell, p)) else {
                continue;
            };
            let power = match first.take() {
                Some(power) => power,
                None => self.spell_roll(cast.power),
            };
            let raw = (power / divisor).clamp(0, i32::from(u16::MAX)) as u16;
            let timed = spell.rules.as_ref().is_some_and(|r| r.status.is_some());
            if raw == 0 && !timed {
                continue;
            }
            let severity = 0.9 + 0.2 * self.magic.as_mut().expect("caster").rolls.uniform();
            let hit = Blow {
                kind,
                raw,
                error,
                severity,
            };
            match who {
                Occupant::Caster => self.strike_caster(spell, cast.level, hit, result),
                Occupant::Monster(index) => {
                    self.strike_monster(spell, cast.level, index, hit, result)?;
                }
                Occupant::Npc(id, _) => self.strike_npc_with(id, hit, result),
            }
        }
        if spell.flags.contains("DAMAGE_TERRAIN") {
            self.bash_spell_cells(spell, cast, power, cells, 0.);
        }
        Ok(())
    }

    /// A stun is the only status of an attack that its caster can get.
    pub(super) fn dazes_caster(&self, spell: &Spell) -> bool {
        let status = spell.rules.as_ref().and_then(|r| r.status.as_deref());
        status == Some("stunned")
            && self.exact_spells()
            && self.combat_effects_enabled()
            && self.spell_accepts(spell, self.player)
    }

    fn strike_caster(&mut self, spell: &Spell, level: u8, hit: Blow, result: &mut SpellReport) {
        // The whole share counts before armor here, because the report of an
        // incoming hit has one amount for the armor to reduce.
        let amount = (f64::from(hit.raw) * hit.severity) as u16;
        if amount > 0 && hit.error < 1. {
            let unit = DamageUnit {
                kind: hit.kind,
                amount,
                penetration: 0,
            };
            self.spell_harm_caster(spell, unit);
            result.self_damage = self.damage_taken;
        }
        if self.dazes_caster(spell) {
            let limit = CombatCondition::Dazed
                .max_seconds(self.map.catalog(), self.native_mount_fear_enabled());
            let seconds = self.spell_seconds(spell, level).min(u32::from(limit)) as u16;
            if seconds > 0 {
                self.inflict(CombatCondition::Dazed, self.elapsed_moves, seconds);
            }
        }
    }

    fn strike_npc_with(&mut self, id: u32, hit: Blow, result: &mut SpellReport) {
        if hit.raw == 0 || hit.error >= 1. {
            return;
        }
        let n = self.npc(id).expect("struck survivor");
        let (position, name) = (n.position, n.name.clone());
        let damage = DamageReport {
            kind: hit.kind,
            raw: hit.raw,
            blocked: 0,
            dealt: ((f64::from(hit.raw) * hit.severity) as u16).min(n.part_hp(BodyPart::Torso)),
            flared: crate::world::Flared::None,
        };
        self.hurt_npc(id, damage.dealt);
        let killed = !self.npc(id).expect("struck survivor").alive();
        if killed && !self.is_hallu_npc_id(id) {
            self.happened(crate::Happening::KillPerson { name: name.clone() });
        }
        #[cfg(feature = "lua")]
        if killed && !self.is_hallu_npc_id(id) {
            if let Some(session) = &mut self.lua_session {
                session.notify_committed(crate::mods::Event::NpcKilled);
            }
        }
        result.hits.push(SpellHit {
            position,
            monster: name,
            damage,
            additional_damage: vec![],
            killed,
        });
    }

    fn strike_monster(
        &mut self,
        spell: &Spell,
        level: u8,
        index: usize,
        hit: Blow,
        result: &mut SpellReport,
    ) -> Result<()> {
        let mut struck = Outcome::Hit;
        if hit.error < 1. {
            let m = &self.zombies[index];
            let (position, monster) = (m.position, m.kind.id().to_owned());
            let mut units = vec![DamageUnit {
                kind: hit.kind,
                amount: hit.raw,
                penetration: 0,
            }];
            units.extend(
                self.spell_weapon_damage(spell)
                    .into_iter()
                    .filter(|u| u.kind != hit.kind),
            );
            let mut share = hit.severity;
            let whole: f64 = units.iter().map(|u| f64::from(u.amount)).sum();
            let excess = whole * share / f64::from(m.max_hp().max(1));
            if hit.error < 0.2
                && excess > 1.25
                && m.definition.is_some_and(|d| d.flags.contains("ANIMAL"))
            {
                share /= excess;
            }
            let defenses = self.monster_defenses(m);
            let mut left = u32::from(m.hp);
            let mut total = 0;
            let rows: Vec<_> = units
                .into_iter()
                .map(|mut unit| {
                    let raw = unit.amount;
                    // A graze loses its share before the armor counts.
                    let graze = hit.error > 0.8;
                    if graze {
                        unit.amount = (f64::from(raw) * share) as u16;
                    }
                    let before = unit.amount;
                    if let Some(d) = &defenses {
                        d.mitigate(&mut unit);
                    }
                    let blocked = before - unit.amount;
                    if !graze {
                        unit.amount = (f64::from(unit.amount) * share) as u16;
                    }
                    let dealt = u32::from(unit.amount).min(left);
                    left -= dealt;
                    total += u32::from(unit.amount);
                    DamageReport {
                        kind: unit.kind,
                        raw,
                        blocked,
                        dealt: dealt as u16,
                        flared: crate::world::Flared::None,
                    }
                })
                .collect();
            struck = self.land_blow(index, crate::world::mood::Culprit::Character, |world| {
                world.damage_monster_rows(index, total, &rows)
            });
            ensure!(struck != Outcome::Blocked, "cannot place spell victim loot");
            result.hits.push(SpellHit {
                position,
                monster,
                damage: rows[0],
                additional_damage: rows[1..].to_vec(),
                killed: struck == Outcome::Killed,
            });
        }
        if struck != Outcome::Killed && !self.shrugs_off(spell, index) {
            self.timed_spell(spell, level, Some(index));
        }
        Ok(())
    }

    /// Monsters that a status cannot affect at all.
    fn shrugs_off(&self, spell: &Spell, index: usize) -> bool {
        let m = &self.zombies[index];
        let flag = |name| m.definition.is_some_and(|d| d.flags.contains(name));
        match spell.rules.as_ref().and_then(|r| r.status.as_deref()) {
            Some("stunned") => flag("STUN_IMMUNE"),
            Some("blind") => m.definition.is_some() && !flag("SEES"),
            Some("corroding") => self
                .monster_defenses(m)
                .is_some_and(|d| d.immune(DamageType::Acid)),
            _ => false,
        }
    }

    /// Heal everyone on the accepted tiles, or put an enchantment on them.
    pub(super) fn mend_cells(
        &mut self,
        spell: &Spell,
        cast: SpellPreview,
        power: i32,
        cells: &[Point],
        result: &mut SpellReport,
        staged: &mut Staged,
    ) -> Result<()> {
        let heals = spell.effect == Some(SpellEffect::Heal);
        let mut first = Some(power);
        for &p in cells {
            let Some(who) = self.occupant(p) else {
                continue;
            };
            let power = match first.take() {
                Some(power) => power,
                None => self.spell_roll(cast.power),
            };
            let amount = power.unsigned_abs().min(u32::from(u16::MAX)) as u16;
            let healed = match who {
                Occupant::Caster if heals => {
                    if spell.rules.as_ref().is_some_and(|r| r.status.is_some()) {
                        staged.enchantments.push((spell.id.clone(), cast.level));
                    }
                    self.heal_spell(amount)
                }
                Occupant::Caster => {
                    staged.enchantments.push((spell.id.clone(), cast.level));
                    0
                }
                Occupant::Npc(..) if self.can_aid(spell, p) => {
                    self.aid_companion(spell, SpellPreview { target: p, ..cast }, power)?
                }
                Occupant::Monster(index) if heals => {
                    let m = &mut self.zombies[index];
                    let gained = m.max_hp().saturating_sub(m.hp).min(amount);
                    m.hp += gained;
                    gained
                }
                Occupant::Monster(index) if self.can_enchant(spell, p) => {
                    self.timed_spell(spell, cast.level, Some(index));
                    0
                }
                _ => 0,
            };
            result.healed = result.healed.saturating_add(healed);
        }
        Ok(())
    }

    /// Haste is the only help that a monster has a use for.
    fn can_enchant(&self, spell: &Spell, p: Point) -> bool {
        matches!(self.occupant(p), Some(Occupant::Monster(_)))
            && self.spell_accepts(spell, p)
            && spell.rules.as_ref().is_some_and(|r| r.speed > 0)
    }

    /// Whether healing or enchanting this tile would help anyone.
    pub(super) fn can_mend(&self, spell: &Spell, p: Point) -> bool {
        match self.occupant(p) {
            None => self.spell_accepts(spell, p),
            Some(Occupant::Caster) => spell.targets.contains("self"),
            Some(Occupant::Npc(..)) => self.can_aid(spell, p),
            Some(Occupant::Monster(_)) if spell.effect == Some(SpellEffect::Heal) => {
                self.spell_accepts(spell, p)
            }
            Some(Occupant::Monster(_)) => self.can_enchant(spell, p),
        }
    }

    /// Pick from the list as often as the amount says. Every entry has the
    /// same chance, so a list names a common spell several times.
    pub(super) fn cast_wonder(
        &mut self,
        spell: &Spell,
        cast: SpellPreview,
        power: i32,
        result: &mut SpellReport,
        staged: &mut Staged,
    ) -> Result<()> {
        let list = &spell
            .rules
            .as_ref()
            .context("missing extra spells")?
            .followups;
        for _ in 0..power.unsigned_abs() {
            if self.hp == 0 {
                break;
            }
            let rolls = &mut self.magic.as_mut().expect("caster").rolls;
            let step = &list[rolls.below(list.len() as u64) as usize];
            result.drawn.push(step.id.clone());
            self.cast_child(step, cast, result, staged)?;
        }
        Ok(())
    }

    /// A random spell looks for its own target around the chosen tile.
    pub(super) fn random_target(&mut self, spell: &Spell, cast: SpellPreview) -> Option<Point> {
        let area = SpellPreview {
            impact: cast.target,
            radius: cast.range,
            ..cast
        };
        let mut cells = self.shape_cells(SpellShape::Blast, area, false);
        cells.retain(|&p| self.spell_accepts(spell, p));
        if cells.is_empty() {
            return None;
        }
        let rolls = &mut self.magic.as_mut().expect("caster").rolls;
        Some(cells[rolls.below(cells.len() as u64) as usize])
    }

    /// Acid takes one health at a time, and armor does not help against it.
    pub(super) fn corrosion_damage(&mut self, stored: u32) -> u16 {
        let rolls = &mut self.magic.as_mut().expect("caster").rolls;
        u16::from(rolls.below(10) < corrosion_chance(stored))
    }

    /// Dispatch a spell rite to its domain module.
    pub(super) fn perform_rite(
        &mut self,
        spell: &'a Spell,
        cast: SpellPreview,
        power: i32,
        cells: &[Point],
    ) -> Result<()> {
        let rite = spell.rite.as_ref().context("missing rite")?;
        if self.perform_body_rite(rite, spell, cast, power, cells)? {
            return Ok(());
        }
        if self.perform_world_rite(rite, spell, cast, power)? {
            return Ok(());
        }
        bail!("no rule plays {rite:?}")
    }
}

/// One hit before the armor of its victim.
#[derive(Clone, Copy)]
struct Blow {
    kind: DamageType,
    raw: u16,
    /// How far the hit is off: none at 0, a graze from 0.8, a miss from 1.
    error: f64,
    /// The share of the damage that arrives.
    severity: f64,
}

#[cfg(test)]
mod tests;
