//! Charcoal kiln, metal kiln, arc furnace, and recycle compactor rules from
//! BN `src/iexamine.cpp`:
//! - `kiln_empty` / `kiln_full` (6h, `loss = 60 - 2 * fabrication`, wood/bone)
//! - `arcfurnace_empty` / `arcfurnace_full` (2h, 1250 UPS, `loss = 60 - 2 * fabrication`, `cac2powder`)
//! - `recycle_compactor` (`recover_factor = rng(6, 9) / 10`, noise vol 80)

use anyhow::{bail, ensure, Context, Result};

use super::{ProcessingBatch, ProcessingKind};
use crate::random::Random;
use crate::world::{gates, World};
use crate::{Point, MOVES_PER_TURN};

const SECOND: u64 = MOVES_PER_TURN as u64;
pub(super) const KILN_SECONDS: u64 = 6 * 3600;
pub(super) const ARCFURNACE_SECONDS: u64 = 2 * 3600;
const COMPACTOR_NOISE: u8 = 80;
/// BN `charges_per_volume(1_liter)` fallback when item catalog omits volume.
const DEFAULT_CHARGES_PER_LITER: u64 = 250;

/// BN `src/iexamine.cpp:3034,3162`: `loss = 60 - 2 * skill` (percent).
pub(super) fn furnace_loss_percent(fabrication_skill: u8) -> u64 {
    60u64.saturating_sub(2 * u64::from(fabrication_skill))
}

/// Computes `(unfinished_charges, product_charges)` matching BN `kiln_empty` +
/// `kiln_full` / `arcfurnace_empty` + `arcfurnace_full`.
pub(super) fn furnace_yield_charges(
    total_volume_ml: u64,
    fabrication_skill: u8,
    unfinished_per_l: u64,
    finished_per_l: u64,
) -> (u32, u32) {
    let loss = furnace_loss_percent(fabrication_skill);
    let char_vol_ml = (100u64.saturating_sub(loss)).saturating_mul(total_volume_ml) / 100;
    let unfinished = (char_vol_ml.saturating_mul(unfinished_per_l) / 1000) as u32;
    if unfinished < 1 || unfinished_per_l == 0 {
        return (0, 0);
    }
    let unf_vol_ml = u64::from(unfinished).saturating_mul(1000) / unfinished_per_l;
    let finished = (unf_vol_ml.saturating_mul(finished_per_l) / 1000).max(1) as u32;
    (unfinished, finished)
}

fn charges_per_liter(world: &World<'_>, id: &str) -> u64 {
    world
        .map()
        .catalog()
        .item_kind(id)
        .and_then(|kind| world.item_definition(kind))
        .and_then(|def| {
            let vol_ml = def.volume_for(1);
            let stack = u64::from(def.stack_size.max(1));
            (vol_ml > 0).then(|| stack.saturating_mul(1000) / vol_ml)
        })
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_CHARGES_PER_LITER)
}

