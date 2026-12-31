//! Charcoal kiln, metal kiln, arc furnace, and recycle compactor rules from
//! BN `src/iexamine.cpp`:
//! - `kiln_empty` / `kiln_full` (6h, `loss = 60 - 2 * fabrication`, wood/bone)
//! - `arcfurnace_empty` / `arcfurnace_full` (2h, 1250 UPS, `loss = 60 - 2 * fabrication`, `cac2powder`)
//! - `recycle_compactor` (`recover_factor = rng(6, 9) / 10`, noise vol 80)

use anyhow::{bail, ensure, Context, Result};

use super::{ProcessingBatch, ProcessingKind};
use crate::random::Random;
use crate::work::{Answer, Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Worker};
use crate::world::{gates, World};
use crate::{Point, MOVES_PER_TURN};

const SECOND: u64 = MOVES_PER_TURN as u64;
pub(super) const KILN_SECONDS: u64 = 6 * 3600;
pub(super) const ARCFURNACE_SECONDS: u64 = 2 * 3600;
const COMPACTOR_NOISE: u8 = 80;
/// The UPS charges that BN `arcfurnace_empty` takes.
const ARCFURNACE_UPS: u32 = 1250;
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
            // Exact BN `itype::charges_per_volume` (`src/itype.cpp:149`):
            // `count_by_charges() ? stack_size : 1`, divided by raw `volume_ml`.
            let stack = if def.count_by_charges {
                u64::from(def.stack_size.max(1))
            } else {
                1
            };
            (def.volume_ml > 0).then(|| stack.saturating_mul(1000) / def.volume_ml as u64)
        })
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_CHARGES_PER_LITER)
}

/// What BN finds out about a furnace before it asks to light it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FurnaceState {
    /// The product of an earlier batch still lies in it.
    Product,
    /// Something in it cannot be burned.
    Foreign(crate::Item),
    Empty,
    TooSmall,
    /// No flame for a kiln, no power for an arc furnace.
    NoSource,
    Ready {
        volume_ml: u64,
    },
    Burning {
        seconds: u64,
    },
    Finished,
}

impl World<'_> {
    /// What stands on the square and what BN says about it. Nothing changes.
    pub fn furnace_state(&self, at: Point) -> Option<(ProcessingKind, FurnaceState)> {
        use FurnaceState::*;
        if !self.furnaces_enabled() {
            return None;
        }
        if let Some(batch) = self.furnace_status(at) {
            let left = batch.finishes_at.saturating_sub(self.elapsed_moves);
            let seconds = left.div_ceil(SECOND);
            return Some((
                batch.kind,
                if left > 0 {
                    Burning { seconds }
                } else {
                    Finished
                },
            ));
        }
        let kind = empty_furnace_kind(self, at)?;
        let mut volume_ml = 0_u64;
        for (_, batch) in self.items.batches().filter(|(_, b)| b.position == Some(at)) {
            if self.item_id(batch.kind) == kind.product_id() {
                return Some((kind, Product));
            }
            let Some(def) = self.item_definition(batch.kind) else {
                continue;
            };
            if !valid_fuel(def, kind) {
                return Some((kind, Foreign(batch.kind)));
            }
            volume_ml = volume_ml.saturating_add(def.volume_for(batch.count));
        }
        let (unfinished, _) = furnace_yield_charges(
            volume_ml,
            self.skill("fabrication"),
            charges_per_liter(self, kind.unfinished_id()),
            charges_per_liter(self, kind.product_id()),
        );
        let source = match kind {
            ProcessingKind::ArcFurnace => {
                !self.in_wave(gates::ITEMS_FURNACES_POWER)
                    || self.available_ups_charges() >= ARCFURNACE_UPS
            }
            _ => self.has_fire_for(1),
        };
        Some((
            kind,
            match volume_ml {
                0 => Empty,
                _ if unfinished == 0 => TooSmall,
                _ if !source => NoSource,
                _ => Ready { volume_ml },
            },
        ))
    }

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
}

/// One thing that the compactor at `at` can do with what lies on it.
struct Press {
    material: String,
    /// The first output that BN tries, an index into the outputs.
    first: usize,
    /// The ids and weight of the load.
    load: Vec<u64>,
    weight_mg: u64,
}

fn is_compactor(world: &World<'_>, at: Point) -> bool {
    world.map().at(at).is_some_and(|cell| {
        cell.terrain.id == "t_recycler" || cell.furniture.is_some_and(|f| f.id == "f_recycler")
    })
}

