//! Zombifying and scorching corpses (`gates::COMBAT_ZOMBIFIED_CORPSES`, BN
//! `item::process_corpse` and `item::burn`).
//!
//! - Whole (unpulped) corpses with `zombify_into` turn into that species once
//!   rotten, subtracting the old species' shelf life from their rot clock.
//!   If the new species has `REVIVES`, the ordinary revival timer applies.
//! - Any corpse (whole or pulped) with `burn_into` turns into that species
//!   when `burnt + burn_added > def.hp`, resetting `burnt` and rot age to 0.
//! - Otherwise `burn_added` accumulates in `burnt`; once
//!   `burnt >= (volume_ml / 250) * 3` the corpse is consumed.

use super::{
    births::{BodyCause, BodyEffect},
    Corpse, Lifecycle, World,
};
use crate::world::{environment::roll_remainder, gates};
use crate::{random::Random, Catalog, Point};
use anyhow::{Context, Result};

/// BN `units::legacy_volume_factor`: 250 ml.
const LEGACY_VOLUME_ML: u64 = 250;

pub(super) fn no_burn(value: &u32) -> bool {
    *value == 0
}

/// Outcome of applying fire damage to a corpse.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BurnResult {
    Unchanged,
    Turned,
    Consumed,
}

/// Whole rotten corpse turns into its `zombify_into` species.
pub(super) static ZOMBIFY: BodyCause = BodyCause {
    name: "zombify",
    wave: gates::COMBAT_ZOMBIFIED_CORPSES,
    effect: BodyEffect::Turns {
        into: |data, def| {
            def.traits
                .remains
                .zombify_into
                .as_deref()
                .and_then(|id| data.monster_definition(id))
        },
        restarts: false,
    },
};

/// Overheated corpse turns into its `burn_into` species (applies to pulped
/// corpses too, matching BN `item::burn`).
pub(super) static SCORCHED: BodyCause = BodyCause {
    name: "scorched",
    wave: gates::COMBAT_ZOMBIFIED_CORPSES,
    effect: BodyEffect::Turns {
        into: |data, def| {
            def.traits
                .remains
                .burn_into
                .as_deref()
                .and_then(|id| data.monster_definition(id))
        },
        restarts: true,
    },
};

/// Whether `body` should zombify now, returning the shelf life in seconds to
/// subtract from `age_seconds` if so.
pub(super) fn should_zombify(data: &crate::Catalog, body: &Corpse) -> Option<u64> {
    if body.pulped || !body.rotten() {
        return None;
    }
    let def = data.monster_definition(&body.monster)?;
    let target_id = def.traits.remains.zombify_into.as_deref()?;
    let _target = data.monster_definition(target_id)?;
    Some(data.corpse_shelf_seconds(def))
}

impl Lifecycle {
    /// Fire on a body that the BN save left on the map. It burns away but,
    /// having no record of its own, turns into nothing. `None` when the
    /// body of `slot` is not one of these.
    fn burn_body(
        &mut self,
        data: &Catalog,
        zone: &str,
        slot: usize,
        added: u32,
    ) -> Result<Option<BurnResult>> {
        let Some(area) = self.zones.get_mut(zone) else {
            return Ok(None);
        };
        if area.changed.get(&slot).is_some_and(|f| f.remains.is_some())
            || !area
                .bodies
                .iter()
                .any(|b| b.remains.as_ref().is_some_and(|c| c.slot == slot))
        {
            return Ok(None);
        }
        let area = std::sync::Arc::make_mut(area);
        let Some(body) = area
            .bodies
            .iter_mut()
            .find(|b| b.remains.as_ref().is_some_and(|c| c.slot == slot))
        else {
            return Ok(None);
        };
        let corpse = body.remains.as_mut().context("corpse already gone")?;
        let def = data
            .monster_definition(&corpse.monster)
            .context("unknown corpse")?;
        corpse.burnt = corpse.burnt.saturating_add(added);
        if u64::from(corpse.burnt) >= (def.volume_ml / LEGACY_VOLUME_ML).max(1) * 3 {
            body.remains = None;
            return Ok(Some(BurnResult::Consumed));
        }
        Ok(Some(BurnResult::Unchanged))
    }
}

