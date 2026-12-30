//! Glass and `SHATTERS` weapons break by strength and volume, emitting noise,
//! spilling contents, and cutting the wielder and struck target.
//! `HURT_WHEN_WIELDED` items cut the wielder's hand(s) with 2/3 chance.
//!
//! All draws come from a deterministic stream derived without advancing any
//! existing RNG stream, so earlier replays stay unchanged and no new state is
//! saved.

use crate::random::Random;
use crate::world::{death::KillCredit, gates, InjuryKind, WeaponWearEvent, World};
use crate::{BodyPart, ItemDefinition};

const TAG: u64 = 0x6272_6974_746c_6531;
const SHATTER_VOLUME: u8 = 70;

/// BN `item::can_shatter`: made solely of glass or carrying `SHATTERS`.
pub(super) fn can_shatter(def: &ItemDefinition) -> bool {
    def.flags.contains("SHATTERS")
        || (!def.materials.is_empty() && def.materials.iter().all(|m| m == "glass"))
}

/// Pure BN shatter odds: `rng(0, vol + 8) < vol + str_cur`.
pub(super) fn should_shatter(def: &ItemDefinition, strength: u8, rolls: &mut Random) -> bool {
    if !can_shatter(def) {
        return false;
    }
    let vol = (def.volume_ml / 250).max(0) as u64;
    let roll = rolls.below(vol.saturating_add(9)) as i64;
    roll < (vol as i64).saturating_add(i64::from(strength))
}

impl World<'_> {
    /// BN `handle_action.cpp` `smash`: glass in the hand may break on the wall
    /// or furniture that it hits. A mech strikes with its own fists.
    pub(in crate::world) fn shatter_on_terrain(&mut self) {
        if !self.in_wave(gates::ITEMS_FILL_BUCKETS) || self.hp == 0 || self.piloting_mech() {
            return;
        }
        let Some((id, kind)) = self.weapon_instance().zip(self.weapon()) else {
            return;
        };
        let Some(def) = self.item_definition(kind).filter(|def| can_shatter(def)) else {
            return;
        };
        let vol = (def.volume_ml / 250).max(0) as u64;
        let mut rolls = self.brittle_rolls(id);
        if rolls.below(vol + 4) >= vol {
            return;
        }
        self.shatter_weapon_item(id);
        self.noise(self.player, SHATTER_VOLUME, self.elapsed_moves);
        self.last_weapon_wear = Some(WeaponWearEvent {
            id,
            kind,
            destroyed: true,
        });
        let right = rolls.below(vol + 1) as u16;
        self.receive_damage(BodyPart::ArmR, right, InjuryKind::Cut);
        if vol > 20 && self.hp > 0 {
            let left = rolls.below(vol / 2 + 1) as u16;
            self.receive_damage(BodyPart::ArmL, left, InjuryKind::Cut);
        }
    }

    /// Separate deterministic stream so brittle-weapon rolls never perturb
    /// `combat`, `wear_rolls`, `hit_rolls`, or other saved streams.
    fn brittle_rolls(&self, weapon_id: u64) -> Random {
        let mut rolls = Random(self.combat.0 ^ TAG);
        for part in [self.elapsed_moves, weapon_id, u64::from(self.kills)] {
            rolls = Random(rolls.next() ^ part);
        }
        rolls
    }

    /// BN `Character::melee_special_effects` for `HURT_WHEN_WIELDED` and
    /// shattering weapons. `hit` is true when the target survived the blow.
    pub(in crate::world) fn brittle_weapon_effects(&mut self, hit: bool) {
        if !self.in_wave(gates::COMBAT_BRITTLE_WEAPONS) || !self.combat_enabled() || self.hp == 0 {
            return;
        }
        let Some(id) = self.weapon_instance() else {
            return;
        };
        let Some(kind) = self.weapon() else {
            return;
        };
        let Some(def) = self.item_definition(kind) else {
            return;
        };
        let hurts = def.flags.contains("HURT_WHEN_WIELDED");
        let shatters = can_shatter(def);
        if !hurts && !shatters {
            return;
        }
        let cutting = def.cutting;
        let vol = (def.volume_ml / 250).max(0) as u64;
        let two_handed = self.is_two_handed(id);
        let strength = self.body_strength().unwrap_or(8);
        let mut rolls = self.brittle_rolls(id);
        let cuts_hand = hurts && rolls.below(3) < 2;
        let will_shatter = shatters && should_shatter(def, strength, &mut rolls);

        if cuts_hand {
            let cut = u16::try_from(cutting.max(0)).unwrap_or(u16::MAX);
            if cut > 0 {
                self.receive_damage(BodyPart::ArmR, cut, InjuryKind::Cut);
                if two_handed && self.hp > 0 {
                    self.receive_damage(BodyPart::ArmL, cut, InjuryKind::Cut);
                }
            }
        }

        if self.hp > 0 && will_shatter {
            self.noise(self.player, SHATTER_VOLUME, self.elapsed_moves);
            self.shatter_weapon_item(id);
            self.last_weapon_wear = Some(WeaponWearEvent {
                id,
                kind,
                destroyed: true,
            });
            let cut_r = rolls.below(vol.saturating_mul(2).saturating_add(1)) as u16;
            if cut_r > 0 {
                self.receive_damage(BodyPart::ArmR, cut_r, InjuryKind::Cut);
            }
            if two_handed && self.hp > 0 {
                let cut_l = rolls.below(vol.saturating_mul(2).saturating_add(1)) as u16;
                if cut_l > 0 {
                    self.receive_damage(BodyPart::ArmL, cut_l, InjuryKind::Cut);
                }
            }
            if hit && self.hp > 0 {
                let extra_max = 5_u64.saturating_add((vol as f64 * 1.5) as u64);
                let extra = rolls.below(extra_max.saturating_add(1)) as u32;
                if extra > 0 {
                    if let Some(target_kind) = self.last_target {
                        let reach = u16::from(self.reach().max(1));
                        if let Some(index) = self
                            .zombies
                            .iter()
                            .enumerate()
                            .filter(|(_, m)| {
                                m.kind == target_kind
                                    && self.distance_to(self.player, m.position) <= reach
                            })
                            .min_by_key(|(_, m)| {
                                (self.distance_to(self.player, m.position), m.spawn_index)
                            })
                            .map(|(i, _)| i)
                        {
                            let mut blasts = Default::default();
                            self.hit_in(index, extra, KillCredit::Survivor, &mut blasts);
                            blasts.resolve(self);
                        }
                    }
                }
            }
        }
    }
}