fn pick_of(material: &str, first: usize) -> String {
    format!("{material}/{first}")
}

fn unit_weight_mg(world: &World<'_>, id: &str) -> u64 {
    let data = world.map().catalog();
    data.item_kind(id)
        .and_then(|kind| world.item_definition(kind))
        .map_or(0, |def| def.weight_for(1))
}

/// BN `recycle_compactor`: everything on the square has to be of the chosen
/// metal or of one that it takes along, and no vessel may hold anything.
fn press_load(world: &World<'_>, at: Point, pick: &str) -> Result<Press, Words> {
    let (material, first) = pick
        .split_once('/')
        .and_then(|(m, n)| Some((m, n.parse::<usize>().ok()?)))
        .ok_or_else(|| Words::new("압착기가 비어 있습니다.", "The compactor is empty."))?;
    let data = world.map().catalog();
    let (_, metal) = data
        .compactions()
        .find(|&(id, _)| id == material)
        .ok_or_else(|| Words::new("압착할 수 없는 금속입니다.", "Not a metal to compact."))?;
    let name = &metal.name;
    let mut load = Vec::new();
    let mut weight_mg = 0_u64;
    for item in world.instances().filter(|it| it.position == Some(at)) {
        let Some(def) = world.item_definition(item.kind) else {
            continue;
        };
        let pure = !def.materials.is_empty()
            && def
                .materials
                .iter()
                .all(|m| m == material || metal.accepts.contains(m));
        if !pure {
            let what = &def.name;
            return Err(Words::new(
                format!("{what}이(가) 순수한 {name}이(가) 아닙니다."),
                format!("{what} is not made purely of {name}."),
            ));
        }
        if world.contents(item.id).is_some() {
            let what = &def.name;
            return Err(Words::new(
                format!("{what}의 내용물을 먼저 비우세요."),
                format!("Empty the {what} first."),
            ));
        }
        weight_mg += def.weight_for(world.pack_charges(item.id).unwrap_or(1));
        load.push(item.id);
    }
    if weight_mg == 0 {
        return Err(Words::new(
            format!("압착기에 {name} 물건이 없습니다."),
            format!("There is no {name} in the compactor."),
        ));
    }
    Ok(Press {
        material: material.to_owned(),
        first,
        load,
        weight_mg,
    })
}

fn plan_press(world: &World<'_>, order: &Order) -> Result<(Point, Press), Words> {
    let Target::Square(at) = order.target else {
        return Err(Words::new("압착기가 없습니다.", "No compactor there."));
    };
    if !is_adjacent(world.player(), at) || !is_compactor(world, at) {
        return Err(Words::new("압착기가 없습니다.", "No compactor there."));
    }
    let press = press_load(world, at, &order.pick)?;
    Ok((at, press))
}

/// Examine job to press the metal that lies on a compactor, BN
/// `iexamine::recycle_compactor`.
pub(in crate::world::settlement) const COMPACT: Job = Job {
    id: "compactor_press",
    wave: gates::ITEMS_FURNACES_KILNS,
    name: ("금속 압착", "Compact metal"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
            return Vec::new();
        };
        if !is_adjacent(world.player(), at) || !is_compactor(world, at) {
            return Vec::new();
        }
        let data = world.map().catalog();
        let mut choices = Vec::new();
        for (material, metal) in data.compactions() {
            if press_load(world, at, &pick_of(material, 0)).is_err() {
                continue;
            }
            for (first, out) in metal.into.iter().enumerate() {
                let item = data
                    .item_kind(out)
                    .and_then(|kind| world.item_definition(kind));
                let name = item.map_or(out.as_str(), |def| def.name.as_str());
                choices.push(Choice {
                    pick: pick_of(material, first),
                    label: Some(Words::new(
                        format!("{name} ({})", metal.name),
                        format!("{name} ({})", metal.name),
                    )),
                    ..Choice::default()
                });
            }
        }
        // A load that no metal takes still shows the reason to refuse.
        if choices.is_empty() {
            choices.push(Choice::default());
        }
        choices
    },
    plan: |world, order| {
        let Target::Square(at) = order.target else {
            return Err(Words::new("압착기가 없습니다.", "No compactor there."));
        };
        if order.pick.is_empty() {
            let data = world.map().catalog();
            let first = data.compactions().next().map(|(id, _)| pick_of(id, 0));
            press_load(world, at, first.as_deref().unwrap_or_default())?;
        }
        let (_, press) = plan_press(world, order)?;
        let data = world.map().catalog();
        let out = data
            .compactions()
            .find(|&(id, _)| id == press.material)
            .and_then(|(_, metal)| metal.into.get(press.first));
        let Some(out) = out else {
            return Err(Words::new("만들 것이 없습니다.", "Nothing to make."));
        };
        // BN shows the number for its mean recovery of 8 in 10.
        let about = press.weight_mg * 8 / 10 / unit_weight_mg(world, out).max(1);
        Ok(Plan {
            moves: 0,
            note: Some(Words::new(
                format!("약 {about}개"),
                format!("about {about}"),
            )),
        })
    },
    ready: |world, work| plan_press(world, &work.order).map(drop),
    check: |_, work| {
        ensure!(
            work.notes.is_null()
                && work.order.answer == Answer::None
                && matches!(work.order.target, Target::Square(_))
                && work.total == 0,
            "impossible record of {}",
            work.job
        );
        Ok(())
    },
    finish: |world, work| {
        let (at, press) = match plan_press(world, &work.order) {
            Ok(ok) => ok,
            Err(words) => {
                return Ok(Finish {
                    said: vec![words],
                    next: None,
                });
            }
        };
        let said = world.compact_load(at, press)?;
        Ok(Finish { said, next: None })
    },
    ..Job::PLAIN
};

