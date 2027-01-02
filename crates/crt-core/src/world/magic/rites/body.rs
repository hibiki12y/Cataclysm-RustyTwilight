//! Spell effects that act on the body and mind (`sm-spell-body`, BN
//! `src/magic/magic_spell_effect.cpp`: `vomit`, `flashbang`, `mod_moves`,
//! `morale`, `charm_monster`, and `mutate`).
//!
//! Gated strictly on `gates::SM_SPELL_BODY`. `charm_monster` reuses
//! `MonsterTimers::friendly_until` (already persisted across snapshots and
//! automatically returning the monster to its original faction on expiry).

use anyhow::Result;

use super::{Occupant, Point, Spell, SpellPreview, World};
use crate::{
    catalog::{Rite, RiteMutation},
    character::{MoraleGain, MoraleSubject},
    gates, Flash, MonsterAttitude, MOVES_PER_TURN,
};

impl World<'_> {
    /// Restore ceiling for a monster's move credit (matches `snapshot/actors.rs`).
    fn monster_credit_ceiling(&self, index: usize) -> u64 {
        let factor = if self.in_wave(crate::world::gates::COMBAT_MONSTER_GAIT) {
            100
        } else {
            71
        };
        let base = u64::from(u16::MAX) * factor * u64::from(MOVES_PER_TURN);
        #[cfg(not(feature = "lua"))]
        let _ = index;
        #[cfg(feature = "lua")]
        {
            let scripted = self.zombies[index]
                .definition
                .is_some_and(|def| self.lua_session.as_ref().is_some_and(|s| s.handles_ai(def)));
            if scripted {
                base.min(9_999)
            } else {
                base
            }
        }
        #[cfg(not(feature = "lua"))]
        {
            base
        }
    }

    /// Clamp every monster's move credit to its snapshot restore ceiling.
    /// Called after `cast_spell`'s `advance_clock` so a tied or gunner actor
    /// cannot overshoot the ceiling during the cast's own move tick.
    pub(in crate::world) fn cap_monster_credits(&mut self) {
        for index in 0..self.zombies.len() {
            let max_credit = self.monster_credit_ceiling(index);
            if self.zombies[index].credit > max_credit {
                self.zombies[index].credit = max_credit;
            }
        }
    }

    /// Play a body/mind rite if `rite` belongs to `sm-spell-body`. Returns
    /// `Ok(true)` when handled, `Ok(false)` when another module owns it.
    pub(super) fn perform_body_rite(
        &mut self,
        rite: &Rite,
        spell: &Spell,
        cast: SpellPreview,
        power: i32,
        cells: &[Point],
    ) -> Result<bool> {
        if !self.in_wave(gates::SM_SPELL_BODY) {
            return Ok(false);
        }
        let duration_moves = spell.duration_moves(cast.level);
        let duration_seconds =
            (duration_moves / u64::from(MOVES_PER_TURN)).min(i32::MAX as u64) as i32;
        match rite {
            Rite::Vomit => {
                for &at in cells {
                    if matches!(self.occupant(at), Some(Occupant::Caster)) {
                        if let Some(needs) = &mut self.needs {
                            needs.vomit();
                        }
                        self.vomit_drugs();
                    }
                }
            }
            Rite::Moves => {
                for &at in cells {
                    match self.occupant(at) {
                        Some(Occupant::Monster(index)) => {
                            if power >= 0 {
                                let max_credit = self.monster_credit_ceiling(index);
                                let gain = u64::from(power as u32)
                                    .saturating_mul(u64::from(MOVES_PER_TURN));
                                let m = &mut self.zombies[index];
                                m.earn_moves(gain);
                                if m.credit > max_credit {
                                    m.credit = max_credit;
                                }
                            } else {
                                self.zombies[index].charge_moves(power.unsigned_abs());
                            }
                        }
                        Some(Occupant::Caster) => {
                            // Negative mod_moves spends turns; positive caster credit
                            // is banked and spent before advancing monotonic `elapsed_moves`.
                            if power < 0 {
                                self.advance_time(power.unsigned_abs())?;
                            } else if power > 0 && self.in_wave(gates::MAGIC_CASTER_BONUS_MOVES) {
                                self.credit_magic_bonus_moves(power as u32);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Rite::Morale(kind) => {
                for &at in cells {
                    if matches!(self.occupant(at), Some(Occupant::Caster))
                        && self.elapsed_moves > 0
                        && duration_seconds > 0
                    {
                        let gain = MoraleGain {
                            kind,
                            subject: MoraleSubject::None,
                            bonus: power,
                            max: 0,
                            lasts: duration_seconds,
                            fades: duration_seconds / 10,
                            capped: false,
                        };
                        self.add_morale(&gain)?;
                    }
                }
            }
            Rite::Flashbang { spares_caster } => {
                self.flashbang(
                    cast.target,
                    Flash {
                        spares_survivor: *spares_caster,
                    },
                    self.elapsed_moves,
                    self.elapsed_moves,
                );
            }
            Rite::Charm => {
                const MAX_CHARM_SECONDS: u64 = 24 * 3600;
                let clamped = duration_moves.min(MAX_CHARM_SECONDS * u64::from(MOVES_PER_TURN));
                if clamped == 0 {
                    return Ok(true);
                }
                for &at in cells {
                    if let Some(Occupant::Monster(index)) = self.occupant(at) {
                        let m = &mut self.zombies[index];
                        let imported = m
                            .native
                            .as_ref()
                            .and_then(|n| n.temporary_friendship)
                            .is_some()
                            || m.offspring.and_then(|o| o.truce()).is_some();
                        if m.hp > 0
                            && m.attitude(self.player) != MonsterAttitude::Friend
                            && !m.bn_friendly()
                            && !m.tamed_by_feeding()
                            && !m.electronic()
                            && !m.is_hallucination()
                            && m.summon.is_none()
                            && m.mission_pet.is_none()
                            && !imported
                            && i32::from(m.hp) <= power
                        {
                            let end = self.elapsed_moves.saturating_add(clamped);
                            m.timers.friendly_until =
                                Some(m.timers.friendly_until.map_or(end, |old| old.max(end)));
                        }
                    }
                }
            }
            Rite::Mutate(mode) => {
                for &at in cells {
                    if !matches!(self.occupant(at), Some(Occupant::Caster)) {
                        continue;
                    }
                    let roll = self
                        .magic
                        .as_mut()
                        .map(|m| m.rolls.below(10_000) as i32 + 1)
                        .unwrap_or(10_000);
                    if power < roll {
                        continue;
                    }
                    if self.mutation_progression() {
                        if self.in_wave(gates::ITEMS_SPELL_TARGETS) {
                            self.marloss_mutation(crate::world::mutations::MarlossOp::Spell(
                                spell.id.clone(),
                            ));
                            continue;
                        }
                        match mode {
                            RiteMutation::Random => self.mutate_by_spell(Some("ANY"), None, false),
                            RiteMutation::Trait(id) => self.mutate_by_spell(None, Some(id), false),
                            RiteMutation::Category { id, threshold } => {
                                self.mutate_by_spell(Some(id.as_str()), None, *threshold)
                            }
                        }
                    }
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
