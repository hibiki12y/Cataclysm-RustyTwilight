//! Survivor fire rules (`sm-ablaze`, BN `src/player_hardcoded_effects.cpp`:
//! `eff_fun_onfire`, `src/creature.cpp`: ignition by heat,
//! `src/character_turn.cpp`: rolling/dousing flames, `src/game.cpp`:
//! extinguishing in water, `src/character.cpp`: burning of the outermost
//! worn clothing on heat damage).
//!
//! Per-part `onfire` is stored in the timed-effect schedule (`ailments`) so
//! released saves stay unchanged and earlier-wave saves cannot carry it.
//! Gated strictly on `gates::SM_ABLAZE`.

use anyhow::{ensure, Result};

use super::environment::roll_remainder;
use super::World;
use crate::{
    gates, random::Random, BodyPart, CombatCondition, DamageType, DamageUnit, Dose,
    EnvironmentalHarm, FieldKind, Item,
};

const ONFIRE: &str = "onfire";
const DOWNED: &str = "downed";
const STANDING_DOUSE_SECONDS: u32 = 5;
const ROLL_THRESHOLD_SECONDS: u32 = 3;
const DOWNED_SECONDS: u16 = 2;
/// BN `onfire` int_dur_factor.
const ONFIRE_STEP: u32 = 5;
/// BN `fire_data frd{ 2 }`.
const GARMENT_FIRE: u8 = 2;
const SECOND: u64 = crate::MOVES_PER_TURN as u64;