impl World<'_> {
    /// Put down single pieces. One CRT item of a counted type is a full pack,
    /// for example 50 charcoal.
    fn place_charges(&mut self, at: Point, kind: crate::Item, charges: u64) -> Result<()> {
        let size = self
            .item_definition(kind)
            .filter(|def| def.count_by_charges)
            .map_or(1, |def| def.default_charges.max(1));
        let packs = u16::try_from(charges / u64::from(size)).unwrap_or(u16::MAX);
        if packs > 0 {
            self.place_ground_stack(at, kind, packs)?;
        }
        let rest = (charges % u64::from(size)) as u16;
        if rest > 0 {
            let id = self.insert_items(kind, 1, Some(at))?;
            self.set_pack_charges(id, rest);
        }
        Ok(())
    }

    /// Take the load and put down BN's `rng(6, 9) / 10` of its weight, in the
    /// largest pieces first from the chosen one.
    fn compact_load(&mut self, at: Point, press: Press) -> Result<Vec<Words>> {
        let data = self.map.catalog();
        let (_, metal) = data
            .compactions()
            .find(|&(id, _)| id == press.material)
            .context("unknown compactor metal")?;
        let seed = self
            .environment
            .as_ref()
            .map_or(0, |e| e.seed)
            .wrapping_add(self.elapsed_moves.rotate_left(13));
        let factor = 6 + Random(seed ^ u64::from(at.x) << 16 ^ u64::from(at.y)).below(4);
        let mut left = press.weight_mg.saturating_mul(factor) / 10;
        for id in press.load {
            self.dismiss_item(id);
        }
        if self.senses_enabled() {
            let _ = self.emit_sound(at, COMPACTOR_NOISE);
        }
        let mut made = Vec::new();
        for (index, out) in metal.into.iter().enumerate().skip(press.first) {
            let weight = unit_weight_mg(self, out);
            if weight == 0 {
                continue;
            }
            let count = left / weight;
            left -= count * weight;
            if count > 0 {
                let kind = data
                    .item_kind(out)
                    .with_context(|| format!("unknown item {out}"))?;
                self.place_charges(at, kind, count)?;
                made.push(index);
            }
        }
        let name = &metal.name;
        Ok(if made.is_empty() {
            vec![Words::new(
                format!("압착기가 전부 갈았습니다. 건질 {name}이(가) 없습니다."),
                format!("The compactor chews it all up. No {name} to process."),
            )]
        } else if made[0] != press.first {
            vec![Words::new(
                format!("{name}이(가) 모자라 작은 조각만 나왔습니다."),
                format!("Insufficient {name}. Smaller pieces come out."),
            )]
        } else {
            vec![Words::new("덜컹! 압착했습니다.", "Ka-klunk! Compacted.")]
        })
    }
}

fn is_adjacent(a: Point, b: Point) -> bool {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) <= 1
}

