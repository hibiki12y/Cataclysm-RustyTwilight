//! Known spells use the physical world for visibility, interception and
//! damage. Preview performs the same checks without paying energy or drawing.

use super::{Outcome, World};
use crate::{
    random::Random, BodyPart, DamageReport, DamageUnit, MonsterAttitude, Point, Side, Spell,
    SpellEffect, SpellEnergy,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Magic {
    rules: u64,
    intelligence: u8,
    known: BTreeMap<String, u8>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    studied: BTreeMap<String, String>,
    mana: u32,
    remainder: u64,
    rolls: Random,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct SpellPreview {
    pub level: u8,
    pub target: Point,
    pub impact: Point,
    pub range: u16,
    pub radius: u16,
    pub power: (i32, i32),
    pub energy: SpellEnergy,
    pub cost: u32,
    pub moves: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SpellHit {
    pub position: Point,
    pub monster: String,
    pub damage: DamageReport,
    pub killed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SpellReport {
    pub cast: SpellPreview,
    pub power: i32,
    pub hits: Vec<SpellHit>,
    pub healed: u16,
}

impl Magic {
    fn maximum(&self) -> u32 {
        (2 + u32::from(self.intelligence)) * 100
    }
}

impl<'a> World<'a> {
    pub fn enable_magic(&mut self, intelligence: u8, known: &[(&str, u8)]) -> Result<()> {
        ensure!(
            self.magic.is_none()
                && self.combat_enabled()
                && self.elapsed_moves == 0
                && self.hp > 0
                && (1..=20).contains(&intelligence),
            "magic requires a new combat survivor"
        );
        let data = self.map.catalog();
        let mut spells = BTreeMap::new();
        for &(id, level) in known {
            let spell = data.spell(id).context("unknown spell")?;
            ensure!(
                spell.supported()
                    && level <= spell.level_cap
                    && spells.insert(id.to_owned(), level).is_none(),
                "unsupported, duplicate or over-level spell {id}"
            );
        }
        let mut state = Magic {
            rules: data.magic_hash()?,
            intelligence,
            known: spells,
            studied: BTreeMap::new(),
            mana: 0,
            remainder: 0,
            rolls: Random(self.combat.0 ^ 0x6d61_6769_635f_726e),
        };
        state.mana = state.maximum();
        self.magic = Some(state);
        Ok(())
    }
    /// Learn a supported level-zero spell from a carried book. A ten-minute
    /// study session is interrupted by the same events as a craft or installation.
    pub fn study_spell(&mut self, book_id: u64, id: &str) -> Result<bool> {
        let item = self
            .instance(book_id)
            .filter(|it| it.position.is_none())
            .context("carry the spellbook")?;
        let data = self.map.catalog();
        let def = data
            .definition_for_item(item.kind)
            .context("unknown spellbook")?;
        let state = self.magic.as_ref().context("magic disabled")?;
        ensure!(
            self.hp > 0
                && !state.known.contains_key(id)
                && data.spell(id).is_some_and(Spell::supported)
                && def.teaches_spells.iter().any(|s| s == id),
            "cannot learn this spell"
        );
        let before = self.elapsed_moves;
        let moves = 600 * super::MOVES_PER_TURN;
        self.reset_aim();
        self.running = false;
        self.advance_activity(moves)?;
        let learned = self.hp > 0
            && self.damage_taken == 0
            && self.blocked_damage == 0
            && self.elapsed_moves - before == u64::from(moves);
        if learned {
            let state = self.magic.as_mut().expect("magic enabled");
            state.known.insert(id.to_owned(), 0);
            state.studied.insert(id.to_owned(), def.id.clone());
        }
        Ok(learned)
    }

    pub fn magic_enabled(&self) -> bool {
        self.magic.is_some()
    }
    pub fn mana(&self) -> u32 {
        self.magic.as_ref().map_or(0, |s| s.mana)
    }
    pub fn max_mana(&self) -> u32 {
        self.magic.as_ref().map_or(0, Magic::maximum)
    }
    pub fn known_spells(&self) -> impl Iterator<Item = (&'a Spell, u8)> + '_ {
        let data = self.map.catalog();
        self.magic
            .iter()
            .flat_map(|s| s.known.iter())
            .map(|(id, &level)| (data.spell(id).expect("known spell"), level))
    }
    pub(super) fn regenerate_mana(&mut self, turns: u64) {
        let Some(s) = &mut self.magic else { return };
        let max = s.maximum();
        let (rate, period) = self.map.catalog().mana_rate(max);
        let total = s
            .remainder
            .saturating_add(turns.saturating_mul(u64::from(rate)));
        s.mana = (u64::from(s.mana) + total / period).min(u64::from(max)) as u32;
        s.remainder = if s.mana == max { 0 } else { total % period };
    }

    fn spell_enemy(&self, p: Point) -> bool {
        self.zombies
            .iter()
            .any(|m| m.position == p && m.attitude(self.player) == MonsterAttitude::Attack)
    }

    pub fn preview_spell(&self, id: &str, target: Point) -> Result<SpellPreview> {
        let state = self.magic.as_ref().context("magic disabled")?;
        let &level = state.known.get(id).context("unknown spell")?;
        let spell = self.map.catalog().spell(id).expect("learned");
        let range = spell.range(level);
        ensure!(
            self.hp > 0
                && self.map.at(target).is_some()
                && self.distance_to(self.player, target) <= range
                && self.can_see(target),
            "target out of sight or range"
        );
        let effect = spell.effect.expect("supported spell");
        let valid = match effect {
            SpellEffect::Attack(_) => {
                target != self.player
                    && (self.spell_enemy(target) || spell.targets.contains("ground"))
            }
            SpellEffect::Heal => target == self.player,
            SpellEffect::Recover(energy) => {
                target == self.player
                    && (energy != SpellEnergy::Bionic || self.bionic_capacity_j() > 0)
            }
            SpellEffect::Noise => {
                self.senses_enabled() && (spell.targets.contains("ground") || target == self.player)
            }
        };
        ensure!(valid, "invalid target for {id}");
        let impact = if spell.projectile {
            let path = self.projectile_path(target);
            let end = path.last().copied().context("no projectile path")?;
            path.into_iter()
                .find(|&p| self.zombies.iter().any(|m| m.position == p))
                .unwrap_or(end)
        } else {
            target
        };
        let survivor = self.survivor.expect("magic survivor");
        let mut delta = 0;
        for (scaled, value) in [
            (spell.scale_int, state.intelligence),
            (spell.scale_dex, survivor.dexterity),
            (spell.scale_str, survivor.strength),
        ] {
            if scaled {
                delta += i32::from(value) - 8;
            }
        }
        let scale = self.map.catalog().spell_stat_scale() * f64::from(delta);
        let mut cost = spell.energy_cost(level);
        let mut moves = spell.casting_time(level);
        let hands = !spell.flags.contains("NO_HANDS");
        if hands {
            let n = (self.hand_encumbrance(Side::Left) + self.hand_encumbrance(Side::Right))
                .saturating_sub(10);
            cost = cost.saturating_add(n.saturating_mul(if spell.source == SpellEnergy::Stamina {
                100
            } else {
                10
            }));
        }
        if !spell.flags.contains("NO_LEGS") {
            let legs = self.clothing_encumbrance(BodyPart::LegL)
                + self.clothing_encumbrance(BodyPart::LegR);
            moves =
                moves.saturating_add(legs.saturating_sub(spell.leg_threshold).saturating_mul(3));
        }
        if spell.flags.contains("SOMATIC") {
            let arms = self.clothing_encumbrance(BodyPart::ArmL)
                + self.clothing_encumbrance(BodyPart::ArmR);
            moves =
                moves.saturating_add(arms.saturating_sub(spell.arm_threshold).saturating_mul(2));
        }
        if hands
            && !spell.flags.contains("PHYSICAL")
            && self
                .weapon()
                .and_then(|w| self.item_definition(w))
                .is_some_and(|w| !w.flags.contains("MAGIC_FOCUS"))
        {
            moves = (f64::from(moves) * 1.5).round() as u32;
        }
        let discount = (1. - scale).max(0.1);
        let moves = self.elapsed_cost(((f64::from(moves) * discount) as u32).max(1));
        let cost = if spell.source == SpellEnergy::None {
            0
        } else {
            (f64::from(cost) * discount) as u32
        };
        ensure!(
            match spell.source {
                SpellEnergy::None => true,
                SpellEnergy::Mana => state.mana >= cost,
                SpellEnergy::Stamina => survivor.stamina >= cost,
                SpellEnergy::Bionic => self.bionic_power_j() >= u64::from(cost) * 1000,
            },
            "insufficient spell energy"
        );
        let powers = spell.power(level);
        let scale_power = |p: i32| {
            if matches!(effect, SpellEffect::Attack(_) | SpellEffect::Heal) {
                (f64::from(p) * (1. + scale).max(0.)).round() as i32
            } else {
                p
            }
        };
        Ok(SpellPreview {
            target,
            impact,
            level,
            range,
            radius: spell.radius(level),
            energy: spell.source,
            cost,
            moves,
            power: (scale_power(powers.0), scale_power(powers.1)),
        })
    }

    /// Stage area attacks in a copy so failed loot placement cannot partially
    /// kill the group, spend mana or advance any of the random streams.
    pub fn cast_spell(&mut self, id: &str, target: Point) -> Result<SpellReport> {
        let cast = self.preview_spell(id, target)?;
        let spell = self.map.catalog().spell(id).expect("learned");
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        let state = next.magic.as_mut().expect("enabled");
        let (lo, hi) = cast.power;
        let power = if lo == hi {
            lo
        } else {
            (i64::from(lo)
                + state
                    .rolls
                    .below((i64::from(hi) - i64::from(lo) + 1) as u64) as i64) as i32
        };
        let mut result = SpellReport {
            cast,
            power,
            hits: Vec::new(),
            healed: 0,
        };
        next.modify_energy(cast.energy, -i64::from(cast.cost));
        let effect = spell.effect.expect("supported");
        match effect {
            SpellEffect::Attack(kind) => {
                let mut index = 0;
                while index < next.zombies.len() {
                    let m = &next.zombies[index];
                    let pos = m.position;
                    if m.attitude(next.player) != MonsterAttitude::Attack
                        || next.distance_to(cast.impact, pos) > cast.radius
                        || !next.sees(cast.impact, pos)
                    {
                        index += 1;
                        continue;
                    }
                    let monster = m.kind.id().to_owned();
                    let raw = power.clamp(0, 65535) as u16;
                    let mut unit = DamageUnit {
                        kind,
                        amount: raw,
                        penetration: spell.penetration(cast.level),
                    };
                    if let Some(d) = next.monster_definition(m.kind) {
                        d.combat.mitigate(&mut unit);
                    }
                    let damage = DamageReport {
                        kind,
                        raw,
                        blocked: raw - unit.amount,
                        dealt: unit.amount.min(m.hp),
                    };
                    let outcome = next.damage_monster_rows(index, damage.dealt, &[damage]);
                    ensure!(
                        outcome != Outcome::Blocked,
                        "cannot place spell victim loot"
                    );
                    let killed = outcome == Outcome::Killed;
                    result.hits.push(SpellHit {
                        position: pos,
                        monster,
                        damage,
                        killed,
                    });
                    if !killed {
                        index += 1;
                    }
                }
            }
            SpellEffect::Heal => {
                result.healed =
                    next.heal_spell(power.unsigned_abs().min(u32::from(u16::MAX)) as u16)
            }
            SpellEffect::Recover(source) => next.modify_energy(source, i64::from(power)),
            SpellEffect::Noise => {
                next.noise(cast.impact, power.clamp(1, 255) as u8, next.elapsed_moves)
            }
        }
        if spell.flags.contains("LOUD") {
            next.noise(next.player, 90, next.elapsed_moves);
        }
        next.advance_clock(Outcome::Waited, 0, cast.moves, next.load());
        *self = next;
        Ok(result)
    }
    fn modify_energy(&mut self, energy: SpellEnergy, delta: i64) {
        let change =
            |n: u32, max: u32| i64::from(n).saturating_add(delta).clamp(0, i64::from(max)) as u32;
        match energy {
            SpellEnergy::None => {}
            SpellEnergy::Mana => {
                let s = self.magic.as_mut().expect("enabled");
                s.mana = change(s.mana, s.maximum());
                if s.mana == s.maximum() {
                    s.remainder = 0;
                }
            }
            SpellEnergy::Stamina => {
                let max = self.stamina_max();
                let s = self.survivor.as_mut().expect("survivor");
                s.stamina = change(s.stamina, max);
                if self.running && !s.can_run(max) {
                    self.running = false;
                    self.stopped_running = true;
                }
            }
            SpellEnergy::Bionic => self.change_implant_power(delta.saturating_mul(1000)),
        }
    }
    pub(super) fn restore_magic(&mut self, saved: Option<&Magic>) -> Result<()> {
        let Some(s) = saved else {
            ensure!(self.magic.is_none(), "missing spell rules");
            return Ok(());
        };
        let initial = self.magic.as_ref().context("unexpected spell book")?;
        let data = self.map.catalog();
        let mut known = initial.known.clone();
        ensure!(
            s.studied.len() as u64 <= self.elapsed_moves / (600 * u64::from(super::MOVES_PER_TURN)),
            "insufficient spell study time"
        );
        for (spell, book) in &s.studied {
            ensure!(
                data.spell(spell).is_some_and(Spell::supported)
                    && data
                        .item_definition(book)
                        .is_some_and(|def| def.teaches_spells.contains(spell))
                    && known.insert(spell.clone(), 0).is_none(),
                "invalid learned spell"
            );
        }
        ensure!(
            s.intelligence == initial.intelligence && s.rules == initial.rules && s.known == known,
            "changed spell book"
        );
        let maximum = s.maximum();
        let (_, period) = self.map.catalog().mana_rate(maximum);
        ensure!(
            s.mana <= maximum && s.remainder < period && (s.mana < maximum || s.remainder == 0),
            "invalid mana reserve"
        );
        self.magic = Some(s.clone());
        Ok(())
    }
}
