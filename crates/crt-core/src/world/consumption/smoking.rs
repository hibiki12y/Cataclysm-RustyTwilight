//! One burning cigarette or joint, tracked as its end clock instead of an
//! active inventory item (`item::process_litcig` in BN).

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::drugs::DoseNote;
use crate::{
    random::Random,
    world::{features::subsystem::Subsystem, gates, World, MOVES_PER_TURN},
    FieldKind, Point, UseRule,
};

const SECOND: u64 = MOVES_PER_TURN as u64;
/// Longest burning duration in `data/json` (`blunt_lit` / `cigar_lit` = 12 m).
const MAX_SECONDS: u64 = 720;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Smoke {
    pub(super) lit: String,
    /// Elapsed game second at which the smoke burns out.
    pub(super) ends: u64,
    rolls: Random,
}

impl Smoke {
    pub(super) fn new(lit: String, ends: u64, seed: u64) -> Self {
        Self {
            lit,
            ends,
            rolls: Random(seed),
        }
    }

    pub(super) fn lit_id(&self) -> &str {
        &self.lit
    }

    pub(super) fn ends(&self) -> u64 {
        self.ends
    }
}

fn transform_target(world: &World<'_>, lit_id: &str) -> Option<String> {
    let kind = world.map.catalog().item_kind(lit_id)?;
    let uses = world.uses_of(kind)?;
    uses.values().find_map(|action| match &action.rule {
        UseRule::Transform(rule) => Some(rule.target.clone()),
        _ => None,
    })
}

fn puff_seconds(world: &World<'_>) -> u32 {
    if world.has_mutation("TOLERANCE") {
        7
    } else if world.has_mutation("LIGHTWEIGHT") {
        30
    } else {
        15
    }
}

fn finish_smoke(world: &mut World<'_>, smoke: &Smoke, second: u64, last_puff: bool) {
    let data = world.map.catalog();
    let Some(lit_kind) = data.item_kind(&smoke.lit) else {
        return;
    };
    let flags = world.item_definition(lit_kind).map(|d| &d.flags);
    let marijuana = flags.is_some_and(|f| f.contains("MARIJUANA"));
    if last_puff && marijuana {
        world.dose_effect_at("weed_high", 60, None, second);
        let mut rolls = smoke.rolls;
        let dx = rolls.below(3) as i16 - 1;
        let dy = rolls.below(3) as i16 - 1;
        if let (Some(x), Some(y)) = (
            world.player.x.checked_add_signed(dx),
            world.player.y.checked_add_signed(dy),
        ) {
            let _ = world.add_field(Point { x, y }, FieldKind::Weedsmoke, 2);
        }
    }
    if let Some(target_id) = transform_target(world, &smoke.lit) {
        if let Some(target_kind) = world.map.catalog().item_kind(&target_id) {
            let dangerous = world.dangerous_pickups;
            let fits = world.can_lift(target_kind, 1, dangerous)
                && world.can_store(target_kind, 1, dangerous);
            let pos = (!fits && world.can_drop_at(world.player)).then_some(world.player);
            if pos.is_some() || fits {
                let _ = world.insert_items(target_kind, 1, pos);
            }
        }
    }
    world.push_dose_note(DoseNote::FinishedSmoke(lit_kind));
}

impl Subsystem for Smoke {
    fn wave() -> u16 {
        gates::SM_DRUGS
    }

    fn due(&self) -> Option<u64> {
        Some(self.ends * SECOND)
    }

    fn pass(world: &mut World<'_>, start: u64) {
        if world.features.smoke.is_none() {
            return;
        }
        let end = world.elapsed_moves / SECOND;
        for second in start / SECOND + 1..=end {
            let Some(mut smoke) = world.features.smoke.take() else {
                return;
            };
            let stop = world.hp == 0
                || world.oxygen().is_some()
                || world.needs().is_some_and(|n| n.sleeping)
                || world.passed_out();
            if stop {
                finish_smoke(world, &smoke, second, false);
                return;
            }
            if smoke.rolls.below(10) == 0 {
                let dur = puff_seconds(world);
                let flags = world
                    .map
                    .catalog()
                    .item_kind(&smoke.lit)
                    .and_then(|k| world.item_definition(k))
                    .map(|d| &d.flags);
                let tobacco = flags.is_some_and(|f| f.contains("TOBACCO"));
                let marijuana = flags.is_some_and(|f| f.contains("MARIJUANA"));
                if tobacco {
                    world.dose_effect_at("cig", dur, None, second);
                }
                if marijuana {
                    world.dose_effect_at("weed_high", dur, None, second);
                }
            }
            if second >= smoke.ends {
                finish_smoke(world, &smoke, second, true);
                return;
            }
            world.features.smoke = Some(smoke);
        }
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        let now = world.elapsed_moves / SECOND;
        let kind = world
            .map
            .catalog()
            .item_kind(&self.lit)
            .filter(|&k| {
                world
                    .item_definition(k)
                    .is_some_and(|d| d.flags.contains("LITCIG"))
            })
            .ok_or_else(|| anyhow::anyhow!("unknown or unlit smoke item {}", self.lit))?;
        ensure!(
            transform_target(world, world.item_id(kind)).is_some(),
            "smoke item {} has no transform target",
            self.lit
        );
        ensure!(
            self.ends > now && self.ends <= now + MAX_SECONDS,
            "smoke end time {} out of range at {now}",
            self.ends
        );
        Ok(())
    }
}

impl World<'_> {
    pub fn smoking(&self) -> Option<(&str, u64)> {
        let smoke = self.features.smoke.as_deref()?;
        let now = self.elapsed_moves / SECOND;
        Some((smoke.lit_id(), smoke.ends().saturating_sub(now)))
    }
}