fn empty_furnace_kind(world: &World<'_>, at: Point) -> Option<ProcessingKind> {
    let furn = world.map().at(at)?.furniture?;
    match furn.id.as_str() {
        "f_kiln_empty" => Some(ProcessingKind::Kiln),
        "f_kiln_metal_empty" => Some(ProcessingKind::MetalKiln),
        "f_arcfurnace_empty" => Some(ProcessingKind::ArcFurnace),
        _ => None,
    }
}

fn furnace_furniture_id(kind: ProcessingKind, full: bool) -> &'static str {
    match (kind, full) {
        (ProcessingKind::Kiln, false) => "f_kiln_empty",
        (ProcessingKind::Kiln, true) => "f_kiln_full",
        (ProcessingKind::MetalKiln, false) => "f_kiln_metal_empty",
        (ProcessingKind::MetalKiln, true) => "f_kiln_metal_full",
        (ProcessingKind::ArcFurnace, false) => "f_arcfurnace_empty",
        (ProcessingKind::ArcFurnace, true) => "f_arcfurnace_full",
    }
}

fn set_furniture(world: &mut World<'_>, at: Point, id: &str) {
    let Some(mut cell) = world.map.at(at) else {
        return;
    };
    cell.furniture = world.map.catalog().furniture(id);
    world.edit_site(at, cell);
}

fn valid_fuel(def: &crate::ItemDefinition, kind: ProcessingKind) -> bool {
    match kind {
        ProcessingKind::Kiln | ProcessingKind::MetalKiln => {
            def.materials.contains("wood")
                || def.materials.contains("bone")
                || def.materials.contains("bone_heavy")
        }
        ProcessingKind::ArcFurnace => def.materials.contains("cac2powder"),
    }
}

