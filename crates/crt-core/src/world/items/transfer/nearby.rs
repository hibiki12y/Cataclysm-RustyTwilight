//! The nine advanced inventory squares can belong to four different areas.
//! Resolve each end from the survivor's position. Only the item itself crosses
//! an area boundary, never the survivor, the elapsed time or a return square.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{
    move_cost, time_for, Moving, TransferPlace as Place, TransferReport, TransferStays,
    TransferWhat,
};
use crate::{Direction, Point, World};

/// A place on the current floor or the single square reached across an edge.
/// The bag is always on the current floor.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NearbyPlace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<Direction>,
    pub place: Place,
}

impl From<Place> for NearbyPlace {
    fn from(place: Place) -> Self {
        Self { edge: None, place }
    }
}

/// A transfer that something may have disturbed. An interruption is no reason
/// in the report, which only tells what refused to move.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TransferRun {
    pub report: TransferReport,
    /// Something disturbed the survivor, even if it was at the last item.
    pub interrupted: bool,
    /// The items that nobody tried to move after that. The report counts their
    /// units as left.
    pub rest: Vec<u64>,
    /// How many units of the rest were to move.
    pub pending: u32,
}

/// A resolved end stays on the same map throughout a batch. Never substitute
/// the new square if movement or damage interrupts the survivor.
struct Site {
    end: NearbyPlace,
    floor: Option<(String, Point)>,
}

impl Site {
    fn resolve(world: &World<'_>, end: NearbyPlace) -> Result<Self> {
        let floor = end
            .edge
            .map(|dir| world.transfer_neighbor(dir).context("no adjacent floor"))
            .transpose()?;
        Ok(Self { end, floor })
    }

    /// The view is centered on the far square, so its other eight squares
    /// must never count as reachable from here.
    fn reachable(&self, view: &World<'_>) -> bool {
        if !view.place_in_reach(self.end.place) {
            return false;
        }
        let Some((_, at)) = &self.floor else {
            return true;
        };
        match self.end.place {
            Place::Ground(p) => p == *at,
            Place::Hold { vehicle, part } => view.transfer_hold_square(vehicle, part) == Some(*at),
            Place::Bag => false,
        }
    }

    /// Use the same 3×3 coordinate system even at the north and west edges.
    fn square(&self, world: &World<'_>) -> Option<Point> {
        if let Some(dir) = self.end.edge {
            return Point { x: 1, y: 1 }.neighbor(dir);
        }
        let p = match self.end.place {
            Place::Ground(p) => p,
            Place::Hold { vehicle, part } => world.transfer_hold_square(vehicle, part)?,
            Place::Bag => return None,
        };
        let offset = |n: u16, center: u16| u16::try_from(1 + i32::from(n) - i32::from(center)).ok();
        Some(Point {
            x: offset(p.x, world.player.x)?,
            y: offset(p.y, world.player.y)?,
        })
    }

    fn validate(&self, world: &World<'_>, destination: bool) -> Result<()> {
        let view;
        let world = if let Some(dir) = self.end.edge {
            (view, _) = world
                .neighbor_transfer_view(dir)
                .context("no adjacent floor")?;
            &view
        } else {
            world
        };
        ensure!(self.reachable(world), "that place is out of reach");
        if destination {
            world.check_destination(self.end.place)?;
        }
        Ok(())
    }
}

/// Transient square sum surviving `with_parked_area` / `with_edge_combat`
/// ground swaps when neither the floor revision nor item sizes changed.
struct FloorSquareSum {
    at: Point,
    sum: crate::world::items::Sum,
    rev: u64,
    size_stamp: (u64, u64, u64, u64, usize),
}

impl FloorSquareSum {
    fn of(world: &World<'_>, at: Point, sum: crate::world::items::Sum) -> Self {
        Self {
            at,
            sum,
            rev: world.ground_rev(),
            size_stamp: world.cargo_size_stamp(),
        }
    }

