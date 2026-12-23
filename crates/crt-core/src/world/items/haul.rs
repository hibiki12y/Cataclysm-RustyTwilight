//! BN's hauling (handle_action.cpp `haul`, game::start_hauling): while it is
//! on, the loose items under the survivor come along with every step, down the
//! stairs and over the edge of a map, at the cost of pickup::cost_to_move_item.
//! There is no list of hauled items: what lies on the square just left is taken.
use std::cmp::Reverse;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{
    has_flag,
    transfer::{move_cost, time_for},
    Batch, Ground, ItemDrop, World,
};
use crate::{
    world::{features::subsystem::Subsystem, gates},
    Point,
};

/// The haul that is on.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Haul {
    /// Where the items lie. Any move other than a step breaks the haul.
    at: Point,
    /// The floor and square that a change of map left behind, until the
    /// landing is paid.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    from: Option<Trail>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Trail {
    zone: String,
    at: Point,
}

impl Subsystem for Haul {
    fn wave() -> u16 {
        gates::UI_ADVANCED_INVENTORY
    }

    fn pass(world: &mut World<'_>, _: u64) {
        let Some(at) = world.features.haul.as_ref().map(|haul| haul.at) else {
            return;
        };
        if at != world.player
            || world.hp == 0
            || world.is_riding()
            || world.boarded_vehicle().is_some()
            || world.vehicle_at(world.player).is_some()
        {
            world.stop_haul();
        }
    }

    /// Running, prone, a grab, the shell and an empty square are all states
    /// that play can reach, because free changes do not end a haul.
    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        ensure!(world.survivor().is_some(), "only a survivor hauls");
        ensure!(world.map().at(self.at).is_some(), "haul outside the map");
        if let Some(trail) = &self.from {
            ensure!(trail.zone != world.active_zone(), "haul from this floor");
            let map = world.zone_map(&trail.zone).context("haul from no floor")?;
            ensure!(map.at(trail.at).is_some(), "haul from outside the map");
        }
        Ok(())
    }
}

/// Why hauling cannot start, or cannot be switched.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HaulBlock {
    Shell,
    Riding,
    Vehicle,
    DeepWater,
    NoItems,
    Nothing,
}

/// What a step did to the hauled items. A pack of charges is one item.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HaulReport {
    pub moved: u32,
    /// Put on a square near by, because the own one was full.
    pub spilled: u32,
    pub left: u32,
    /// No square near by took them.
    pub lost: u32,
    pub stopped: bool,
}