impl World<'_> {
    /// Whether the zombifying and scorching corpse rules apply in this game.
    pub(in crate::world) fn zombify_corpses_enabled(&self) -> bool {
        self.in_wave(gates::COMBAT_ZOMBIFIED_CORPSES)
    }

    /// Fire of `intensity` takes the bodies on the active square `p`, as BN
    /// burns a corpse like any other item. Returns the fuel that they give.
    pub(in crate::world) fn burn_corpses_at(
        &mut self,
        p: Point,
        (intensity, contained): (u8, bool),
        rng: &mut Random,
    ) -> i64 {
        if !self.zombify_corpses_enabled() {
            return 0;
        }
        let here: Vec<_> = self
            .corpses()
            .filter(|c| c.position == p)
            .map(|c| (c.slot, c.monster.clone()))
            .collect();
        if here.is_empty() {
            return 0;
        }
        let data = self.map.catalog();
        let zone = self.active_zone().to_owned();
        let mut fuel = 0_f32;
        for (slot, monster) in here {
            let Some(def) = data.monster_definition(&monster) else {
                continue;
            };
            let heat = data.scorch_body(def, intensity, contained);
            fuel += heat.fuel;
            let added = roll_remainder(f64::from(heat.burn), rng).clamp(0, 1_000) as u32;
            if added > 0 {
                let burnt = self.burn_corpse(&zone, slot, added);
                debug_assert!(burnt.is_ok(), "{burnt:?}");
            }
        }
        fuel as i64
    }

    /// Apply `burn_added` points of fire to corpse `slot` on `zone`.
    /// Returns [`BurnResult::Turned`] when it converts to `burn_into`,
    /// [`BurnResult::Consumed`] when burnt past `3 * legacy_volume`, or
    /// [`BurnResult::Unchanged`] otherwise.
    pub fn burn_corpse(&mut self, zone: &str, slot: usize, burn_added: u32) -> Result<BurnResult> {
        anyhow::ensure!(
            self.zombify_corpses_enabled(),
            "corpse burning requires COMBAT_ZOMBIFIED_CORPSES"
        );
        let (data, now) = (self.map.catalog(), self.elapsed_moves);
        let rot_rate = self.world_options().rot_rate(3600);
        let mut life = self.lifecycle.take().context("no lifecycle")?;
        let rules = (life.corpse_rules(), life.decay_rules.is_some());
        let outcome = (|| -> Result<BurnResult> {
            if let Some(result) = life.burn_body(data, zone, slot, burn_added)? {
                return Ok(result);
            }
            let pop =
                std::sync::Arc::make_mut(life.zones.get_mut(zone).context("no corpse record")?);
            let fate = pop.changed.get_mut(&slot).context("no corpse record")?;
            let (monster, burnt) = {
                let body = fate.remains.as_ref().context("corpse already gone")?;
                (body.monster.clone(), body.burnt)
            };
            let def = data
                .monster_definition(&monster)
                .context("unknown corpse")?;
            if burnt.saturating_add(burn_added) > u32::from(def.hp)
                && def
                    .traits
                    .remains
                    .burn_into
                    .as_deref()
                    .and_then(|id| data.monster_definition(id))
                    .is_some()
            {
                fate.turn(data, rules, now, rot_rate, self.revival_wait(), &SCORCHED)?;
                if let Some(body) = &mut fate.remains {
                    body.burnt = 0;
                    if body.age_seconds.is_some() {
                        body.age_seconds = Some(0);
                        body.rot_remainder = 0;
                        fate.rots_from = now;
                    }
                }
                pop.sync_rotting_fate(slot);
                return Ok(BurnResult::Turned);
            }
            let body = fate.remains.as_mut().context("corpse already gone")?;
            body.burnt = body.burnt.saturating_add(burn_added);
            let vol_legacy = (def.volume_ml / LEGACY_VOLUME_ML).max(1);
            if u64::from(body.burnt) >= vol_legacy.saturating_mul(3) {
                fate.remains = None;
                pop.sync_rotting_fate(slot);
                return Ok(BurnResult::Consumed);
            }
            Ok(BurnResult::Unchanged)
        })();
        self.lifecycle = Some(life);
        outcome
    }
}
