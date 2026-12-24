//! Personal care & utility tools (`misc-surface-tools`, BN `src/iuse.cpp`):
//! `TOWEL` and `BLOOD_DRAW`.
//!
//! `HAIRKIT` is intentionally left to `sm-hygiene` (`S13`) per `packages.json`
//! `review_notes`. Gated strictly on `gates::MISC_SURFACE_TOOLS`.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::world::World;
use crate::{gates, MOVES_PER_TURN};

const TOWEL_BASE_MOVES: u32 = 50;
const BLOOD_DRAW_MOVES: u32 = MOVES_PER_TURN;
const BLOOD_ID: &str = "blood";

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
    /// wetness (BN `iuse::towel_common`). Spends `50 * mult` moves.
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
        if def.flags.contains("WET") || def.id == "towel_wet" {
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
        if mult > 0 {
            if let Some(soiled) = next.map.catalog().item_kind("towel_soiled") {
                next.retype(id, soiled);
            }
            next.advance_time(TOWEL_BASE_MOVES * mult)?;
            *self = next;
            return Ok(TowelOutcome::CleanedEffects);
        }
        if next.dry_body() {
            if let Some(wet) = next.map.catalog().item_kind("towel_wet") {
                next.retype(id, wet);
            }
            next.advance_time(TOWEL_BASE_MOVES)?;
            *self = next;
            return Ok(TowelOutcome::Dried);
        }
        Ok(TowelOutcome::AlreadyDry)
    }

    /// Draw blood from the survivor or a corpse on the survivor's square into
    /// an empty accessible container (BN `iuse::blood_draw`). Returns the
    /// number of blood charges placed into `container_id`.
    pub fn draw_blood(
        &mut self,
        tool_id: u64,
        container_id: u64,
        from_corpse: bool,
    ) -> Result<u16> {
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
        let host = self
            .instance(container_id)
            .context("container not accessible")?;
        ensure!(
            host.position.map_or(true, |pos| self.can_access_items(pos)),
            "container is out of reach"
        );
        ensure!(
            self.item_definition(host.kind)
                .is_some_and(|def| def.container.as_ref().is_some_and(|slot| slot.watertight)),
            "container must be watertight"
        );
        ensure!(
            self.contents(container_id).is_none(),
            "container must be empty"
        );
        if from_corpse {
            let here = self.player;
            let has_corpse = self
                .instances()
                .any(|it| it.position == Some(here) && self.item_id(it.kind) == "corpse")
                || self.corpses().any(|c| c.position == here);
            ensure!(has_corpse, "no corpse on the survivor's square");
        }
        let blood = self
            .map
            .catalog()
            .item_kind(BLOOD_ID)
            .context("missing blood item")?;
        let amount = self.remaining_charges(container_id, blood);
        ensure!(amount > 0, "container has no room for blood");
        self.fill_empty_vessel(container_id, blood, amount)?;
        self.advance_time(BLOOD_DRAW_MOVES)?;
        Ok(amount)
    }
}