impl World<'_> {
    pub fn hauling(&self) -> bool {
        !self.is_riding()
            && self
                .features
                .haul
                .as_ref()
                .is_some_and(|haul| haul.at == self.player)
    }

    /// The hauling of the last action. It is not saved.
    pub fn haul_report(&self) -> Option<&HaulReport> {
        self.haul_report.as_ref()
    }

    /// Whether hauling can start here, with BN's checks in BN's order.
    pub fn haul_check(&self) -> Result<(), HaulBlock> {
        if self.mutation_powered("SHELL2") {
            return Err(HaulBlock::Shell);
        }
        if self.is_riding() {
            return Err(HaulBlock::Riding);
        }
        if self.vehicle_at(self.player).is_some() {
            return Err(HaulBlock::Vehicle);
        }
        let cell = self.map.at(self.player).ok_or(HaulBlock::NoItems)?;
        if has_flag(cell, "DEEP_WATER") {
            return Err(HaulBlock::DeepWater);
        }
        if !self.can_drop_at(self.player) {
            return Err(HaulBlock::NoItems);
        }
        if self.haulable_at(self.player).is_empty() {
            return Err(HaulBlock::Nothing);
        }
        Ok(())
    }

    /// Start or stop hauling. It takes no time. True if it is on now.
    pub fn toggle_haul(&mut self) -> Result<bool> {
        ensure!(
            self.in_wave(gates::UI_ADVANCED_INVENTORY),
            "this game has no hauling"
        );
        ensure!(self.hp > 0 && self.survivor.is_some(), "you cannot haul");
        let on = self.hauling();
        let check = self.haul_check();
        ensure!(
            !matches!(check, Err(HaulBlock::Shell)),
            "you cannot haul things while you are in your shell"
        );
        ensure!(
            !matches!(check, Err(HaulBlock::Riding)),
            "you cannot haul things while you are riding"
        );
        self.haul_report = None;
        if on {
            self.features.haul = None;
            return Ok(false);
        }
        check.map_err(|block| anyhow::anyhow!("you cannot haul here: {block:?}"))?;
        self.features.haul = Some(Box::new(Haul {
            at: self.player,
            from: None,
        }));
        Ok(true)
    }

    /// The loose items of a square that a haul takes along.
    pub(in crate::world) fn haulable_at(&self, p: Point) -> Vec<u64> {
        self.instances()
            .filter(|it| {
                it.position == Some(p)
                    && !self.stays_on_floor(it.kind, p)
                    && !self.item_definition(it.kind).is_some_and(|d| d.liquid)
            })
            .map(|it| it.id)
            .collect()
    }

    pub(crate) fn stop_haul(&mut self) {
        if self.features.haul.take().is_some() {
            self.haul_report
                .get_or_insert_with(Default::default)
                .stopped = true;
        }
    }

    /// A change of map on foot: the items follow once the landing is paid. A
    /// vehicle that drives across ends the haul.
    pub(in crate::world) fn haul_across(&mut self, zone: &str, from: Point, driven: bool) {
        let landing = self.player;
        let Some(haul) = self.features.haul.as_mut() else {
            return;
        };
        if driven || haul.at != from {
            self.stop_haul();
            return;
        }
        haul.at = landing;
        haul.from = Some(Trail {
            zone: zone.to_owned(),
            at: from,
        });
    }

    /// Before a step: the square that the items come from, or nothing if the
    /// survivor does not haul or the target ends the haul.
    pub(in crate::world) fn haul_step(&mut self, target: Point) -> Option<Point> {
        if !self.hauling() {
            return None;
        }
        let deep = self
            .map
            .at(target)
            .is_some_and(|cell| has_flag(cell, "DEEP_WATER"));
        if deep || self.vehicle_at(target).is_some() || !self.can_drop_at(target) {
            self.stop_haul();
            return None;
        }
        let haul = self.features.haul.as_mut()?;
        haul.at = target;
        haul.from = None;
        Some(self.player)
    }

    /// The cost and clock of one item, which lies on its new square already.
    /// False: the haul ends here for this step.
    fn pay_haul(&mut self, cost: u32, speed: u32, credit: &mut u64) -> bool {
        let time = time_for(cost, speed, credit);
        let here = self.player;
        self.pay_moved(time, |w| w.player == here) && self.hauling()
    }

    /// Settle a hauled item on the square of the survivor and count it.
    fn settle_hauled(&mut self, id: u64) {
        let here = self.player;
        let drop = self.settle_overflowing(here, &[id], false);
        let report = self.haul_report.get_or_insert_with(Default::default);
        match drop {
            ItemDrop::Placed { at, .. } if at != here => report.spilled += 1,
            ItemDrop::Placed { .. } | ItemDrop::Merged { .. } => report.moved += 1,
            ItemDrop::Destroyed | ItemDrop::Refused => report.lost += 1,
        }
    }

    fn haul_cost(&self, id: u64) -> u32 {
        let weight = self.instance(id).map_or(0, |it| self.dimensions(it).0);
        move_cost(weight, self.load().capacity_mg, self.weapon().is_some(), 1)
    }

    /// Stop when the last step left nothing under the survivor to haul.
    fn end_empty_haul(&mut self) {
        if self.hauling() && self.haulable_at(self.player).is_empty() {
            self.stop_haul();
        }
    }

    /// After a step: bring what lies on the square just left, `old`.
    pub(in crate::world) fn follow_haul(&mut self, old: Point) {
        if !self.hauling() || self.hp == 0 {
            return;
        }
        let mut ids = self.haulable_at(old);
        if ids.is_empty() {
            self.stop_haul();
            return;
        }
        ids.sort_by_key(|&id| Reverse(id));
        let mut credit = 0;
        for (index, &id) in ids.iter().enumerate() {
            let cost = self.haul_cost(id);
            let speed = self.speed();
            let batch = self.items.isolate(id);
            let (kind, count) = (batch.kind, batch.count);
            batch.position = Some(self.player);
            self.items.remove_ground(old, kind, count);
            self.items.add_ground(self.player, kind, count);
            self.invalidate_visibility();
            self.settle_hauled(id);
            if !self.pay_haul(cost, speed, &mut credit) {
                let left = (ids.len() - index - 1) as u32;
                self.haul_report.get_or_insert_with(Default::default).left += left;
                break;
            }
        }
        self.end_empty_haul();
    }

    /// After a paid change of map: bring the items of the square left on the
    /// parked floor, one at a time, as the steps do.
    pub(in crate::world) fn follow_trail(&mut self) {
        let Some(trail) = self
            .features
            .haul
            .as_mut()
            .and_then(|haul| haul.from.take())
        else {
            return;
        };
        if !self.hauling() || self.hp == 0 {
            return;
        }
        let Some(floor) = self.zones.parked.get(&trail.zone) else {
            return;
        };
        let pile = floor
            .ground
            .stacks
            .get(&trail.at)
            .cloned()
            .unwrap_or_default();
        let mut ids: Vec<u64> = floor
            .ground
            .batches
            .iter()
            .filter(|(_, b)| {
                b.position == Some(trail.at)
                    && !self.deployed_in(b.kind, &pile)
                    && !self.item_definition(b.kind).is_some_and(|d| d.liquid)
            })
            .flat_map(|(&first, b)| first..first + u64::from(b.units()))
            .collect();
        if ids.is_empty() {
            self.stop_haul();
            return;
        }
        ids.sort_by_key(|&id| Reverse(id));
        let mut credit = 0;
        for (index, &id) in ids.iter().enumerate() {
            let speed = self.speed();
            self.fetch_parked(&trail, id);
            let cost = self.haul_cost(id);
            self.settle_hauled(id);
            if !self.pay_haul(cost, speed, &mut credit) {
                let left = (ids.len() - index - 1) as u32;
                self.haul_report.get_or_insert_with(Default::default).left += left;
                break;
            }
        }
        self.end_empty_haul();
    }

    /// Bring one item of a parked floor to the survivor's square. The other
    /// members of its batch keep their ids and the rot of the parked time.
    fn fetch_parked(&mut self, trail: &Trail, id: u64) {
        let Some((first, batch)) = self
            .zones
            .parked
            .get(&trail.zone)
            .and_then(|floor| floor.ground.batches.range(..=id).next_back())
            .map(|(&first, &batch)| (first, batch))
        else {
            return;
        };
        // The rot of the parked clock is stored under the first id, so it
        // must reach the batch before the batch is divided.
        let mut aging = Ground {
            batches: [(first, batch)].into(),
            stacks: Default::default(),
        };
        self.resume_food_temperature(&mut aging);
        let batch = aging.batches[&first];
        let floor = self.zones.parked.get_mut(&trail.zone).expect("found floor");
        let ground = &mut std::sync::Arc::make_mut(floor).ground;
        let mut taken = batch;
        if batch.units() > 1 {
            let before = (id - first) as u16;
            let after = batch.count - before - 1;
            let segment = |count| Batch { count, ..batch };
            ground.batches.remove(&first);
            if before > 0 {
                ground.batches.insert(first, segment(before));
            }
            if after > 0 {
                ground.batches.insert(id + 1, segment(after));
            }
            taken = segment(1);
        } else {
            ground.batches.remove(&first);
        }
        let stack = ground.stacks.get_mut(&trail.at).expect("parked stack");
        let row = stack
            .iter_mut()
            .find(|(kind, _)| *kind == taken.kind)
            .expect("parked kind");
        row.1 -= taken.count;
        stack.retain(|(_, count)| *count != 0);
        if stack.is_empty() {
            ground.stacks.remove(&trail.at);
        }
        taken.position = Some(self.player);
        self.items.add_ground(self.player, taken.kind, taken.count);
        self.items.batches.insert(id, taken);
        self.invalidate_visibility();
    }
}
