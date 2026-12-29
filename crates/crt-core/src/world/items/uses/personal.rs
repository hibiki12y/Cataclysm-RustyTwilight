//! Personal care & utility tools (`misc-surface-tools`, BN `src/iuse.cpp`):
//! `TOWEL` and `BLOOD_DRAW`.
//!
//! `HAIRKIT` is intentionally left to `sm-hygiene` (`S13`) per `packages.json`
//! `review_notes`. Gated strictly on `gates::MISC_SURFACE_TOOLS`.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::world::{Corpse, World};
use crate::{gates, CombatCondition, MOVES_PER_TURN};

const TOWEL_BASE_MOVES: u32 = 50;
/// BN dries a wet towel in 30 minutes.
const TOWEL_WET_SECONDS: u32 = 30 * 60;
const BLOOD_DRAW_MOVES: u32 = MOVES_PER_TURN;
const BLOOD_ID: &str = "blood";
const ACID_ID: &str = "acid";
/// 10 nutrition of BN in kilocalories.
const OWN_BLOOD_KCAL: i32 = 87;
const OWN_BLOOD_THIRST: i32 = 10;
const OWN_BLOOD_PAIN: u16 = 3;

/// What the kit drew.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BloodDraw {
    pub from_corpse: bool,
    pub acid: bool,
    /// The body has no more.
    pub drained: bool,
    /// Acidic blood damaged the kit.
    pub damaged: bool,
    /// Acidic blood destroyed the kit, and nothing was kept.
    pub melted: bool,
}

/// Outcome of using a towel (`src/iuse.cpp:5236`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TowelOutcome {
    /// Towel already has the `WET` flag and cannot absorb more.
    AlreadyWet,
    /// Cleared one or more of `slimed`, `boomered`, `glowing`.
    CleanedEffects,
    /// Dried body wetness (`wetness` reset to 0).
    Dried,
    /// Nothing to clean or dry.
    AlreadyDry,
}

