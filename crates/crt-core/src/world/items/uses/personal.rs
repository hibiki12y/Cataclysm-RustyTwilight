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
        let mut mult = 0_u32;
        if self.ailments_enabled() {
            for effect in ["slimed", "boomered", "glowing"] {
                if self.end_effect(effect, None).unwrap_or(false) {
                    mult += 1;
                }
            }
        }
        if mult > 0 {
            self.convert_towel(id, "towel_soiled");
            self.advance_time(TOWEL_BASE_MOVES * mult)?;
            return Ok(TowelOutcome::CleanedEffects);
        }
        if self.dry_body() {
            self.convert_towel(id, "towel_wet");
            self.advance_time(TOWEL_BASE_MOVES)?;
            return Ok(TowelOutcome::Dried);
        }
        Ok(TowelOutcome::AlreadyDry)
    }

    fn convert_towel(&mut self, id: u64, target_id: &str) {
        let Some(next_kind) = self.map.catalog().item_kind(target_id) else {
            return;
        };
        let Some(item) = self.instance(id) else {
            return;
        };
        let old_kind = item.kind;
        if old_kind == next_kind {
            return;
        }
        let batch = self.items.isolate(id);
        batch.kind = next_kind;
        if let Some(q) = self.items.quantities.get_mut(&old_kind) {
            q.carried = q.carried.saturating_sub(1);
            q.total = q.total.saturating_sub(1);
        }
        let q = self.items.quantities.entry(next_kind).or_default();
        q.carried += 1;
        q.total += 1;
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
                .is_some_and(|def| def.container.is_some()),
            "target is not a container"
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