/// Examine job to light an empty charcoal kiln, metal kiln, or arc furnace.
pub(in crate::world::settlement) const LIGHT: crate::work::Job = crate::work::Job {
    id: "furnace_light",
    wave: gates::ITEMS_FURNACES_KILNS,
    name: ("가마에 불 붙이기", "Fire furnace"),
    interruption: crate::work::Interruption::Restart,
    choices: |world, worker, target| {
        let (crate::work::Worker::Survivor, &crate::work::Target::Square(at)) = (worker, target)
        else {
            return Vec::new();
        };
        if !is_adjacent(world.player(), at) || world.furnace_status(at).is_some() {
            return Vec::new();
        }
        empty_furnace_kind(world, at)
            .into_iter()
            .map(|kind| crate::work::Choice {
                pick: match kind {
                    ProcessingKind::Kiln => "kiln",
                    ProcessingKind::MetalKiln => "metal",
                    ProcessingKind::ArcFurnace => "arc",
                }
                .to_owned(),
                ..crate::work::Choice::default()
            })
            .collect()
    },
    plan: |world, order| {
        let crate::work::Target::Square(at) = order.target else {
            return Err(crate::work::Words::new(
                "가마가 없습니다.",
                "No furnace there.",
            ));
        };
        if !is_adjacent(world.player(), at) || empty_furnace_kind(world, at).is_none() {
            return Err(crate::work::Words::new(
                "가마가 없습니다.",
                "No empty furnace there.",
            ));
        }
        if world.furnace_status(at).is_some() {
            return Err(crate::work::Words::new(
                "이미 작동 중입니다.",
                "Already burning.",
            ));
        }
        Ok(crate::work::Plan {
            // BN lights a furnace without a cost in time.
            moves: if world.in_wave(gates::ITEMS_FURNACES_POWER) {
                0
            } else {
                100
            },
            note: None,
        })
    },
    ready: |world, work| match work.order.target {
        crate::work::Target::Square(at)
            if is_adjacent(world.player(), at)
                && empty_furnace_kind(world, at).is_some()
                && world.furnace_status(at).is_none() =>
        {
            Ok(())
        }
        _ => Err(crate::work::Words::new(
            "이미 작동 중입니다.",
            "Already burning.",
        )),
    },
    check: |_, work| {
        ensure!(
            matches!(work.order.pick.as_str(), "kiln" | "metal" | "arc")
                && matches!(work.order.target, crate::work::Target::Square(_))
                && work.order.answer == crate::work::Answer::None,
            "invalid furnace_light work"
        );
        Ok(())
    },
    finish: |world, work| {
        let crate::work::Target::Square(at) = work.order.target else {
            bail!("furnace stands on a square");
        };
        let Some(kind) = empty_furnace_kind(world, at) else {
            return Ok(crate::work::Finish {
                said: vec![crate::work::Words::new(
                    "가마가 없습니다.",
                    "No empty furnace there.",
                )],
                next: None,
            });
        };
        let items: Vec<(u64, crate::Item, u16)> = world
            .items
            .batches()
            .filter(|(_, b)| b.position == Some(at))
            .map(|(id, b)| (id, b.kind, b.count))
            .collect();
        if items.is_empty() {
            return Ok(crate::work::Finish {
                said: vec![crate::work::Words::new(
                    "가마가 비어 있습니다.",
                    "The furnace is empty.",
                )],
                next: None,
            });
        }
        let mut total_ml = 0u64;
        for &(_, item_kind, count) in &items {
            let Some(def) = world.item_definition(item_kind) else {
                continue;
            };
            if !valid_fuel(def, kind) {
                return Ok(crate::work::Finish {
                    said: vec![crate::work::Words::new(
                        "사용할 수 없는 재료가 들어 있습니다.",
                        "Contains invalid material for this furnace.",
                    )],
                    next: None,
                });
            }
            total_ml = total_ml.saturating_add(def.volume_for(count));
        }
        if matches!(kind, ProcessingKind::Kiln | ProcessingKind::MetalKiln) && !world.take_fire(1) {
            return Ok(crate::work::Finish {
                said: vec![crate::work::Words::new(
                    "불을 붙일 도구가 없습니다.",
                    "You have no fire source.",
                )],
                next: None,
            });
        }
        let powered =
            kind == ProcessingKind::ArcFurnace && world.in_wave(gates::ITEMS_FURNACES_POWER);
        if powered && world.available_ups_charges() < ARCFURNACE_UPS {
            return Ok(crate::work::Finish {
                said: vec![crate::work::Words::new(
                    "화로는 준비되었지만, 충전된 UPS가 없습니다.",
                    "This furnace is ready to be turned on, but you lack a UPS with sufficient power.",
                )],
                next: None,
            });
        }
        if world.start_furnace(at, kind, total_ml).is_err() {
            return Ok(crate::work::Finish {
                said: vec![crate::work::Words::new(
                    "재료가 부족합니다.",
                    "Not enough material in the furnace.",
                )],
                next: None,
            });
        }
        if powered {
            world.spend_ups_charges(ARCFURNACE_UPS);
        }
        loop {
            let Some(id) = world
                .items
                .batches()
                .find(|(_, b)| b.position == Some(at))
                .map(|(id, _)| id)
            else {
                break;
            };
            world.dismiss_item(id);
        }
        set_furniture(world, at, furnace_furniture_id(kind, true));
        Ok(crate::work::Finish {
            said: vec![match kind {
                ProcessingKind::ArcFurnace => {
                    Words::new("용광로를 작동시켰다.", "You turn on the furnace.")
                }
                _ => Words::new(
                    "목탄 가마에 불을 지폈습니다.",
                    "You fire the charcoal kiln.",
                ),
            }],
            next: None,
        })
    },
    ..crate::work::Job::PLAIN
};

