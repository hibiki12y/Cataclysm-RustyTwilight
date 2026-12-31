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

/// The items that a disturbed haul has not brought yet.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HaulRest {
    /// The parked floor where they lie. None: the floor of the survivor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    zone: Option<String>,
    at: Point,
    /// In the order in which they come.
    ids: Vec<u64>,
}

impl HaulRest {
    pub fn count(&self) -> u32 {
        u32::try_from(self.ids.len()).unwrap_or(u32::MAX)
    }

    /// Whether a save can hold this.
    pub fn valid(&self) -> bool {
        !self.ids.is_empty() && self.ids.windows(2).all(|pair| pair[0] > pair[1])
    }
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
        if !self.in_wave(gates::UI_ADVANCED_INVENTORY) {
            return Err(HaulBlock::Nothing);
        }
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
        self.ground_instances_at(p)
            .filter(|it| {
                !self.stays_on_floor(it.kind, p)
                    && self.foreign_item(it.id).is_none()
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
        // A border square is an ordinary step in BN (game::place_player), with
        // its stops. Its stairs (game::vertical_move) have none of them.
        let level = self.zones.parked.get(zone).map(|z| z.map.elevation());
        if level == Some(self.map.elevation()) && self.refuses_haul(landing) {
            self.stop_haul();
            return;
        }
        let Some(haul) = self.features.haul.as_mut() else {
            return;
        };
        haul.from = Some(Trail {
            zone: zone.to_owned(),
            at: from,
        });
    }

    /// Whether a step to `target` ends a haul.
    fn refuses_haul(&self, target: Point) -> bool {
        let deep = self
            .map
            .at(target)
            .is_some_and(|cell| has_flag(cell, "DEEP_WATER"));
        deep || self.vehicle_at(target).is_some() || !self.can_drop_at(target)
    }

    /// End a haul without a word, for a change of map that would clear it.
    /// [`World::tell_haul_stopped`] gives the word afterwards.
    pub(crate) fn abandon_haul(&mut self) -> bool {
        self.features.haul.take().is_some()
    }

    pub(crate) fn tell_haul_stopped(&mut self) {
        self.haul_report
            .get_or_insert_with(Default::default)
            .stopped = true;
    }

    /// Before a step: the square that the items come from, or nothing if the
    /// survivor does not haul or the target ends the haul.
    pub(in crate::world) fn haul_step(&mut self, target: Point) -> Option<Point> {
        if !self.hauling() {
            return None;
        }
        if self.refuses_haul(target) {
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
            ItemDrop::Placed { at, .. } | ItemDrop::Merged { at, .. } if at != here => {
                report.spilled += 1;
            }
            ItemDrop::Placed { .. } | ItemDrop::Merged { .. } => report.moved += 1,
            ItemDrop::Destroyed | ItemDrop::Refused => {
                report.lost += 1;
                // A pack of bandages is one item. Nothing of it may stay.
                while self.instance(id).is_some() {
                    self.dismiss_item(id);
                }
            }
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
        self.bring_hauled(old, &ids);
    }

    /// Bring these items of another square of this floor, one at a time.
    fn bring_hauled(&mut self, old: Point, ids: &[u64]) {
        let mut credit = 0;
        for (index, &id) in ids.iter().enumerate() {
            // The time of an earlier item can end this one. BN skips it.
            if self
                .instance(id)
                .map_or(true, |it| it.position != Some(old))
            {
                continue;
            }
            let cost = self.haul_cost(id);
            let speed = self.speed();
            self.items.isolate(id);
            self.items.move_batch_to(id, Some(self.player));
            self.invalidate_visibility();
            self.settle_hauled(id);
            if !self.pay_haul(cost, speed, &mut credit) {
                self.leave_hauled(None, old, &ids[index + 1..]);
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
        let Some(tile) = floor.ground.stacks.get(&trail.at) else {
            self.stop_haul();
            return;
        };
        let mut ids: Vec<u64> = tile
            .batches
            .iter()
            .filter_map(|&first| {
                let b = floor.ground.batches[&first];
                (!self.deployed_in(b.kind, &tile.stacks)
                    && !self.item_definition(b.kind).is_some_and(|d| d.liquid))
                .then_some((first, b))
            })
            .flat_map(|(first, b)| (0..u64::from(b.units())).map(move |n| first + n))
            .collect();
        if ids.is_empty() {
            self.stop_haul();
            return;
        }
        ids.sort_by_key(|&id| Reverse(id));
        self.bring_parked(&trail, &ids);
    }

    /// Bring these items of a parked floor, one at a time.
    fn bring_parked(&mut self, trail: &Trail, ids: &[u64]) {
        let mut credit = 0;
        for (index, &id) in ids.iter().enumerate() {
            let speed = self.speed();
            // The time of an earlier item can end this one. BN skips it.
            if !self.fetch_parked(trail, id) {
                continue;
            }
            let cost = self.haul_cost(id);
            self.settle_hauled(id);
            if !self.pay_haul(cost, speed, &mut credit) {
                self.leave_hauled(Some(&trail.zone), trail.at, &ids[index + 1..]);
                break;
            }
        }
        self.end_empty_haul();
    }

    /// Something ended the haul of this step before these items came.
    fn leave_hauled(&mut self, zone: Option<&str>, at: Point, ids: &[u64]) {
        self.haul_report.get_or_insert_with(Default::default).left += ids.len() as u32;
        self.haul_rest = (!ids.is_empty() && self.hauling()).then(|| HaulRest {
            zone: zone.map(str::to_owned),
            at,
            ids: ids.to_vec(),
        });
    }

    /// What the last action could not bring because something disturbed it, for
    /// [`World::haul_on`]. The report does not count these items as left any
    /// more, so whoever drops them has to tell the player.
    pub fn take_haul_rest(&mut self) -> Option<HaulRest> {
        let rest = self.haul_rest.take().filter(|_| self.hauling())?;
        if let Some(report) = &mut self.haul_report {
            report.left = report.left.saturating_sub(rest.count());
        }
        Some(rest)
    }

    /// Bring what [`World::take_haul_rest`] gave, without another step.
    pub fn haul_on(&mut self, rest: &HaulRest) -> Result<()> {
        ensure!(self.hp > 0 && self.hauling(), "no haul to go on with");
        // One command can go on several times, and it tells the sum.
        let report = self.haul_report.take();
        self.clear_action_feedback();
        self.haul_report = report;
        match &rest.zone {
            None => self.bring_hauled(rest.at, &rest.ids),
            Some(zone) => {
                let trail = Trail {
                    zone: zone.clone(),
                    at: rest.at,
                };
                self.bring_parked(&trail, &rest.ids);
            }
        }
        Ok(())
    }

    /// Bring one item of a parked floor to the survivor's square. The other
    /// members of its batch keep their ids and the rot of the parked time.
    /// False if the item is gone.
    fn fetch_parked(&mut self, trail: &Trail, id: u64) -> bool {
        let Some((first, batch)) = self
            .zones
            .parked
            .get(&trail.zone)
            .and_then(|floor| floor.ground.batches.range(..=id).next_back())
            .map(|(&first, &batch)| (first, batch))
            .filter(|&(first, batch)| {
                id - first < u64::from(batch.units()) && batch.position == Some(trail.at)
            })
        else {
            return false;
        };
        // The rot of the parked clock is stored under the first id, so it
        // must reach the batch before the batch is divided.
        let mut aging = Ground {
            batches: super::batch_index::BatchIndex::from_map([(first, batch)].into(), 0),
            stacks: Default::default(),
        };
        self.resume_food_temperature(&mut aging);
        let batch = aging.batches[&first];
        let floor = self.zones.parked.get_mut(&trail.zone).expect("found floor");
        let ground = &mut std::sync::Arc::make_mut(floor).ground;
        let mut taken = batch;
        let tile = ground.stacks.get_mut(&trail.at).expect("parked stack");
        if batch.units() > 1 {
            let before = (id - first) as u16;
            let after = batch.count - before - 1;
            let segment = |count| Batch { count, ..batch };
            ground.batches.remove(&first);
            if before > 0 {
                ground.batches.insert(first, segment(before));
            } else {
                tile.remove_id(first, batch.kind);
            }
            if after > 0 {
                ground.batches.insert(id + 1, segment(after));
                tile.insert_id(id + 1, batch.kind);
            }
            taken = segment(1);
        } else {
            ground.batches.remove(&first);
            tile.remove_id(first, batch.kind);
        }
        tile.remove_stack(taken.kind, u32::from(taken.count));
        if tile.is_empty() {
            ground.stacks.remove(&trail.at);
        }
        taken.position = Some(self.player);
        self.items.insert_batch(id, taken);
        self.invalidate_visibility();
        true
    }

    /// Bring all items of the square `from` on a parked floor to `to` here.
    pub(in crate::world) fn carry_parked(&mut self, zone: &str, from: Point, to: Point) {
        let Some(floor) = self.zones.parked.get_mut(zone) else {
            return;
        };
        let Some(tile) = floor.ground.stacks.get(&from) else {
            return;
        };
        let firsts: Vec<u64> = tile.batches.iter().copied().collect();
        let ground = &mut std::sync::Arc::make_mut(floor).ground;
        let mut taken = Vec::with_capacity(firsts.len());
        for first in firsts {
            taken.push((first, ground.batches[&first]));
            ground.batches.remove(&first);
        }
        ground.stacks.remove(&from);
        for (first, batch) in taken {
            // As above: the clock of the parked floor is under the first id.
            let mut aging = Ground {
                batches: super::batch_index::BatchIndex::from_map([(first, batch)].into(), 0),
                stacks: Default::default(),
            };
            self.resume_food_temperature(&mut aging);
            let mut batch = aging.batches[&first];
            batch.position = Some(to);
            self.items.insert_batch(first, batch);
        }
        self.invalidate_visibility();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout, MapSpec, Survivor, Wave};
    use serde_json::json;

    const HERE: Point = Point { x: 1, y: 0 };

    /// The survivor on the second square of `row` of the checkout's terrain.
    fn world(row: &str, terrain: serde_json::Value) -> World<'static> {
        let data = checkout::data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":[row],"fill_ter":"t_floor","terrain":terrain}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_manual_pickup(true);
        w
    }

    /// Put one item under the survivor and return its id.
    fn under(w: &mut World<'_>, id: &str, count: u16) -> u64 {
        let kind = w.map.catalog().item_kind(id).unwrap();
        let next = w.items.last_id + 1;
        w.place_ground_stack(HERE, kind, count).unwrap();
        next
    }

    /// A save may hold the highest id there is. Counting the items of its
    /// batch for a change of map must not run past it.
    #[test]
    fn the_highest_item_id_crosses_a_map_edge() {
        let mut w = world("....", json!({}));
        // Only an import, before the first move, has a lower limit.
        w.advance_time(100).unwrap();
        w.items.last_id = u64::MAX - 1;
        let rock = under(&mut w, "rock", 1);
        assert_eq!(rock, u64::MAX);
        assert!(w.toggle_haul().unwrap());
        let cellar = world("....", json!({}));
        w.enter_zone_at("cellar", Some(cellar), HERE).unwrap();
        w.advance_travel(100).unwrap();
        assert_eq!(w.instance(rock).unwrap().position, Some(HERE));
    }

    /// A pack of bandages is one item, though it counts its applications.
    /// Where no square takes it, all of it is gone, not one application.
    #[test]
    fn a_lost_pack_of_bandages_leaves_nothing() {
        // A window frame takes no items, and neither do its neighbors.
        let mut w = world("www", json!({"w":"t_window_frame"}));
        let pack = under(&mut w, "bandages", 3);
        assert_eq!(w.instance(pack).unwrap().count, 3);
        w.settle_hauled(pack);
        assert_eq!(w.haul_report().unwrap().lost, 1);
        assert_eq!(w.instances().count(), 0);
    }

    /// Rounds that join a stack on a neighbor have spilled, not come along.
    #[test]
    fn rounds_that_merge_next_door_count_as_spilled() {
        // The window frame of the survivor takes nothing, the floor does.
        let mut w = world(".w", json!({"w":"t_window_frame"}));
        w.place_item_by_id(Point { x: 0, y: 0 }, "9mm", 1).unwrap();
        let pack = under(&mut w, "9mm", 1);
        w.settle_hauled(pack);
        let report = w.haul_report().unwrap();
        assert_eq!((report.moved, report.spilled), (0, 1));
    }

    /// An interruption on the landing leaves the rest of the pile on the floor
    /// that was left, and the report counts it.
    #[test]
    fn an_interrupted_crossing_leaves_the_rest_of_the_pile() {
        let mut w = world("....", json!({}));
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        for _ in 0..3 {
            under(&mut w, "rock", 1);
        }
        assert!(w.toggle_haul().unwrap());
        let cellar = world("....", json!({}));
        w.enter_zone_at("cellar", Some(cellar), HERE).unwrap();
        let symptoms = crate::world::EffectSymptoms::new(1, 0, 0);
        let mut raw = serde_json::to_value(symptoms).unwrap();
        raw["pending_sleep_seconds"] = json!(60);
        raw["last_sleep_turn"] = json!(1);
        w.needs.as_mut().unwrap().effect_symptoms = Some(serde_json::from_value(raw).unwrap());
        w.advance_travel(100).unwrap();
        let report = w.haul_report().unwrap();
        assert_eq!((report.moved, report.left), (1, 2));
        assert_eq!(w.instances().count(), 1);
        w.snapshot().unwrap();
    }

    /// A survivor who is about to pass out stops the clock after each slice.
    /// The time of an item that has moved is still paid in full.
    #[test]
    fn a_moved_item_is_paid_in_full_while_passing_out() {
        let mut w = world("...........", json!({}));
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.spawn_monster(Point { x: 10, y: 0 }, "mon_zombie")
            .unwrap();
        let symptoms = crate::world::EffectSymptoms::new(1, 0, 0);
        let mut raw = serde_json::to_value(symptoms).unwrap();
        raw["pending_sleep_seconds"] = json!(60);
        raw["last_sleep_turn"] = json!(1);
        w.needs.as_mut().unwrap().effect_symptoms = Some(serde_json::from_value(raw).unwrap());
        assert!(w.passed_out());
        let start = w.elapsed_moves();
        assert!(!w.pay_moved(400, |_| true));
        assert_eq!(w.elapsed_moves() - start, 400);
    }
}