impl World<'_> {
    fn furnaces_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_FURNACES_KILNS)
    }

    /// Start a charcoal kiln, metal kiln, or arc furnace on `at` with
    /// `input_volume_ml` of valid fuel. Stores the batch in `World::features`
    /// with its exact completion timestamp `finishes_at`.
    pub fn start_furnace(
        &mut self,
        at: Point,
        kind: ProcessingKind,
        input_volume_ml: u64,
    ) -> Result<ProcessingBatch> {
        ensure!(self.furnaces_enabled(), "furnaces are not enabled");
        ensure!(self.map.at(at).is_some(), "furnace tile out of bounds");
        ensure!(input_volume_ml > 0, "furnace has no fuel");
        let zone = self.active_zone().to_owned();
        if self.furnace_status(at).is_some() {
            bail!("furnace is already running");
        }
        let skill = self.skill("fabrication");
        let unf_per_l = charges_per_liter(self, kind.unfinished_id());
        let fin_per_l = charges_per_liter(self, kind.product_id());
        let (unfinished_charges, product_charges) =
            furnace_yield_charges(input_volume_ml, skill, unf_per_l, fin_per_l);
        ensure!(
            unfinished_charges > 0 && product_charges > 0,
            "batch is too small to yield any product"
        );
        let started_at = self.elapsed_moves;
        let finishes_at = started_at.saturating_add(kind.duration_seconds().saturating_mul(SECOND));
        let batch = ProcessingBatch {
            zone,
            at,
            kind,
            started_at,
            finishes_at,
            unfinished_charges,
            product_charges,
        };
        let state = self
            .features
            .processing
            .get_or_insert_with(Default::default);
        state.batches.push(batch.clone());
        state
            .batches
            .sort_by(|a, b| (&a.zone, a.at.y, a.at.x).cmp(&(&b.zone, b.at.y, b.at.x)));
        Ok(batch)
    }

    /// Inspect an active furnace batch on `at` in the current zone, if any.
    pub fn furnace_status(&self, at: Point) -> Option<&ProcessingBatch> {
        let zone = self.active_zone();
        self.features
            .processing
            .as_deref()?
            .batches
            .iter()
            .find(|b| b.zone == zone && b.at == at)
    }

    /// Collect a finished furnace batch on `at`. Returns `Ok(None)` if it is
    /// still burning; removes the batch (and omits `Processing` when empty)
    /// and returns `Ok(Some((kind, product_charges)))` once finished.
    pub fn collect_furnace(&mut self, at: Point) -> Result<Option<(ProcessingKind, u32)>> {
        ensure!(self.furnaces_enabled(), "furnaces are not enabled");
        let zone = self.active_zone().to_owned();
        let Some(state) = self.features.processing.as_deref_mut() else {
            bail!("no running furnace at tile");
        };
        let pos = state
            .batches
            .iter()
            .position(|b| b.zone == zone && b.at == at)
            .context("no running furnace at tile")?;
        if self.elapsed_moves < state.batches[pos].finishes_at {
            return Ok(None);
        }
        let batch = state.batches.remove(pos);
        if state.batches.is_empty() {
            self.features.processing = None;
        }
        Ok(Some((batch.kind, batch.product_charges)))
    }

    /// Compact `metal_weight_mg` of pure metal into items of
    /// `output_item_weight_mg` using BN's `rng(6, 9) / 10` recovery factor and
    /// emitting a volume-80 compactor sound.
    pub fn compact_metal(
        &mut self,
        at: Point,
        metal_weight_mg: u64,
        output_item_weight_mg: u64,
    ) -> Result<u32> {
        ensure!(self.furnaces_enabled(), "compactor is not enabled");
        ensure!(self.map.at(at).is_some(), "compactor tile out of bounds");
        ensure!(metal_weight_mg > 0, "no metal to compact");
        ensure!(output_item_weight_mg > 0, "invalid output weight");
        let seed = self
            .environment
            .as_ref()
            .map_or(0, |e| e.seed)
            .wrapping_add(self.elapsed_moves.rotate_left(13));
        let factor = 6 + Random(seed ^ u64::from(at.x) << 16 ^ u64::from(at.y)).below(4);
        let recovered_mg = metal_weight_mg.saturating_mul(factor) / 10;
        let count = u32::try_from(recovered_mg / output_item_weight_mg).unwrap_or(u32::MAX);
        if self.senses_enabled() {
            let _ = self.emit_sound(at, COMPACTOR_NOISE);
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Wave};
    use std::path::Path;

    fn world_with(rows: &[&str], at: Point, wave: Wave) -> (Catalog, World<'static>) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Box::leak(Box::new(Catalog::load(&root).unwrap()));
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows": rows, "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), at).unwrap();
        w.enable_wave(wave).unwrap();
        w.enable_environment(Calendar::new(0, 8, 91).unwrap(), 7)
            .unwrap();
        w.enable_senses(Calendar::new(0, 8, 91).unwrap()).unwrap();
        (Catalog::load(&root).unwrap(), w)
    }

    #[test]
    fn yield_formulas_match_bn_loss_curve() {
        assert_eq!(furnace_loss_percent(0), 60);
        assert_eq!(furnace_loss_percent(3), 54);
        assert_eq!(furnace_loss_percent(10), 40);
        let (unf0, fin0) = furnace_yield_charges(10_000, 0, 250, 250);
        let (unf10, fin10) = furnace_yield_charges(10_000, 10, 250, 250);
        assert_eq!((unf0, fin0), (1000, 1000));
        assert_eq!((unf10, fin10), (1500, 1500));
        assert_eq!(furnace_yield_charges(1, 0, 250, 250), (0, 0));
    }

    #[test]
    fn kiln_and_arc_furnace_persist_and_finish_at_exact_deadline() {
        let (_, mut w) = world_with(&["...", "...", "..."], Point { x: 1, y: 1 }, Wave::CURRENT);
        let mut fresh = w.clone();
        let kiln = Point { x: 0, y: 0 };
        let arc = Point { x: 2, y: 0 };

        let b_kiln = w.start_furnace(kiln, ProcessingKind::Kiln, 10_000).unwrap();
        let b_arc = w
            .start_furnace(arc, ProcessingKind::ArcFurnace, 5_000)
            .unwrap();
        assert_eq!(b_kiln.finishes_at, 6 * 3600 * SECOND);
        assert_eq!(b_arc.finishes_at, 2 * 3600 * SECOND);

        // Save/restore midpoint preserves exact finish timestamps.
        let snap = w.snapshot().unwrap();
        fresh
            .restore_snapshot(&snap, |_| anyhow::bail!("no zone"))
            .unwrap();
        assert_eq!(
            fresh.furnace_status(kiln).unwrap().finishes_at,
            b_kiln.finishes_at
        );
        assert_eq!(
            fresh.furnace_status(arc).unwrap().finishes_at,
            b_arc.finishes_at
        );

        // Not finished yet.
        assert_eq!(fresh.collect_furnace(arc).unwrap(), None);
        // Advance past arc furnace (2h), still before kiln (6h).
        fresh.work(2 * 3600 * 100).unwrap();
        let (kind, charges) = fresh.collect_furnace(arc).unwrap().unwrap();
        assert_eq!(kind, ProcessingKind::ArcFurnace);
        assert!(charges > 0);
        assert_eq!(fresh.collect_furnace(kiln).unwrap(), None);

        // Advance remaining 4h for kiln, then verify state is omitted once empty.
        fresh.work(4 * 3600 * 100).unwrap();
        let (kind, charges) = fresh.collect_furnace(kiln).unwrap().unwrap();
        assert_eq!(kind, ProcessingKind::Kiln);
        assert!(charges > 0);
        assert!(fresh.features.processing.is_none());
    }

    #[test]
    fn compactor_recovers_bn_ratio_and_emits_sound() {
        let (_, mut w) = world_with(&["...", "...", "..."], Point { x: 1, y: 1 }, Wave::CURRENT);
        let at = Point { x: 2, y: 1 };
        let count = w.compact_metal(at, 10_000_000, 100_000).unwrap();
        assert!((60..=90).contains(&count), "unexpected count: {count}");
        assert!(w.sound_at(at) > 0);
    }

    #[test]
    fn pre_wave_rejects_furnace_and_compactor() {
        let (_, mut old) = world_with(
            &["..."],
            Point { x: 0, y: 0 },
            Wave::of_release("0.209.0").unwrap(),
        );
        assert!(old
            .start_furnace(Point { x: 1, y: 0 }, ProcessingKind::Kiln, 5_000)
            .is_err());
        assert!(old.compact_metal(Point { x: 1, y: 0 }, 1000, 100).is_err());
    }
}
