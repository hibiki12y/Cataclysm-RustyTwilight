//! A pickup across a scenario border must charge the survivor's own map.
//! Only the inspection and transfer of the item run on the adjacent floor.
use super::{time_for, Moving, TransferPlace as Place, TransferReport, TransferStays};
use crate::{world::gates, Direction, Point, World};
use anyhow::{ensure, Context, Result};

impl<'a> World<'a> {
    pub(super) fn transfer_neighbor(&self, dir: Direction) -> Option<(String, Point)> {
        if !self.in_wave(gates::B_SCENARIO_NEIGHBORS) || self.transfer_ready().is_err() {
            return None;
        }
        self.scenario_neighbor(dir)
    }

    fn neighbor_source(&self, dir: Direction) -> Option<(String, Point)> {
        let (id, at) = self.transfer_neighbor(dir)?;
        let floor = self.zones.parked.get(&id)?;
        // Do not copy a floor for an empty square, even on a daylight map.
        (floor.ground.stack(at).is_some() || self.vehicle_in_zone(&id, at).is_some())
            .then_some((id, at))
    }

    /// Read the exact local stack and stationary cargo without advancing
    /// the area, moving the survivor or exposing any other square as loot.
    pub fn neighbor_pickup_view(&self, dir: Direction) -> Option<(Self, Point)> {
        let (id, at) = self.neighbor_source(dir)?;
        self.transfer_view(id, at)
    }

    /// A neighboring floor for the advanced inventory, including an empty
    /// square that can receive items. Only `at` is on the survivor's ring.
    pub fn neighbor_transfer_view(&self, dir: Direction) -> Option<(Self, Point)> {
        let (id, at) = self.transfer_neighbor(dir)?;
        self.transfer_view(id, at)
    }

    fn transfer_view(&self, id: String, at: Point) -> Option<(Self, Point)> {
        let mut view = self.clone();
        let mut floor = view.zones.parked.remove(&id)?;
        view.swap_area_contents(std::sync::Arc::make_mut(&mut floor));
        view.zones.active = Some(id.clone());
        view.mounts = None;
        view.player = at;
        view.swap_parked_fields(&id);
        view.refresh_vehicle_sight();
        Some((view, at))
    }

    /// Resolve the original stack again, then pay per physical item on
    /// the survivor's floor. Never use a client-supplied location as the
    /// player position and never substitute another stack after a turn.
    pub fn pickup_from_neighbor(
        &mut self,
        dir: Direction,
        id: u64,
        want: u32,
    ) -> Result<TransferReport> {
        let (area, at) = self.neighbor_source(dir).context("no adjacent items")?;
        let here = self.player;
        let (from, ids) = self
            .with_parked_area(&area, |w| {
                w.player = at;
                let from = w
                    .transfer_places()
                    .into_iter()
                    .find(|&place| {
                        let points_here = match place {
                            Place::Bag => false,
                            Place::Ground(p) => p == at,
                            Place::Hold { vehicle, part } => {
                                w.transfer_hold_square(vehicle, part) == Some(at)
                            }
                        };
                        points_here && w.place_items(place).contains(&id)
                    })
                    .context("item not on the adjacent square")?;
                let ids = w
                    .place_groups(from)
                    .into_iter()
                    .find(|group| group.first() == Some(&id))
                    .context("missing adjacent stack")?;
                let units = ids
                    .iter()
                    .map(|&id| w.item_units(id))
                    .fold(0, u32::saturating_add);
                ensure!((1..=units).contains(&want), "invalid pickup count");
                Ok::<_, anyhow::Error>((from, ids))
            })
            .context("missing adjacent floor")??;
        self.clear_action_feedback();
        let mut report = TransferReport {
            left: want,
            ..Default::default()
        };
        let mut credit = 0;
        for id in ids {
            if report.left == 0 {
                break;
            }
            let speed = self.speed();
            let item = self
                .with_parked_area(&area, |w| {
                    w.player = at;
                    if !w.transfer_places().contains(&from) || !w.place_items(from).contains(&id) {
                        report.reason = Some(TransferStays::NoRoom);
                        return Ok(None);
                    }
                    let units = w.item_units(id);
                    let count = units.min(report.left);
                    let (mut moved, mut reason) = if w.fixed_item(id, from, Place::Bag) {
                        (0, Some(TransferStays::Fixed))
                    } else {
                        w.transfer_room(&Moving { id, want: count }, Some(from), Place::Bag)?
                    };
                    if moved > 0 && moved < units && !w.divisible(id) {
                        (moved, reason) = (0, Some(TransferStays::Fixed));
                    }
                    report.reason = reason;
                    if moved == 0 {
                        return Ok(None);
                    }
                    let whole = moved == units;
                    let id = if whole { id } else { w.divide_pack(id, moved)? };
                    let item = w.stow_item(id, from, whole)?;
                    report.count(moved, Some(item.kind));
                    report.left -= moved;
                    Ok::<_, anyhow::Error>(Some(item))
                })
                .context("missing adjacent floor")??;
            let Some(item) = item else { break };
            self.finish_stow(item);
            self.invalidate_visibility();
            if !self.pay_moved(time_for(100, speed, &mut credit), |w| w.player == here) {
                report.reason = Some(TransferStays::Interrupted);
                break;
            }
            if report.reason.is_some() {
                break;
            }
        }
        if report.moved > 0 {
            self.reset_aim();
        }
        Ok(report)
    }
}