/// Examine job to check or collect a running charcoal kiln, metal kiln, or arc
/// furnace. Spawns `charcoal`/`chem_carbide` and resets furniture to `*_empty`.
pub(in crate::world::settlement) const COLLECT: crate::work::Job = crate::work::Job {
    id: "furnace_collect",
    wave: gates::ITEMS_FURNACES_KILNS,
    name: ("가마 확인하기", "Check furnace"),
    interruption: crate::work::Interruption::Restart,
    choices: |world, worker, target| {
        let (crate::work::Worker::Survivor, &crate::work::Target::Square(at)) = (worker, target)
        else {
            return Vec::new();
        };
        if !is_adjacent(world.player(), at) {
            return Vec::new();
        }
        world
            .furnace_status(at)
            .into_iter()
            .map(|_| crate::work::Choice {
                pick: "check".to_owned(),
                ..crate::work::Choice::default()
            })
            .collect()
    },
    plan: |world, order| {
        let crate::work::Target::Square(at) = order.target else {
            return Err(crate::work::Words::new(
                "가마가 없습니다.",
                "No furnace there.",
            ));
        };
        if !is_adjacent(world.player(), at) || world.furnace_status(at).is_none() {
            return Err(crate::work::Words::new(
                "가마가 비어 있습니다.",
                "The furnace is empty.",
            ));
        }
        Ok(crate::work::Plan {
            moves: if world.in_wave(gates::ITEMS_FURNACES_POWER) {
                0
            } else {
                100
            },
            note: None,
        })
    },
    ready: |world, work| match work.order.target {
        crate::work::Target::Square(at)
            if is_adjacent(world.player(), at) && world.furnace_status(at).is_some() =>
        {
            Ok(())
        }
        _ => Err(crate::work::Words::new(
            "가마가 비어 있습니다.",
            "The furnace is empty.",
        )),
    },
    check: |_, work| {
        ensure!(
            work.order.pick == "check"
                && matches!(work.order.target, crate::work::Target::Square(_))
                && work.order.answer == crate::work::Answer::None,
            "invalid furnace_collect work"
        );
        Ok(())
    },
    finish: |world, work| {
        let crate::work::Target::Square(at) = work.order.target else {
            bail!("furnace stands on a square");
        };
        let said = match world.collect_furnace(at)? {
            Some((kind, charges)) => {
                if let Some(product_kind) = world.map.catalog().item_kind(kind.product_id()) {
                    world.place_charges(at, product_kind, u64::from(charges.max(1)))?;
                }
                set_furniture(world, at, furnace_furniture_id(kind, false));
                match kind {
                    ProcessingKind::ArcFurnace => Words::new(
                        format!("연소가 완료되었으며 {charges} 만큼의 탄화 칼슘을 생산했습니다."),
                        format!("It has finished burning, yielding {charges} calcium carbide."),
                    ),
                    _ => Words::new(
                        format!("연소가 완료되었으며 {charges} 만큼의 목탄을 생산했습니다."),
                        format!("It has finished burning, yielding {charges} charcoal."),
                    ),
                }
            }
            None => crate::work::Words::new("아직 타고 있습니다.", "It is still burning."),
        };
        Ok(crate::work::Finish {
            said: vec![said],
            next: None,
        })
    },
    ..crate::work::Job::PLAIN
};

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

    /// What: the report names the first thing that is missing. Why: BN checks
    /// the load before the flame or the power. How: load both furnaces step by
    /// step in a world without any tool, then carry a charged UPS and light the
    /// arc furnace.
    #[test]
    fn the_report_names_what_is_missing() {
        let (kiln, arc) = (Point { x: 0, y: 0 }, Point { x: 2, y: 0 });
        let (_, mut w) = world_with(&["...", "...", "..."], Point { x: 1, y: 1 }, Wave::CURRENT);
        w.enable_settlement(Calendar::new(0, 8, 91).unwrap())
            .unwrap();
        set_furniture(&mut w, kiln, "f_kiln_empty");
        set_furniture(&mut w, arc, "f_arcfurnace_empty");
        let state = |w: &World<'_>, at| w.furnace_state(at).unwrap().1;
        assert_eq!(state(&w, kiln), FurnaceState::Empty);
        assert_eq!(state(&w, arc), FurnaceState::Empty);
        w.place_single_by_id(kiln, "log").unwrap();
        assert_eq!(state(&w, kiln), FurnaceState::NoSource);
        w.place_item_by_id(arc, "cac2powder", 400).unwrap();
        assert_eq!(state(&w, arc), FurnaceState::NoSource);
        w.place_single_by_id(kiln, "charcoal").unwrap();
        assert_eq!(state(&w, kiln), FurnaceState::Product);
        assert_eq!(w.furnace_state(Point { x: 1, y: 0 }), None);

        let order = Order {
            worker: Worker::Survivor,
            target: Target::Square(arc),
            pick: "arc".into(),
            tool: None,
            answer: Answer::None,
        };
        let mut dark = w.clone();
        dark.start_work("furnace_light", order.clone(), u32::MAX)
            .unwrap();
        assert!(dark.furnace_status(arc).is_none(), "no power, no batch");
        let ups = w.map.catalog().item_kind("adv_UPS_off").unwrap();
        let ups = w.give_starting_item(ups).unwrap();
        w.set_initial_charge(ups, 1000).unwrap();
        let before = w.available_ups_charges();
        assert!(matches!(state(&w, arc), FurnaceState::Ready { .. }));
        w.start_work("furnace_light", order, u32::MAX).unwrap();
        assert!(w.furnace_status(arc).is_some());
        assert_eq!(before - w.available_ups_charges(), ARCFURNACE_UPS);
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

    fn compactor(wave: Wave, load: &[(&str, u16)]) -> (World<'static>, Point) {
        let (_, mut w) = world_with(&["...", "...", "..."], Point { x: 1, y: 1 }, wave);
        let data = w.map().catalog();
        let at = Point { x: 2, y: 1 };
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_settlement(Calendar::new(0, 8, 91).unwrap())
            .unwrap();
        let mut cell = w.map().at(at).unwrap();
        cell.furniture = data.furniture("f_recycler");
        w.edit_site(at, cell);
        for &(id, count) in load {
            w.place_ground_stack(at, data.item_kind(id).unwrap(), count)
                .unwrap();
        }
        (w, at)
    }

    fn offers(w: &World<'_>) -> Vec<crate::work::Offer> {
        w.nearby_offers()
            .into_iter()
            .filter(|o| o.job.id == "compactor_press")
            .collect()
    }

    fn weight(w: &World<'_>, at: Point) -> u64 {
        w.instances()
            .filter(|it| it.position == Some(at))
            .map(|it| w.item_definition(it.kind).unwrap().weight_for(1))
            .sum()
    }

    /// What: BN presses the whole load into 6 to 9 tenths of its weight, the
    /// largest pieces first, with a loud noise. How: start the offered job on
    /// scrap steel and weigh the square before and after.
    #[test]
    fn compactor_presses_a_steel_load() {
        let (mut w, at) = compactor(Wave::CURRENT, &[("scrap", 40)]);
        let before = weight(&w, at);
        let offer = offers(&w)
            .into_iter()
            .find(|o| o.order.pick == "steel/0")
            .unwrap();
        assert!(offer.plan.is_ok(), "{:?}", offer.plan);
        w.start_work(offer.job.id, offer.order, 1000).unwrap();
        let after = weight(&w, at);
        let lump = w
            .item_definition(w.map().catalog().item_kind("steel_lump").unwrap())
            .unwrap()
            .weight_for(1);
        assert!(after <= before * 9 / 10, "{after} of {before}");
        assert!(after + lump > before * 6 / 10, "{after} of {before}");
        assert!(w.sound_at(at) > 0);
    }

    /// The single pieces on a square. One item is a full pack.
    fn charges(w: &World<'_>, at: Point, id: &str) -> u32 {
        w.instances()
            .filter(|it| it.position == Some(at) && w.item_id(it.kind) == id)
            .map(|it| w.pack_charges(it.id).map_or(1, u32::from))
            .sum()
    }

    /// What: the press returns metal powders by the piece. Why: it put down a
    /// pack of 200 for each piece, so copper grew. How: press copper scrap and
    /// compare the weight of all pieces with that of the load.
    #[test]
    fn compactor_makes_no_metal_out_of_nothing() {
        let (mut w, at) = compactor(Wave::CURRENT, &[("scrap_copper", 40)]);
        let before = weight(&w, at);
        let offer = offers(&w)
            .into_iter()
            .find(|o| o.order.pick == "copper/1")
            .unwrap();
        w.start_work(offer.job.id, offer.order, 1000).unwrap();
        let kind = w.map().catalog().item_kind("copper").unwrap();
        let piece = w.item_definition(kind).unwrap().weight_for(1);
        let made = u64::from(charges(&w, at, "copper")) * piece;
        assert!(
            made > before / 2 && made <= before * 9 / 10,
            "{made} of {before}"
        );
    }

    /// What: a thing of another material stops the press before anything is
    /// taken. How: put wood with the steel and ask for the offer.
    #[test]
    fn compactor_refuses_a_mixed_load() {
        let (w, at) = compactor(Wave::CURRENT, &[("scrap", 4), ("2x4", 1)]);
        let before = weight(&w, at);
        let offers = offers(&w);
        assert!(!offers.is_empty());
        assert!(offers.iter().all(|o| o.plan.is_err()));
        assert_eq!(weight(&w, at), before);
    }

    #[test]
    fn pre_wave_rejects_furnace_and_compactor() {
        let (mut old, _) = compactor(Wave::of_release("0.209.0").unwrap(), &[("scrap", 4)]);
        assert!(old
            .start_furnace(Point { x: 1, y: 0 }, ProcessingKind::Kiln, 5_000)
            .is_err());
        assert!(offers(&old).is_empty());
    }

    #[test]
    fn charges_per_liter_matches_bn_catalog() {
        let (_, w) = world_with(&["."], Point { x: 0, y: 0 }, Wave::CURRENT);
        assert_eq!(charges_per_liter(&w, "charcoal"), 40);
        assert_eq!(charges_per_liter(&w, "unfinished_charcoal"), 4);
        assert_eq!(charges_per_liter(&w, "unfinished_cac2"), 4);
        assert_eq!(charges_per_liter(&w, "chem_carbide"), 3448);
    }

    #[test]
    fn tampered_processing_snapshots_are_rejected() {
        let (_, mut w) = world_with(&["...", "...", "..."], Point { x: 1, y: 1 }, Wave::CURRENT);
        let fresh = w.clone();
        w.start_furnace(Point { x: 0, y: 0 }, ProcessingKind::Kiln, 10_000)
            .unwrap();
        let good = serde_json::to_value(w.snapshot().unwrap()).unwrap();

        // Tampered `finishes_at`.
        let mut bad_time = good.clone();
        bad_time["features"]["processing"]["batches"][0]["finishes_at"] = serde_json::json!(1);
        let decoded: crate::WorldSnapshot = serde_json::from_value(bad_time).unwrap();
        assert!(fresh
            .clone()
            .restore_snapshot(&decoded, |_| anyhow::bail!("no zone"))
            .is_err());

        // Out-of-bounds `at`.
        let mut bad_pos = good.clone();
        bad_pos["features"]["processing"]["batches"][0]["at"] =
            serde_json::json!({"x": 99, "y": 99});
        let decoded: crate::WorldSnapshot = serde_json::from_value(bad_pos).unwrap();
        assert!(fresh
            .clone()
            .restore_snapshot(&decoded, |_| anyhow::bail!("no zone"))
            .is_err());

        // Non-empty `processing` on earlier wave.
        let mut bad_wave = good;
        bad_wave["wave"] = serde_json::json!(1);
        let decoded: crate::WorldSnapshot = serde_json::from_value(bad_wave).unwrap();
        assert!(fresh
            .clone()
            .restore_snapshot(&decoded, |_| anyhow::bail!("no zone"))
            .is_err());
    }

    #[test]
    fn furnace_light_and_collect_jobs_end_to_end() {
        let (_, mut w) = world_with(&["...", "...", "..."], Point { x: 1, y: 1 }, Wave::CURRENT);
        w.enable_settlement(Calendar::new(0, 8, 91).unwrap())
            .unwrap();
        let at = Point { x: 2, y: 1 };
        set_furniture(&mut w, at, "f_kiln_empty");

        // Give the survivor a lighter and place wood fuel on the kiln tile.
        let lighter = w
            .give_starting_item(w.map.catalog().item_kind("lighter").unwrap())
            .unwrap();
        w.set_initial_charge(lighter, 20).unwrap();
        let log_kind = w.map.catalog().item_kind("log").unwrap();
        w.insert_items(log_kind, 2, Some(at)).unwrap();

        let light_order = crate::work::Order {
            worker: crate::work::Worker::Survivor,
            target: crate::work::Target::Square(at),
            pick: "kiln".to_owned(),
            tool: None,
            answer: crate::work::Answer::None,
        };
        let light_plan = (LIGHT.plan)(&w, &light_order).unwrap();
        let mut light_work = crate::work::Work::new(&w, &LIGHT, light_order, &light_plan);
        (LIGHT.finish)(&mut w, &mut light_work).unwrap();
        assert_eq!(
            w.map
                .at(at)
                .and_then(|c| c.furniture)
                .map(|f| f.id.as_str()),
            Some("f_kiln_full")
        );
        assert_eq!(
            w.items
                .batches()
                .filter(|(_, b)| b.position == Some(at))
                .count(),
            0
        );

        let expected = w.furnace_status(at).unwrap().product_charges;
        w.work(6 * 3600 * 100).unwrap();
        let collect_order = crate::work::Order {
            worker: crate::work::Worker::Survivor,
            target: crate::work::Target::Square(at),
            pick: "check".to_owned(),
            tool: None,
            answer: crate::work::Answer::None,
        };
        let collect_plan = (COLLECT.plan)(&w, &collect_order).unwrap();
        let mut collect_work = crate::work::Work::new(&w, &COLLECT, collect_order, &collect_plan);
        (COLLECT.finish)(&mut w, &mut collect_work).unwrap();
        assert_eq!(
            w.map
                .at(at)
                .and_then(|c| c.furniture)
                .map(|f| f.id.as_str()),
            Some("f_kiln_empty")
        );
        assert!(w.features.processing.is_none());
        // A full pack holds 50, so this is far fewer items than pieces.
        assert_eq!(charges(&w, at, "charcoal"), expected);
    }
}