impl World<'_> {
    fn check_ablaze_wave(&self) -> Result<()> {
        ensure!(
            self.in_wave(gates::SM_ABLAZE),
            "ablaze rules are not active in this world"
        );
        Ok(())
    }

    /// Remaining `onfire` seconds on `part`, if burning.
    pub fn part_on_fire(&self, part: BodyPart) -> Option<u32> {
        self.part_effect_remaining(ONFIRE, part.id())
    }

    /// True if any main body part is currently on fire.
    pub fn on_fire(&self) -> bool {
        BodyPart::MAIN
            .into_iter()
            .any(|part| self.part_on_fire(part).is_some())
    }

    /// Set `part` on fire for `seconds` (reusing the timed-effect schedule).
    pub fn ignite_part(&mut self, part: BodyPart, seconds: u32) -> Result<()> {
        self.check_ablaze_wave()?;
        if seconds == 0 {
            return Ok(());
        }
        self.take_dose(Dose {
            id: ONFIRE,
            seconds,
            part: Some(part.id()),
            intensity: 0,
        })?;
        Ok(())
    }

    /// BN `Creature::deal_damage_handle_type`, `DT_HEAT`: a hot blow sets the
    /// part alight with a chance of the damage in a hundred, for 1 to 3 s.
    pub fn maybe_ignite_from_heat(
        &mut self,
        part: BodyPart,
        heat_damage: u32,
        seed: u64,
    ) -> Result<bool> {
        self.check_ablaze_wave()?;
        self.ignite_by_heat(part, heat_damage, &mut Random(seed))
    }

    fn ignite_by_heat(&mut self, part: BodyPart, damage: u32, rolls: &mut Random) -> Result<bool> {
        // BN rng( 0, 100 ) has both ends.
        if damage == 0 || rolls.below(101) >= u64::from(damage) {
            return Ok(false);
        }
        let turns = 1 + rolls.below(3) as u32;
        self.ignite_part(part, turns)?;
        Ok(true)
    }

    /// Whether flames can reach the survivor in this world.
    fn flammable(&self) -> bool {
        self.in_wave(gates::SM_ABLAZE) && self.ailments_enabled() && self.hp > 0
    }

    /// Heat got through to `part`. Without dice of its own the draw comes
    /// from those of the armor, which only heat spends here.
    pub(super) fn heat_landed(&mut self, part: BodyPart, dealt: u16, rolls: Option<&mut Random>) {
        if dealt == 0 || !self.flammable() {
            return;
        }
        let dealt = u32::from(dealt);
        let lit = if let Some(rolls) = rolls {
            self.ignite_by_heat(part, dealt, rolls)
        } else {
            let mut rolls = self.combat_state().armor;
            let lit = self.ignite_by_heat(part, dealt, &mut rolls);
            self.combat_state().armor = rolls;
            lit
        };
        debug_assert!(lit.is_ok(), "{lit:?}");
    }

    /// BN `Character::absorb_hit`: burning clothing feeds the flames on the
    /// part for one turn more than the fuel that it gave off.
    pub(super) fn catch_fire(&mut self, part: BodyPart, fuel: u32) {
        if fuel == 0 || !self.flammable() {
            return;
        }
        let lit = self.ignite_part(part, fuel + 1);
        debug_assert!(lit.is_ok(), "{lit:?}");
    }

    /// BN `item::burn` with a fire of strength 2 on a worn garment.
    pub(super) fn burn_garment(&mut self, id: u64, item: Item, rolls: &mut Random) -> Burnt {
        let kept = Burnt {
            fuel: 0,
            destroyed: false,
        };
        if !self.in_wave(gates::SM_ABLAZE) {
            return kept;
        }
        let data = self.map.catalog();
        let Some(def) = data.definition_for_item(item) else {
            return kept;
        };
        let heat = data.scorch(def, GARMENT_FIRE, false);
        let fuel = roll_remainder(f64::from(heat.fuel), rolls).clamp(0, 1_000) as u32;
        let added = roll_remainder(f64::from(heat.burn), rolls).clamp(0, 1_000) as u32;
        if added == 0 {
            return Burnt { fuel, ..kept };
        }
        let burnt = self.burnt(id).saturating_add(added);
        // An animal inside must get out before the garment can go.
        let destroyed =
            u64::from(burnt) >= data.burn_limit(def) && self.release_before_breaking(id);
        if destroyed {
            self.destroy_armor(id);
        } else {
            // A conjured garment takes no record.
            let _ = self.update_item_state(id, |state| state.burnt = burnt);
        }
        Burnt { fuel, destroyed }
    }

    /// The flames on `part` in the second that ends at `second`.
    fn burning_at(&self, part: BodyPart, second: u64) -> Option<u32> {
        self.part_effect_during(ONFIRE, part.id(), second)
    }

    /// BN `eff_fun_onfire`: every turn each burning part takes heat of its
    /// intensity to twice that, through the clothing.
    pub(super) fn advance_ablaze(&mut self, start: u64) {
        if !self.flammable() || !self.combat_enabled() {
            return;
        }
        for second in start / SECOND + 1..=self.elapsed_moves / SECOND {
            for part in BodyPart::MAIN {
                if self.hp == 0 {
                    return;
                }
                let Some(left) = self.burning_at(part, second) else {
                    continue;
                };
                let intensity = (left / ONFIRE_STEP + 1).min(3);
                let amount =
                    intensity + self.combat_state().rolls.below(u64::from(intensity) + 1) as u32;
                self.burn_survivor(part, amount as u16);
            }
        }
    }

    fn burn_survivor(&mut self, part: BodyPart, amount: u16) {
        let mut unit = DamageUnit {
            kind: DamageType::Heat,
            amount,
            penetration: 0,
        };
        let worn = self.protect(part, &mut unit, None, 100);
        self.body_protect(part.into(), part, &mut unit, worn.left);
        let lost = unit
            .amount
            .min(self.injuries().expect("combat").part(part).hp);
        if lost == 0 {
            return;
        }
        if self.environment.is_some() {
            self.take_harm(part, EnvironmentalHarm::Heat, unit.amount);
        } else {
            self.receive_units(part, [(DamageType::Heat, unit.amount)], false);
        }
        self.heat_landed(part, lost, None);
    }

    /// Beat or roll out flames for one turn (BN `character_turn.cpp`, the
    /// pause of a burning character). Standing removes 5 s from each burning
    /// part, rolling on the ground half of it and 2 s. With more than 3 s of
    /// flames before the turn and no fire underfoot, the survivor then drops
    /// down to roll. Returns the seconds that went out.
    pub fn douse_flames_turn(&mut self, rolling: bool) -> Result<u32> {
        self.check_ablaze_wave()?;
        let mut total_left = 0_u32;
        let mut total_removed = 0_u32;
        for part in BodyPart::MAIN {
            let Some(left) = self.part_on_fire(part) else {
                continue;
            };
            let removed = if rolling {
                left / 2 + 2
            } else {
                STANDING_DOUSE_SECONDS
            };
            total_left = total_left.saturating_add(left);
            total_removed = total_removed.saturating_add(removed.min(left));
            let _ = self.end_effect(ONFIRE, Some(part.id()))?;
            if removed < left {
                self.ignite_part(part, left - removed)?;
            }
        }
        let on_fire_tile = self.field_at(self.player, FieldKind::Fire) > 0;
        if total_left > ROLL_THRESHOLD_SECONDS && !on_fire_tile {
            if self.combat_effects_enabled() {
                let now = self.elapsed_moves;
                self.inflict_if_active(CombatCondition::Downed, now, DOWNED_SECONDS);
            } else {
                let _ = self.take_dose(Dose {
                    id: DOWNED,
                    seconds: u32::from(DOWNED_SECONDS),
                    part: None,
                    intensity: 0,
                });
            }
        }
        Ok(total_removed)
    }

    /// A wait of a burning survivor works on the flames.
    pub(super) fn beat_out_flames(&mut self) {
        if !self.flammable() || !self.on_fire() {
            return;
        }
        let rolling = self.knocked_down();
        let out = self.douse_flames_turn(rolling);
        debug_assert!(out.is_ok(), "{out:?}");
    }

    /// Water puts out a survivor who walks or swims into it.
    pub(super) fn douse_in_water(&mut self) {
        if !self.flammable() || !self.on_fire() {
            return;
        }
        let out = self.extinguish_in_water();
        debug_assert!(out.is_ok(), "{out:?}");
    }

    /// Immediately extinguish all `onfire` effects if the survivor stands on
    /// water (BN `src/game.cpp`). Returns `true` if any fire was extinguished.
    pub fn extinguish_in_water(&mut self) -> Result<bool> {
        self.check_ablaze_wave()?;
        let in_water = self.map.at(self.player).is_some_and(|cell| {
            matches!(cell.terrain.id.as_str(), "t_water_sh" | "t_water_dp")
                || cell.terrain.flags.contains("SWIMMABLE")
        });
        if !in_water {
            return Ok(false);
        }
        let mut cleared = false;
        for part in BodyPart::MAIN {
            if self.end_effect(ONFIRE, Some(part.id()))? {
                cleared = true;
            }
        }
        Ok(cleared)
    }

    /// Burn the outermost worn garment covering `part` after `heat_damage >= 1`,
    /// as a hot blow does on its way through the armor. Returns the turns of
    /// fuel that it gave off, which also set the part alight.
    pub fn burn_outer_clothing(&mut self, part: BodyPart, heat_damage: u32) -> Result<u32> {
        self.check_ablaze_wave()?;
        if heat_damage == 0 {
            return Ok(0);
        }
        let shield = self.shield_side();
        let mut layers: Vec<_> = self
            .worn_armor_ids()
            .filter_map(|id| {
                let kind = self.instance(id)?.kind;
                let layer = self.armor_profile(kind)?.layer;
                self.armor_stats(kind)
                    .is_some_and(|a| a.covers_on(part, shield))
                    .then_some((id, kind, layer))
            })
            .collect();
        self.sort_by_worn_order(&mut layers, |&(id, _, layer)| (id, layer));
        let Some(&(id, kind, _)) = layers.last() else {
            return Ok(0);
        };
        let mut rolls = self.combat_state().armor;
        let burnt = self.burn_garment(id, kind, &mut rolls);
        self.combat_state().armor = rolls;
        self.catch_fire(part, burnt.fuel);
        Ok(burnt.fuel)
    }
}

/// What a garment did with one hot blow.
pub(super) struct Burnt {
    pub fuel: u32,
    pub destroyed: bool,
}
