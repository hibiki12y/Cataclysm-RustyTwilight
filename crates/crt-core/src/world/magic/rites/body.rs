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
                            let m = &mut self.zombies[index];
                            if power >= 0 {
                                m.credit = m.credit.saturating_add(power as u64);
                            } else {
                                m.credit = m.credit.saturating_sub((-power) as u64);
                            }
                        }
                        Some(Occupant::Caster) => {
                            // Negative mod_moves spends turns; positive caster credit
                            // cannot rewind monotonic `elapsed_moves`.
                            if power < 0 {
                                self.advance_time((-power) as u32)?;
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
                for &at in cells {
                    if let Some(Occupant::Monster(index)) = self.occupant(at) {
                        let m = &mut self.zombies[index];
                        if m.hp > 0
                            && m.attitude(self.player) != MonsterAttitude::Friend
                            && i32::from(m.hp) <= power
                        {
                            m.timers.friendly_until =
                                Some(self.elapsed_moves.saturating_add(duration_moves));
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
