//! Survivor fire rules (`sm-ablaze`, BN `src/player_hardcoded_effects.cpp`:
//! `eff_fun_onfire`, `src/character_turn.cpp`: rolling/dousing flames,
//! `src/game.cpp`: extinguishing in water, `src/character.cpp:9819`: burning
//! outermost worn clothing on heat damage).
//!
//! Per-part `onfire` is stored in the timed-effect schedule (`ailments`) so
//! released saves stay unchanged and earlier-wave saves cannot carry it.
//! Gated strictly on `gates::SM_ABLAZE`.

use anyhow::{ensure, Result};

use super::World;
use crate::{gates, random::Random, BodyPart, Dose, FieldKind};

const ONFIRE: &str = "onfire";
const DOWNED: &str = "downed";
const STANDING_DOUSE_SECONDS: u32 = 5;
const ROLL_THRESHOLD_SECONDS: u32 = 3;
const DOWNED_SECONDS: u32 = 2;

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

    /// Chance-based ignition from direct heat damage on `part`, seeded
    /// deterministically by the caller.
    pub fn maybe_ignite_from_heat(
        &mut self,
        part: BodyPart,
        heat_damage: u32,
        seed: u64,
    ) -> Result<bool> {
        self.check_ablaze_wave()?;
        if heat_damage == 0 {
            return Ok(false);
        }
        let mut rolls = Random(seed);
        // Higher heat damage increases ignition probability smoothly toward 1.
        if rolls.below(u64::from(heat_damage) + 20) >= u64::from(heat_damage) {
            return Ok(false);
        }
        let turns = 3 + rolls.below(8) as u32;
        self.ignite_part(part, turns)?;
        Ok(true)
    }

    /// Beat or roll out flames for one turn (BN `src/character_turn.cpp:1186`).
    /// Standing removes `5s` per burning part and drops the survivor (`downed`)
    /// when fire remains (`remaining_after > 3`) and the current tile is not
    /// on fire; rolling removes `dur / 2 + 2` per burning part. Returns total
    /// seconds removed.
    pub fn douse_flames_turn(&mut self, rolling: bool) -> Result<u32> {
        self.check_ablaze_wave()?;
        let mut remaining_after = 0_u32;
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
            if removed >= left {
                let _ = self.end_effect(ONFIRE, Some(part.id()))?;
                total_removed = total_removed.saturating_add(left);
            } else {
                let next_left = left - removed;
                let _ = self.end_effect(ONFIRE, Some(part.id()))?;
                self.ignite_part(part, next_left)?;
                remaining_after = remaining_after.saturating_add(next_left);
                total_removed = total_removed.saturating_add(removed);
            }
        }
        let on_fire_tile = self.field_at(self.player, FieldKind::Fire) > 0;
        if !rolling && remaining_after > ROLL_THRESHOLD_SECONDS && !on_fire_tile {
            let _ = self.take_dose(Dose {
                id: DOWNED,
                seconds: DOWNED_SECONDS,
                part: None,
                intensity: 0,
            });
        }
        Ok(total_removed)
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

    /// Burn the outermost worn garment covering `part` after `heat_damage >= 1`
    /// (BN `src/character.cpp:9819-9827`). Returns fuel turns added to `onfire`.
    pub fn burn_outer_clothing(&mut self, part: BodyPart, heat_damage: u32) -> Result<u32> {
        self.check_ablaze_wave()?;
        if heat_damage == 0 {
            return Ok(0);
        }
        let outer = self
            .worn_armor_ids()
            .filter_map(|id| {
                let kind = self.instance(id)?.kind;
                self.armor_stats(kind)
                    .is_some_and(|a| a.covers(part))
                    .then_some((id, kind))
            })
            .max_by_key(|&(_, kind)| self.armor_profile(kind).map(|p| p.layer));
        let Some((garment_id, kind)) = outer else {
            return Ok(0);
        };
        let flammable = self.item_definition(kind).is_some_and(|def| {
            def.materials.iter().any(|m| {
                matches!(
                    m.as_str(),
                    "cotton" | "wool" | "paper" | "leather" | "wood" | "plastic" | "fur" | "felt"
                )
            })
        });
        if !flammable {
            return Ok(0);
        }
        let fuel_turns = (heat_damage / 5).max(1);
        let next_turns = self.part_on_fire(part).unwrap_or(0).max(fuel_turns + 1);
        let _ = self.end_effect(ONFIRE, Some(part.id()))?;
        self.ignite_part(part, next_turns)?;
        if heat_damage >= 10 && !self.holds_items(garment_id) && self.contents(garment_id).is_none()
        {
            self.dismiss_item(garment_id);
        }
        Ok(fuel_turns)
    }
}