    fn matches(&self, world: &World<'_>, at: Point) -> bool {
        !world.sizes_vary()
            && self.at == at
            && self.rev == world.ground_rev()
            && self.size_stamp == world.cargo_size_stamp()
    }

    fn seed_into(&self, world: &mut World<'_>, at: Point) {
        if self.matches(world, at) {
            world.seed_square_sum(at, self.sum);
        }
    }
}

impl World<'_> {
    /// Resolve both ends before accepting item ids or invoking drop hooks.
    pub fn check_transfer_nearby(&self, from: NearbyPlace, to: NearbyPlace) -> Result<()> {
        if from.edge.is_none() && to.edge.is_none() {
            return self.check_transfer(from.place, to.place);
        }
        self.transfer_ready()?;
        ensure!(from != to, "choose two different places");
        Site::resolve(self, from)?.validate(self, false)?;
        Site::resolve(self, to)?.validate(self, true)
    }

    /// Inspect or change physical items only. Paying moves here would tick
    /// the neighboring area's actors instead of the survivor's.
    fn at_site<T>(&mut self, site: &Site, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let Some((zone, at)) = &site.floor else {
            return f(self);
        };
        self.with_parked_area(zone, |w| {
            w.player = *at;
            f(w)
        })
        .context("missing adjacent floor")?
    }

    /// A favorite belongs to the physical id. Check every member of the
    /// selection before changing any, including cargo shared by all areas.
    pub fn set_nearby_favorite(
        &mut self,
        source: NearbyPlace,
        ids: &[u64],
        favorite: bool,
    ) -> Result<()> {
        let site = Site::resolve(self, source)?;
        self.at_site(&site, |w| {
            ensure!(site.reachable(w), "that place is out of reach");
            let items = w.place_items(source.place);
            ensure!(
                !ids.is_empty() && ids.iter().all(|id| items.contains(id)),
                "no such item there"
            );
            for &id in ids {
                w.set_item_favorite(id, favorite)?;
            }
            Ok(())
        })
    }

    /// Physical cargo is global. Only a transfer between two ground squares
    /// on different maps has to detach a batch from one index and reinsert it.
    fn carry_between_sites(
        &mut self,
        id: u64,
        from: &Site,
        to: &Site,
        listed: bool,
        src_sq: &mut Option<FloorSquareSum>,
        dst_sq: &mut Option<FloorSquareSum>,
    ) -> Result<()> {
        let (source, target) = (from.end.place, to.end.place);
        if from.floor.is_none() && to.floor.is_none() {
            return self.carry_over(id, source, target, listed);
        }
        if target == Place::Bag {
            let item = self.at_site(from, |w| w.stow_item(id, source, listed))?;
            self.finish_stow(item);
            return Ok(());
        }
        if let Place::Ground(p) = target {
            let different = from.floor.as_ref().map(|(zone, _)| zone)
                != to.floor.as_ref().map(|(zone, _)| zone);
            let mut non_aging = false;
            let batch = if different && matches!(source, Place::Ground(_)) {
                let home_before = self.items.batches.revision();
                let parked_before = from.floor.as_ref().and_then(|(zone, _)| {
                    self.zones
                        .parked
                        .get(zone)
                        .map(|z| (zone.as_str(), z.ground.batches.revision()))
                });
                let removed = self.at_site(from, |w| {
                    let removed_sum = if let Place::Ground(src_p) = source {
                        src_sq
                            .as_ref()
                            .filter(|s| s.matches(w, src_p))
                            .map(|s| s.sum)
                            .or_else(|| w.cached_square_sum(src_p))
                            .map(|sum| sum.without(w.outer_size(id)))
                    } else {
                        None
                    };
                    let ages = w
                        .items
                        .batch(id)
                        .map_or(true, |(_, batch)| w.food_in(id, &batch));
                    w.items.isolate(id);
                    let batch = w.items.remove_batch(id).context("missing ground item")?;
                    if let (Place::Ground(src_p), Some(Some(left))) = (source, removed_sum) {
                        *src_sq = Some(FloorSquareSum::of(w, src_p, left));
                    } else {
                        *src_sq = None;
                    }
                    Ok((batch, ages))
                })?;
                non_aging = !removed.1;
                if non_aging {
                    self.items
                        .keep_food_clock(home_before, self.items.batches.revision());
                    if let Some((zone, before)) = parked_before {
                        if let Some(after) = self
                            .zones
                            .parked
                            .get(zone)
                            .map(|z| z.ground.batches.revision())
                        {
                            self.items.keep_parked_food_clock(zone, before, after);
                        }
                    }
                }
                Some(removed.0)
            } else {
                None
            };
            let is_detached = batch.is_some();
            let mut placed_non_aging_here = false;
            let mut place = |w: &mut Self| {
                if let Some(mut batch) = batch {
                    let prev_dst = dst_sq.take().filter(|s| s.matches(w, p)).map(|s| s.sum);
                    batch.position = Some(p);
                    w.items.insert_batch(id, batch);
                    if let Some(prev) = prev_dst {
                        let added = w.outer_size(id);
                        w.seed_square_sum(p, prev.add(added));
                    }
                    w.settle_overflowing(p, &[id], false);
                    if w.instance(id).is_some_and(|it| it.position == Some(p)) {
                        placed_non_aging_here = non_aging;
                        if let Some(sum) = w.cached_square_sum(p) {
                            *dst_sq = Some(FloorSquareSum::of(w, p, sum));
                        }
                    }
                    Ok(())
                } else {
                    w.carry_over(id, source, target, listed)
                }
            };
            if let Some((zone, at)) = &to.floor {
                let home_before = self.items.batches.revision();
                let parked_before = self
                    .zones
                    .parked
                    .get(zone)
                    .map(|z| z.ground.batches.revision());
                // A drop can trigger a blast. Keep vehicle sight, fuses and
                // the survivor's actual position on the correct side.
                let res = self
                    .with_edge_combat(zone, |w| {
                        w.player = *at;
                        place(w)
                    })
                    .context("missing adjacent floor")?;
                if is_detached && placed_non_aging_here {
                    self.items
                        .keep_food_clock(home_before, self.items.batches.revision());
                    if let (Some(before), Some(after)) = (
                        parked_before,
                        self.zones
                            .parked
                            .get(zone)
                            .map(|z| z.ground.batches.revision()),
                    ) {
                        self.items.keep_parked_food_clock(zone, before, after);
                    }
                }
                return res;
            }
            let home_before = self.items.batches.revision();
            let res = place(self);
            if is_detached && placed_non_aging_here {
                self.items
                    .keep_food_clock(home_before, self.items.batches.revision());
            }
            return res;
        }
        self.at_site(from, |w| w.carry_over(id, source, target, listed))
    }

    /// Use the same ordering, charge splits, costs and interruption rules for
    /// local moves and for moves through an edge or a corner of the map.
    /// A caller combining several sources must stop on an interruption,
    /// even when the last item from this source has already moved.
    pub fn transfer_nearby(
        &mut self,
        from: NearbyPlace,
        what: TransferWhat<'_>,
        to: NearbyPlace,
    ) -> Result<TransferReport> {
        let run = self.transfer_run(from, what, to)?;
        let mut report = run.report;
        if run.interrupted {
            report.reason = Some(TransferStays::Interrupted);
        }
        Ok(report)
    }

    /// [`World::transfer_nearby`] for a caller that can go on with the rest of
    /// a disturbed transfer, as [`TransferWhat::Rest`].
    pub fn transfer_run(
        &mut self,
        from: NearbyPlace,
        what: TransferWhat<'_>,
        to: NearbyPlace,
    ) -> Result<TransferRun> {
        self.check_transfer_nearby(from, to)?;
        let across = from.edge.is_some() || to.edge.is_some();
        let (source, target) = (Site::resolve(self, from)?, Site::resolve(self, to)?);
        let (ids, mut amount) =
            self.at_site(&source, |w| w.transfer_selection(from.place, what))?;
        self.clear_action_feedback();
        let mut run = TransferRun::default();
        let report = &mut run.report;
        let mut credit = 0;
        let start = self.player;
        let mut src_hold: Option<crate::world::vehicles::HoldSnapshot> = None;
        let mut dst_hold: Option<crate::world::vehicles::HoldSnapshot> = None;
        let mut src_sq: Option<FloorSquareSum> = None;
        let mut dst_sq: Option<FloorSquareSum> = None;
        let ensure_hold = |world: &World<'_>,
                           slot: &mut Option<crate::world::vehicles::HoldSnapshot>,
                           vehicle: u32,
                           part: usize|
         -> Option<()> {
            let epoch = world.cargo_epoch();
            let stamp = world.cargo_size_stamp();
            let fresh = slot.as_ref().is_some_and(|h| {
                h.vehicle == vehicle && h.part == part && h.epoch == epoch && h.stamp == stamp
            });
            if !fresh {
                *slot = world.hold_snapshot(vehicle, part);
            }
            slot.as_ref().map(|_| ())
        };
        for id in ids {
            if amount == 0 {
                break;
            }
            // Refresh cached hold snapshots only when an external mutation occurred.
            if let Place::Hold { vehicle, part } = from.place {
                let _ = ensure_hold(self, &mut src_hold, vehicle, part);
                debug_assert_eq!(
                    src_hold.as_ref().is_some_and(|h| h.members.contains(&id)),
                    self.hold_has(vehicle, part, id)
                );
            }
            if let Place::Hold { vehicle, part } = to.place {
                let _ = ensure_hold(self, &mut dst_hold, vehicle, part);
                debug_assert_eq!(
                    dst_hold.as_ref().and_then(|h| h.room()),
                    self.hold_room(vehicle, part)
                );
            }
            let src_has_cached = match from.place {
                Place::Hold { vehicle, part } => Some(src_hold.as_ref().is_some_and(|h| {
                    h.vehicle == vehicle && h.part == part && h.members.contains(&id)
                })),
                _ => None,
            };
            let dst_space_cached = match to.place {
                Place::Hold { .. } => {
                    let room = dst_hold.as_ref().and_then(|h| h.room());
                    room.map(|(free_ml, count)| {
                        if count >= super::MAX_ITEMS_IN_SQUARE {
                            super::Space::Full
                        } else {
                            super::Space::Available(Some((free_ml, u64::MAX)))
                        }
                    })
                }
                _ => None,
            };
            let fast_local_target = target.floor.is_none()
                && (source.floor.is_none()
                    || matches!(from.place, Place::Hold { .. })
                    || !matches!(to.place, Place::Ground(_)));
            let space_pre = if fast_local_target {
                if let Some(space) = dst_space_cached {
                    Some(space)
                } else if target.reachable(self) {
                    if let (Place::Ground(dst_p), Some(s)) = (to.place, dst_sq.as_ref()) {
                        s.seed_into(self, dst_p);
                    }
                    let space = self.transfer_space(to.place)?;
                    if let Place::Ground(dst_p) = to.place {
                        if let Some(sum) = self.cached_square_sum(dst_p) {
                            dst_sq = Some(FloorSquareSum::of(self, dst_p, sum));
                        }
                    }
                    Some(space)
                } else {
                    None
                }
            } else {
                None
            };
            let mut prepared = None;
            let mut skipped = false;
            if across
                && !run.interrupted
                && (self.player != start || self.transfer_ready().is_err())
            {
                run.interrupted = true;
            }
            if fast_local_target && !run.interrupted {
                let src_info = self.at_site(&source, |w| {
                    let Some(units) = w.stored_item(id).map(|_| w.item_units(id)) else {
                        return Ok(None);
                    };
                    let want = units.min(amount);
                    if w.fixed_item_to(id, from.place, to) {
                        return Ok(Some((units, want, 0, Some(TransferStays::Fixed))));
                    }
                    let reachable = (from.edge.is_none() || source.reachable(w))
                        && match (from.place, src_has_cached) {
                            (Place::Hold { .. }, Some(has)) => {
                                has && w.place_in_reach(from.place) && w.can_be_moved(id)
                            }
                            _ => w.lies_at(id, from.place),
                        };
                    let Some(space) = space_pre.as_ref().filter(|_| reachable) else {
                        return Ok(Some((units, want, 0, Some(TransferStays::NoRoom))));
                    };
                    let space = match space {
                        super::Space::Full => super::Space::Full,
                        super::Space::Available(lim) => super::Space::Available(*lim),
                    };
                    let (n, reason) =
                        w.transfer_room_in(&Moving { id, want }, Some(from.place), space)?;
                    if n > 0 && n < units && !w.divisible(id) {
                        return Ok(Some((units, want, 0, Some(TransferStays::Fixed))));
                    }
                    Ok(Some((units, want, n, reason)))
                })?;
                if let Some((units, want, n, reason)) = src_info {
                    amount -= want;
                    report.left += want - n;
                    report.reason = report.reason.or(reason);
                    if n == 0 {
                        skipped = true;
                    } else {
                        prepared = Some((units, n));
                    }
                } else {
                    continue;
                }
            } else {
                // Coalesce source checks to minimize `with_parked_area` swaps.
                enum SrcStep {
                    Missing,
                    Interrupted(u32),
                    Done {
                        want: u32,
                        reason: Option<TransferStays>,
                    },
                    NeedSpace {
                        units: u32,
                        want: u32,
                    },
                    Ready {
                        units: u32,
                        want: u32,
                        n: u32,
                        reason: Option<TransferStays>,
                    },
                }
                let step = self.at_site(&source, |w| {
                    let Some(units) = w.stored_item(id).map(|_| w.item_units(id)) else {
                        return Ok(SrcStep::Missing);
                    };
                    let want = units.min(amount);
                    if run.interrupted {
                        return Ok(SrcStep::Interrupted(want));
                    }
                    if w.fixed_item_to(id, from.place, to) {
                        return Ok(SrcStep::Done {
                            want,
                            reason: Some(TransferStays::Fixed),
                        });
                    }
                    let src_ok = (from.edge.is_none() || source.reachable(w))
                        && match (from.place, src_has_cached) {
                            (Place::Hold { .. }, Some(has)) => {
                                has && w.place_in_reach(from.place) && w.can_be_moved(id)
                            }
                            _ => w.lies_at(id, from.place),
                        };
                    if !src_ok {
                        return Ok(SrcStep::Done {
                            want,
                            reason: Some(TransferStays::NoRoom),
                        });
                    }
                    if let Some(space) = dst_space_cached {
                        let (n, reason) =
                            w.transfer_room_in(&Moving { id, want }, Some(from.place), space)?;
                        if n > 0 && n < units && !w.divisible(id) {
                            return Ok(SrcStep::Done {
                                want,
                                reason: Some(TransferStays::Fixed),
                            });
                        }
                        return Ok(SrcStep::Ready {
                            units,
                            want,
                            n,
                            reason,
                        });
                    }
                    Ok(SrcStep::NeedSpace { units, want })
                })?;
                match step {
                    SrcStep::Missing => continue,
                    SrcStep::Interrupted(want) => {
                        amount -= want;
                        report.left += want;
                        run.rest.push(id);
                        run.pending += want;
                        continue;
                    }
                    SrcStep::Done { want, reason } => {
                        amount -= want;
                        report.left += want;
                        report.reason = report.reason.or(reason);
                        skipped = true;
                    }
                    SrcStep::Ready {
                        units,
                        want,
                        n,
                        reason,
                    } => {
                        amount -= want;
                        report.left += want - n;
                        report.reason = report.reason.or(reason);
                        if n == 0 {
                            skipped = true;
                        } else {
                            prepared = Some((units, n));
                        }
                    }
                    SrcStep::NeedSpace { units, want } => {
                        amount -= want;
                        let space = self.at_site(&target, |w| {
                            if !target.reachable(w)
                                || (across && w.check_destination(to.place).is_err())
                            {
                                return Ok(None);
                            }
                            if let (Place::Ground(dst_p), Some(s)) = (to.place, dst_sq.as_ref()) {
                                s.seed_into(w, dst_p);
                            }
                            let space = w.transfer_space(to.place)?;
                            if let Place::Ground(dst_p) = to.place {
                                if let Some(sum) = w.cached_square_sum(dst_p) {
                                    dst_sq = Some(FloorSquareSum::of(w, dst_p, sum));
                                }
                            }
                            Ok(Some(space))
                        })?;
                        let (n, reason) = self.at_site(&source, |w| {
                            let Some(space) = space else {
                                return Ok((0, Some(TransferStays::NoRoom)));
                            };
                            let (n, reason) =
                                w.transfer_room_in(&Moving { id, want }, Some(from.place), space)?;
                            if n > 0 && n < units && !w.divisible(id) {
                                return Ok((0, Some(TransferStays::Fixed)));
                            }
                            Ok((n, reason))
                        })?;
                        report.left += want - n;
                        report.reason = report.reason.or(reason);
                        if n == 0 {
                            skipped = true;
                        } else {
                            prepared = Some((units, n));
                        }
                    }
                }
            }
            if skipped {
                continue;
            }
            let (units, n) = prepared.expect("prepared item");
            let speed = self.speed();
            let listed = n == units;
            let (id, weight, volume, kind) = self.at_site(&source, |w| {
                let id = if listed { id } else { w.divide_pack(id, n)? };
                let kind = w.stored_item(id).map(|it| it.kind);
                let (weight, volume) = w.stored_dimensions(id);
                Ok((id, weight, volume, kind))
            })?;
            let cost = match (from.place, to.place) {
                (_, Place::Bag) => 100,
                (Place::Bag, _) => self.transfer_drop_cost(id)?,
                _ => {
                    let distance = self.distance_to(
                        source.square(self).context("missing source")?,
                        target.square(self).context("missing destination")?,
                    );
                    move_cost(
                        weight,
                        self.load().capacity_mg,
                        self.weapon().is_some(),
                        distance,
                    )
                }
            };
            self.carry_between_sites(id, &source, &target, listed, &mut src_sq, &mut dst_sq)?;
            if listed {
                let after_epoch = self.cargo_epoch();
                let after_stamp = self.cargo_size_stamp();
                if let (Place::Hold { .. }, Some(h)) = (from.place, src_hold.as_mut()) {
                    if h.members.remove(&id) {
                        h.used_ml = h.used_ml.saturating_sub(volume);
                    }
                    h.epoch = after_epoch;
                    h.stamp = after_stamp;
                }
                if let (Place::Hold { .. }, Some(h)) = (to.place, dst_hold.as_mut()) {
                    if h.members.insert(id) {
                        h.used_ml = h.used_ml.saturating_add(volume);
                    }
                    h.epoch = after_epoch;
                    h.stamp = after_stamp;
                }
            }
            self.invalidate_visibility();
            report.count(n, kind);
            let time = time_for(cost, speed, &mut credit);
            run.interrupted = !self.pay_moved(time, |w| w.player == start);
        }
        if report.moved > 0 {
            self.reset_aim();
        }
        // ACT_MOVE_ITEMS ends a haul with nothing left to haul (1103).
        if report.moved > 0
            && from.place != Place::Bag
            && to.place != Place::Bag
            && self.hauling()
            && self.haulable_at(self.player).is_empty()
        {
            self.stop_haul();
        }
        Ok(run)
    }
}
