//! Free, instant casting of enchantment-triggered fake spells (`#322`).
//! Handles `Attack`, `Heal`, `Recover`, and `Noise` even when `self.magic` is
//! `None` (vanilla stinger weapons), and delegates other supported effects to
//! `resolve_effect` when magic is enabled.

use super::{chain, Point, Random, SpellEffect, SpellEnergy, SpellReport, World};
use crate::{DamageReport, DamageUnit, MonsterAttitude};

impl World<'_> {
    #[cfg(test)]
    pub(in crate::world) fn set_mana_for_test(&mut self, mana: u32) {
        self.magic.as_mut().expect("magic").mana = mana;
    }

    pub(in crate::world) fn cast_hit_effect(
        &mut self,
        id: &str,
        level: u8,
        target: Point,
        hit_self: bool,
        rolls: &mut Random,
    ) {
        let Some(spell) = self.spell(id) else {
            return;
        };
        if !spell.supported() {
            return;
        }
        let Some(effect) = spell.effect else {
            return;
        };
        let level = level.min(spell.level_cap);
        let (lo, hi) = spell.power(level);
        let power = if lo == hi {
            lo
        } else {
            (i64::from(lo) + rolls.below((i64::from(hi) - i64::from(lo) + 1) as u64) as i64) as i32
        };
        match effect {
            SpellEffect::Attack(kind) => {
                if hit_self || target == self.player && spell.targets.contains("self") {
                    let unit = DamageUnit {
                        kind,
                        amount: power.clamp(0, 65535) as u16,
                        penetration: spell.penetration(level),
                    };
                    self.spell_harm_caster(spell, unit);
                    return;
                }
                let cast = self.child_area(spell, level, target);
                let cells = self.exact_spells().then(|| self.spell_cells(spell, cast));
                let apply_status = self.spell_progression();
                for slot in self.monster_slots() {
                    if self.hp == 0 {
                        break;
                    }
                    let Some(index) = self.monster_index(slot) else {
                        continue;
                    };
                    let m = &self.zombies[index];
                    let pos = m.position;
                    let hostile = m.attitude(self.player) == MonsterAttitude::Attack;
                    if !hostile {
                        continue;
                    }
                    let hit = match &cells {
                        Some(list) => list.contains(&pos),
                        None => self.spell_hits(spell, cast, pos),
                    };
                    if !hit {
                        continue;
                    }
                    let raw = power.clamp(0, 65535) as u16;
                    let mut unit = DamageUnit {
                        kind,
                        amount: raw,
                        penetration: spell.penetration(level),
                    };
                    if let Some(d) = self.monster_defenses(m) {
                        d.mitigate(&mut unit);
                    }
                    let row = DamageReport {
                        kind,
                        raw,
                        blocked: raw - unit.amount,
                        dealt: unit.amount.min(m.hp),
                        flared: crate::world::Flared::None,
                    };
                    let outcome =
                        self.land_blow(index, super::super::mood::Culprit::Character, |w| {
                            w.damage_monster_rows(index, u32::from(unit.amount), &[row])
                        });
                    if outcome != super::Outcome::Killed
                        && outcome != super::Outcome::Blocked
                        && apply_status
                    {
                        self.timed_spell(spell, level, Some(index));
                    }
                }
            }
            SpellEffect::Heal => {
                if hit_self || target == self.player {
                    self.heal_spell(power.unsigned_abs().min(u32::from(u16::MAX)) as u16);
                }
            }
            SpellEffect::Recover(source) => {
                if source != SpellEnergy::Mana || self.magic.is_some() {
                    self.modify_energy(source, i64::from(power));
                }
            }
            SpellEffect::Noise => {
                self.noise(target, power.clamp(1, 255) as u8, self.elapsed_moves);
            }
            _ => {
                if self.magic.is_none() {
                    return;
                }
                let mut cast = self.child_area(spell, level, target);
                cast.power = (lo, hi);
                let mut report = SpellReport {
                    cast,
                    power,
                    drawn: Vec::new(),
                    hits: Vec::new(),
                    healed: 0,
                    success: true,
                    experience: 0,
                    self_damage: 0,
                };
                let mut staged = chain::Staged::default();
                if self
                    .resolve_effect(spell, cast, power, &mut report, &mut staged)
                    .is_ok()
                {
                    if self.hp > 0 {
                        for (cid, ccast, cpower) in staged.creations {
                            if let Some(effect) = self.spell(&cid) {
                                let _ = self.cast_arcane(effect, ccast, cpower);
                            }
                        }
                        for (eid, elevel) in staged.enchantments {
                            if let Some(effect) = self.spell(&eid) {
                                self.timed_spell(effect, elevel, None);
                            }
                        }
                        if self.map.catalog().extended_spells() {
                            self.observe();
                        }
                    }
                    for (kind, cells) in staged.fields {
                        self.place_field_area(kind, cells);
                    }
                }
            }
        }
    }

    /// Periodic fake spell cast by enchantment `intermittent_activation`.
    /// Handles self-targeted `target_attack` negative-damage healing (`AEA_HEAL`)
    /// and status-effect application (`attention`, `evil`, `arcana_evil_mimic`)
    /// even without `MagicalNights` enabled, delegating other spells to
    /// [`Self::cast_hit_effect`].
    pub(in crate::world) fn cast_intermittent_effect(
        &mut self,
        id: &str,
        level: u8,
        second: u64,
        rolls: &mut Random,
    ) {
        let Some(spell) = self.spell(id) else {
            return;
        };
        let level = level.min(spell.level_cap);
        let is_self_attack = spell.row()["effect"].as_str() == Some("target_attack")
            && spell.targets.contains("self");
        if is_self_attack {
            let (lo, hi) = spell.power(level);
            let power = if lo == hi {
                lo
            } else {
                (i64::from(lo) + rolls.below((i64::from(hi) - i64::from(lo) + 1) as u64) as i64)
                    as i32
            };
            if power < 0 {
                self.heal_spell(power.unsigned_abs().min(u32::from(u16::MAX)) as u16);
            } else if power > 0 && spell.effect.is_some() {
                let Some(SpellEffect::Attack(kind)) = spell.effect else {
                    unreachable!("checked target_attack");
                };
                let unit = DamageUnit {
                    kind,
                    amount: power.clamp(0, 65535) as u16,
                    penetration: spell.penetration(level),
                };
                self.spell_harm_caster(spell, unit);
            }
            if self.hp > 0 {
                if let Some(eff_id) = spell.row()["effect_str"].as_str().filter(|s| !s.is_empty()) {
                    let (min_m, max_m) = spell.duration_span(level);
                    let turn = u64::from(crate::MOVES_PER_TURN);
                    let (min_s, max_s) = (
                        (min_m / turn).min(u64::from(u32::MAX)) as u32,
                        (max_m / turn).min(u64::from(u32::MAX)) as u32,
                    );
                    let seconds = if min_s >= max_s {
                        min_s
                    } else {
                        min_s + rolls.below(u64::from(max_s - min_s) + 1) as u32
                    };
                    if seconds > 0 {
                        if self.ailments_enabled()
                            && self
                                .map
                                .catalog()
                                .effect_rule(eff_id)
                                .is_some_and(|rule| self.in_wave(rule.wave))
                        {
                            let _ = self.dose_at(
                                crate::Dose {
                                    id: eff_id,
                                    seconds,
                                    part: None,
                                    intensity: 1,
                                },
                                second,
                            );
                        } else if self.spell_progression() && spell.supported() {
                            self.timed_spell(spell, level, None);
                        }
                    }
                }
            }
            return;
        }
        self.cast_hit_effect(id, level, self.player, true, rolls);
    }
}