impl World<'_> {
    /// Use a towel to clean off `slimed`/`boomered`/`glowing` or dry body
    /// wetness (BN `iuse::towel_common`). Spends `50 * mult` moves. A towel
    /// that dried a body is dry again after 30 minutes.
    pub fn use_towel(&mut self, id: u64) -> Result<TowelOutcome> {
        ensure!(
            self.in_wave(gates::MISC_SURFACE_TOOLS),
            "surface tool rules are not active in this world"
        );
        let item = self
            .instance(id)
            .filter(|it| it.position.is_none())
            .context("towel must be carried")?;
        let def = self.item_definition(item.kind).context("unknown towel")?;
        ensure!(
            def.use_actions.contains("TOWEL"),
            "item cannot be used as a towel"
        );
        if self.care_denial(id, "TOWEL").is_some() {
            return Ok(TowelOutcome::AlreadyWet);
        }
        let mut next = self.clone();
        let mut mult = 0_u32;
        if next.ailments_enabled() {
            for effect in ["slimed", "boomered", "glowing"] {
                if next.end_effect(effect, None).unwrap_or(false) {
                    mult += 1;
                }
            }
        }
        // Bile and goo that a monster threw have clocks of their own.
        if next.in_wave(gates::SM_FOOD_ACTIONS) {
            for coat in [CombatCondition::Blinded, CombatCondition::Glowing] {
                mult += u32::from(next.wash_off(coat));
            }
        }
        if mult > 0 {
            if let Some(soiled) = next.map.catalog().item_kind("towel_soiled") {
                next.retype(id, soiled);
                // BN flags it WET with no time left, so it is clean again
                // on the next turn (`item::process_wet`).
                next.set_item_counter(id, Some(1));
            }
            next.work(next.elapsed_cost(TOWEL_BASE_MOVES * mult))?;
            *self = next;
            return Ok(TowelOutcome::CleanedEffects);
        }
        if next.dry_body() {
            if let Some(wet) = next.map.catalog().item_kind("towel_wet") {
                next.retype(id, wet);
                next.set_item_counter(id, Some(TOWEL_WET_SECONDS));
            }
            next.work(next.elapsed_cost(TOWEL_BASE_MOVES))?;
            *self = next;
            return Ok(TowelOutcome::Dried);
        }
        Ok(TowelOutcome::AlreadyDry)
    }

    /// Draw blood into the empty test tube of the kit: from the body on the
    /// survivor's square, or else the survivor's own (BN `iuse::blood_draw`).
    pub fn draw_blood(&mut self, tool_id: u64, from_corpse: bool) -> Result<BloodDraw> {
        ensure!(
            self.in_wave(gates::MISC_SURFACE_TOOLS),
            "surface tool rules are not active in this world"
        );
        let tool = self
            .instance(tool_id)
            .filter(|it| it.position.is_none())
            .context("blood draw kit must be carried")?;
        ensure!(
            self.item_definition(tool.kind)
                .is_some_and(|def| def.use_actions.contains("BLOOD_DRAW")),
            "item cannot be used to draw blood"
        );
        ensure!(
            self.care_denial(tool_id, "BLOOD_DRAW").is_none(),
            "the kit cannot be used now"
        );
        let mut next = self.clone();
        let (item, mut report) = if from_corpse {
            let slot = next
                .bleedable_body()
                .context("no body here with blood left")?;
            let drawn = next.draw_body_blood(slot)?;
            let report = BloodDraw {
                from_corpse: true,
                acid: drawn.acid,
                drained: drawn.drained,
                damaged: false,
                melted: false,
            };
            let item = if drawn.acid {
                ACID_ID.to_owned()
            } else {
                drawn.item
            };
            (item, report)
        } else {
            // BN takes 10 nutrition, 10 thirst and 3 pain.
            if let Some(needs) = &mut next.needs {
                needs.charge_needs(OWN_BLOOD_KCAL, OWN_BLOOD_THIRST, 0);
            }
            if next.injuries.is_some() {
                next.add_pain(OWN_BLOOD_PAIN);
            }
            let report = BloodDraw {
                from_corpse: false,
                acid: false,
                drained: false,
                damaged: false,
                melted: false,
            };
            (BLOOD_ID.to_owned(), report)
        };
        let blood = next
            .map
            .catalog()
            .item_kind(&item)
            .context("missing blood item")?;
        // BN: one time in three the acid damages the kit (`inc_damage`).
        if report.acid && next.wear_rolls.below(3) == 0 {
            report.melted = next.sewing_damage(tool_id)?;
            report.damaged = !report.melted;
        }
        if !report.melted {
            next.fill_empty_vessel(tool_id, blood, 1)?;
        }
        next.work(next.elapsed_cost(BLOOD_DRAW_MOVES))?;
        *self = next;
        Ok(report)
    }

    /// The body here that the kit can draw from.
    pub fn blood_corpse(&self) -> Option<&Corpse> {
        let slot = self.bleedable_body()?;
        self.corpses().find(|body| body.slot == slot)
    }

    /// Whether the kit can draw from a body here.
    pub fn can_draw_corpse_blood(&self) -> bool {
        self.blood_corpse().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Point, Survivor, Wave};

    /// A towel that dried a body is wet and refuses, and BN makes it dry again
    /// after 30 minutes. The test wets the survivor, dries them and waits.
    #[test]
    fn a_wet_towel_dries_in_half_an_hour() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load_for_mission(&root).unwrap();
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows": ["..."], "fill_ter": "t_floor"}))
                .unwrap();
        let at = Point { x: 0, y: 0 };
        let mut w = World::new(spec.build(&data).unwrap(), at).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::default(), 1).unwrap();
        let kind = data.item_kind("towel").unwrap();
        let towel = w.give_starting_item(kind).unwrap();
        w.environment.as_mut().expect("on").exposure.wetness = 100;

        assert_eq!(w.use_towel(towel).unwrap(), TowelOutcome::Dried);
        let name = |w: &World| w.item_id(w.instance(towel).unwrap().kind).to_owned();
        assert_eq!(name(&w), "towel_wet");
        assert_eq!(w.use_towel(towel).unwrap(), TowelOutcome::AlreadyWet);
        w.advance_time(29 * 60 * MOVES_PER_TURN).unwrap();
        assert_eq!(name(&w), "towel_wet");
        w.advance_time(2 * 60 * MOVES_PER_TURN).unwrap();
        assert_eq!(name(&w), "towel");
    }
}
