//! Core devices from BN's Lua scripts: the ore smelter, the CVD diamond
//! coating machine, and the corrupted digital file.
//!
//! The artifact analyzer moved to `items-relic-active`, and the spray can
//! color picker is in `misc-surface-tools`.

mod analyzer;
pub(in crate::world) mod cvd;
pub(in crate::world) mod smelter;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{
    features::subsystem::Subsystem,
    lifecycle::{BirthCause, Newborn, Side},
    World,
};
use crate::{
    gates,
    work::{Answer, Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Worker},
    Point,
};

const CORRUPTED_FILE_ID: &str = "digital_corrupted_file";
const SIGNAL_MAW_ID: &str = "mon_signal_maw";
const CORRUPTED_FILE_MOVES: u32 = 100;

/// Persistent state for active smelters, diamond-coated items, and spent
/// corrupted files. Omitted from saves when empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Devices {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    smelters: BTreeMap<String, BTreeMap<u32, smelter::Smelter>>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    coated: BTreeSet<u64>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    spent_files: BTreeSet<u64>,
}

impl Devices {
    fn is_empty(&self) -> bool {
        self.smelters.is_empty() && self.coated.is_empty() && self.spent_files.is_empty()
    }

    fn prune(&mut self) {
        self.smelters.retain(|_, cells| !cells.is_empty());
    }
}

impl Subsystem for Devices {
    fn wave() -> u16 {
        gates::LUA_CORE_DEVICES
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        for (zone, cells) in &self.smelters {
            ensure!(!cells.is_empty(), "empty smelter map for zone {zone}");
            for (&index, state) in cells {
                state.validate(world)?;
                if zone == world.active_zone() {
                    let width = u32::from(world.map().width());
                    let height = u32::from(world.map().height());
                    let size = width * height;
                    ensure!(index < size, "smelter cell {index} out of bounds in {zone}");
                    let at = Point {
                        x: (index % width) as u16,
                        y: (index / width) as u16,
                    };
                    ensure!(
                        world.furniture_is(at, smelter::FURN_FULL),
                        "active smelter at ({}, {}) missing filled furniture",
                        at.x,
                        at.y
                    );
                }
            }
        }
        for &id in &self.coated {
            ensure!(
                (1..=world.items.last_id).contains(&id),
                "unknown diamond-coated item {id}"
            );
        }
        for &id in &self.spent_files {
            ensure!(
                (1..=world.items.last_id).contains(&id),
                "unknown spent corrupted file {id}"
            );
        }
        Ok(())
    }
}

impl World<'_> {
    pub(super) fn devices_mut(&mut self) -> &mut Devices {
        self.features.devices.get_or_insert_with(Default::default)
    }

    pub(super) fn prune_devices(&mut self) {
        if let Some(devices) = self.features.devices.as_mut() {
            devices.prune();
            if devices.is_empty() {
                self.features.devices = None;
            }
        }
    }

    /// Whether a physical item has been coated by the CVD machine.
    pub fn is_diamond_coated(&self, id: u64) -> bool {
        self.features
            .devices
            .as_deref()
            .is_some_and(|d| d.coated.contains(&id))
    }

    /// Whether a corrupted digital file has already been opened.
    pub fn is_corrupted_file_spent(&self, id: u64) -> bool {
        self.features
            .devices
            .as_deref()
            .is_some_and(|d| d.spent_files.contains(&id))
    }

    /// Total units of `item_id` carried or on accessible neighboring tiles.
    pub(super) fn available_device_material(&self, item_id: &str) -> u32 {
        let mut total = 0_u32;
        for item in self.instances() {
            let reachable = item.position.map_or(true, |pos| self.can_access_items(pos));
            if reachable && self.item_id(item.kind) == item_id {
                let units = u32::from(self.pack_charges(item.id).unwrap_or(1));
                total = total.saturating_add(units);
            }
        }
        total
    }

    /// Consume `amount` units of `item_id` from carried or accessible tiles.
    /// Caller must verify `available_device_material(item_id) >= amount`.
    pub(super) fn consume_device_material(&mut self, item_id: &str, mut amount: u32) {
        if amount == 0 {
            return;
        }
        let ids: Vec<(u64, u16)> = self
            .instances()
            .filter(|item| {
                item.position.map_or(true, |pos| self.can_access_items(pos))
                    && self.item_id(item.kind) == item_id
            })
            .map(|item| (item.id, self.pack_charges(item.id).unwrap_or(1)))
            .collect();
        for (id, have) in ids {
            if amount == 0 {
                break;
            }
            let take = amount.min(u32::from(have)) as u16;
            self.consume_material(id, take);
            amount -= u32::from(take);
        }
    }

    pub(super) fn cell_index(&self, at: Point) -> Option<u32> {
        let width = self.map().width();
        let height = self.map().height();
        if at.x >= width || at.y >= height {
            return None;
        }
        Some(u32::from(at.y) * u32::from(width) + u32::from(at.x))
    }

    pub(super) fn furniture_is(&self, at: Point, id: &str) -> bool {
        self.map()
            .at(at)
            .and_then(|cell| cell.furniture)
            .is_some_and(|f| f.id == id)
    }
}

pub(super) fn on_foot(world: &World<'_>) -> Result<(), Words> {
    if world.is_riding() {
        return Err(Words::new("탄 채로는 할 수 없습니다.", "Not while riding."));
    }
    Ok(())
}

pub(super) fn square(order: &Order) -> Result<Point, Words> {
    match order.target {
        Target::Square(at) => Ok(at),
        _ => Err(Words::new("장치를 찾을 수 없습니다.", "No device there.")),
    }
}

pub(super) fn in_reach(world: &World<'_>, at: Point) -> Result<(), Words> {
    if world.player.x.abs_diff(at.x) <= 1 && world.player.y.abs_diff(at.y) <= 1 {
        Ok(())
    } else {
        Err(Words::new(
            "장치가 너무 멉니다.",
            "That device is out of reach.",
        ))
    }
}

/// A `mon_signal_maw` released when opening `digital_corrupted_file`.
pub(in crate::world) static CORRUPTED_FILE_SPAWN: BirthCause = BirthCause {
    name: "corrupted_file",
    wave: gates::LUA_CORE_DEVICES,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none() && birth.side == Side::Wild && birth.kind == SIGNAL_MAW_ID
    },
    shape: |_, _| {},
};

fn corrupted_item(world: &World<'_>, order: &Order) -> Result<u64, Words> {
    let Target::Item(id) = order.target else {
        return Err(Words::new("파일을 찾을 수 없습니다.", "The file is gone."));
    };
    let Some(item) = world.instance(id) else {
        return Err(Words::new("파일을 찾을 수 없습니다.", "The file is gone."));
    };
    let reachable = item
        .position
        .map_or(true, |pos| world.can_access_items(pos));
    if !reachable || world.item_id(item.kind) != CORRUPTED_FILE_ID {
        return Err(Words::new(
            "파일을 열 수 없습니다.",
            "The file cannot be opened.",
        ));
    }
    if world.is_corrupted_file_spent(id) {
        return Err(Words::new(
            "미리보기가 사라졌습니다. 잡음만 남아 있습니다.",
            "The preview is gone.  There is only static.",
        ));
    }
    Ok(id)
}

/// Deterministic radius-1 neighbors around `center`.
fn nearby_spawn_tiles(center: Point) -> Vec<Point> {
    let mut out = Vec::with_capacity(8);
    for dy in [-1_i32, 0, 1] {
        for dx in [-1_i32, 0, 1] {
            if dx == 0 && dy == 0 {
                continue;
            }
            let (Some(x), Some(y)) = (
                i32::from(center.x)
                    .checked_add(dx)
                    .and_then(|v| u16::try_from(v).ok()),
                i32::from(center.y)
                    .checked_add(dy)
                    .and_then(|v| u16::try_from(v).ok()),
            ) else {
                continue;
            };
            out.push(Point { x, y });
        }
    }
    out
}

pub(in crate::world) const OPEN_CORRUPTED: Job = Job {
    id: "open_corrupted_file",
    wave: gates::LUA_CORE_DEVICES,
    name: ("손상된 파일 열기", "Open corrupted file"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let (Worker::Survivor, &Target::Item(id)) = (worker, target) else {
            return Vec::new();
        };
        let Some(item) = world.instance(id) else {
            return Vec::new();
        };
        let reachable = item
            .position
            .map_or(true, |pos| world.can_access_items(pos));
        if reachable && world.item_id(item.kind) == CORRUPTED_FILE_ID {
            vec![Choice::default()]
        } else {
            Vec::new()
        }
    },
    plan: |world, order| {
        corrupted_item(world, order)?;
        Ok(Plan {
            moves: CORRUPTED_FILE_MOVES,
            note: None,
        })
    },
    ready: |world, work| corrupted_item(world, &work.order).map(drop),
    check: |world, work| {
        ensure!(
            work.notes.is_null()
                && work.order.pick.is_empty()
                && work.order.answer == Answer::None
                && work.total == CORRUPTED_FILE_MOVES,
            "impossible record of {}",
            work.job
        );
        let Target::Item(id) = work.order.target else {
            anyhow::bail!("corrupted file requires an item target");
        };
        ensure!(
            (1..=world.items.last_id).contains(&id),
            "unknown corrupted file {id}"
        );
        Ok(())
    },
    finish: |world, work| {
        let id = match corrupted_item(world, &work.order) {
            Ok(id) => id,
            Err(words) => {
                return Ok(Finish {
                    said: vec![words],
                    next: None,
                });
            }
        };
        let mut spawned = false;
        for pos in nearby_spawn_tiles(world.player) {
            let young = Newborn {
                kind: SIGNAL_MAW_ID,
                maker: None,
                side: Side::Wild,
                position: pos,
            };
            if world.give_birth(&CORRUPTED_FILE_SPAWN, young).is_ok() {
                spawned = true;
                break;
            }
        }
        if !spawned {
            return Ok(Finish {
                said: vec![Words::new(
                    "화면 안쪽에서 창백한 형체가 밀려나오려 하지만, 나올 공간이 없습니다.",
                    "A pale figure presses against the screen from the inside, but cannot find room to emerge.",
                )],
                next: None,
            });
        }
        world.isolate_item(id);
        world.devices_mut().spent_files.insert(id);
        Ok(Finish {
            said: vec![Words::new(
                "화면에서 창백한 얼굴이 번쩍입니다. 흔들리는 인간 형체가 잡음을 끌며 빠져나옵니다. 기기가 조용해지고 손상된 파일이 사라집니다.",
                "A pale face flashes across the screen.  A wavering human shape pulls itself free, trailing static.  The device falls silent.  The corrupted file is gone.",
            )],
            next: None,
        })
    },
    ..Job::PLAIN
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Cell, Map, Wave};

    const HOME: Point = Point { x: 1, y: 1 };
    const BENCH: Point = Point { x: 2, y: 1 };

    fn yard(furniture: Option<&str>) -> World<'static> {
        let data = crate::catalog::checkout::data();
        let cell = Cell {
            terrain: data.terrain("t_dirt").unwrap(),
            furniture: None,
        };
        let mut cells = vec![cell; 9];
        if let Some(id) = furniture {
            cells[5].furniture = Some(data.furniture(id).unwrap());
        }
        let mut world = World::new(Map::from_cells(data, 3, 3, cells), HOME).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.enable_settlement(Calendar::default()).unwrap();
        world.enable_lifecycle(42).unwrap();
        world
    }

    fn place_charges(world: &mut World<'_>, at: Point, id: &str, charges: u16) {
        let item = world.place_single_by_id(at, id).unwrap();
        world.set_conjured_count(item, charges);
    }

    /// Checks: ore smelter consumes 16 charcoal per ore, converts to filled
    /// state, reports remaining hours before 4h, and yields matching ingots
    /// after 4h while clearing saved state. Why: matches `ore_smelter.lua`.
    /// How: place smelter furniture + ores + charcoal, start, check early,
    /// advance 4h, check again, verify empty state omitted from save.
    #[test]
    fn ore_smelter_full_cycle() {
        let mut world = yard(Some(smelter::FURN_EMPTY));
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Square(BENCH),
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        };

        // No ores: refused without consuming anything.
        assert!(world
            .start_work(smelter::SMELT_START.id, order.clone(), 0)
            .is_err());

        // Add 2 iron_ore and only 16 charcoal (needs 32): refused, nothing consumed.
        world.place_item_by_id(BENCH, "iron_ore", 2).unwrap();
        place_charges(&mut world, BENCH, "charcoal", 16);
        assert!(world
            .start_work(smelter::SMELT_START.id, order.clone(), 0)
            .is_err());
        assert_eq!(world.available_device_material("charcoal"), 16);
        assert_eq!(world.available_device_material("iron_ore"), 2);

        // Add 16 more charcoal (total 32): succeeds.
        place_charges(&mut world, BENCH, "charcoal", 16);
        let report = world
            .start_work(smelter::SMELT_START.id, order.clone(), 100)
            .expect("start smelting");
        assert_eq!(report.end, crate::work::WorkEnd::Finished);
        assert!(world.furniture_is(BENCH, smelter::FURN_FULL));
        assert_eq!(world.available_device_material("charcoal"), 0);
        assert_eq!(world.available_device_material("iron_ore"), 0);
        assert!(world.features.devices.is_some());

        // Subsystem validates active state.
        let initial = yard(Some(smelter::FURN_EMPTY));
        world
            .features
            .devices
            .as_deref()
            .unwrap()
            .validate(&world, &initial)
            .expect("valid smelter state");

        // Check before 4 hours: still smelting.
        world.elapsed_moves += 360_000; // 1 hour
        let check = world
            .start_work(smelter::SMELT_CHECK.id, order.clone(), 100)
            .expect("check early");
        assert!(check.said[0].en.contains("3 hours"));
        assert!(world.furniture_is(BENCH, smelter::FURN_FULL));

        // Advance past 4 hours total: retrieves 2 steel_lump and clears state.
        world.elapsed_moves += smelter::SMELT_DURATION - 360_000;
        let done = world
            .start_work(smelter::SMELT_CHECK.id, order, 100)
            .expect("retrieve");
        assert!(done.said[0].en.contains("retrieve"));
        assert!(world.furniture_is(BENCH, smelter::FURN_EMPTY));
        assert_eq!(world.available_device_material("steel_lump"), 2);
        assert!(world.features.devices.is_none());
    }

    /// Checks: CVD machine rejects missing fuel without consuming anything,
    /// coats an eligible steel blade with plasma + charcoal, and rejects
    /// coating it a second time.
    /// Why: matches `cvd_machine.lua` and `cvd_diamond` requirement.
    #[test]
    fn cvd_machine_coats_steel_blade_once() {
        let data = crate::catalog::checkout::data();
        let mut world = yard(Some(cvd::FURN_CVD));

        let knife_id = world.place_single_by_id(BENCH, "knife_combat").unwrap();
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Square(BENCH),
            pick: knife_id.to_string(),
            tool: None,
            answer: Answer::None,
        };

        // Missing fuel: refused, nothing consumed.
        place_charges(&mut world, BENCH, "plasma", 5);
        assert!(world.start_work(cvd::COAT.id, order.clone(), 0).is_err());
        assert_eq!(world.available_device_material("plasma"), 5);
        assert!(!world.is_diamond_coated(knife_id));

        // Enough fuel: determine required batches from actual item volume.
        let kind = world.instance(knife_id).unwrap().kind;
        let vol = data.definition_for_item(kind).unwrap().volume_ml;
        let batches = cvd::batches_for_volume(vol);
        if batches > 1 {
            place_charges(&mut world, BENCH, "plasma", ((batches - 1) * 5) as u16);
        }
        place_charges(&mut world, BENCH, "charcoal", (batches * 25) as u16);

        let report = world
            .start_work(
                cvd::COAT.id,
                order.clone(),
                batches * cvd::TIME_PER_BATCH_MOVES,
            )
            .expect("coat knife");
        assert_eq!(report.end, crate::work::WorkEnd::Finished);
        assert!(world.is_diamond_coated(knife_id));
        assert_eq!(world.available_device_material("plasma"), 0);
        assert_eq!(world.available_device_material("charcoal"), 0);

        // Coating a second time is refused.
        place_charges(&mut world, BENCH, "plasma", (batches * 5) as u16);
        place_charges(&mut world, BENCH, "charcoal", (batches * 25) as u16);
        assert!(world.start_work(cvd::COAT.id, order, 0).is_err());
    }

    /// Checks: opening a corrupted file spawns `mon_signal_maw` once and
    /// refuses a second attempt with the static message.
    /// Why: matches `corrupted_file.lua`.
    #[test]
    fn corrupted_file_spawns_once() {
        let mut world = yard(None);
        let file_id = world.place_single_by_id(BENCH, CORRUPTED_FILE_ID).unwrap();
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Item(file_id),
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        };
        let before_monsters = world.zombies.len();
        let report = world
            .start_work(OPEN_CORRUPTED.id, order.clone(), CORRUPTED_FILE_MOVES)
            .expect("open corrupted file");
        assert_eq!(report.end, crate::work::WorkEnd::Finished);
        assert!(world.is_corrupted_file_spent(file_id));
        assert!(world.zombies.len() > before_monsters);

        // Second open is refused.
        assert!(world
            .start_work(OPEN_CORRUPTED.id, order, CORRUPTED_FILE_MOVES)
            .is_err());
    }

    fn restored(initial: World<'static>, from: &World<'_>) -> World<'static> {
        let mut copy = initial;
        copy.restore_snapshot(&from.snapshot().expect("snapshot"), |_| {
            anyhow::bail!("no other zones")
        })
        .expect("restore snapshot");
        copy
    }

    /// Checks: active smelter survives snapshot/restore and finishes cleanly
    /// after restore. Why: ensures `features.devices` round-trips through saves.
    #[test]
    fn smelter_snapshot_round_trip() {
        let make = || {
            let mut w = yard(Some(smelter::FURN_EMPTY));
            w.place_item_by_id(BENCH, "iron_ore", 1).unwrap();
            place_charges(&mut w, BENCH, "charcoal", 16);
            w
        };
        let mut world = make();
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Square(BENCH),
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        };
        world
            .start_work(smelter::SMELT_START.id, order.clone(), 100)
            .expect("start smelting");
        let mut copy = restored(make(), &world);
        assert!(copy.furniture_is(BENCH, smelter::FURN_FULL));
        copy.elapsed_moves += smelter::SMELT_DURATION;
        copy.start_work(smelter::SMELT_CHECK.id, order, 100)
            .expect("retrieve after restore");
        assert!(copy.furniture_is(BENCH, smelter::FURN_EMPTY));
        assert_eq!(copy.available_device_material("steel_lump"), 1);
        assert!(copy.features.devices.is_none());
    }

    /// Checks: CVD diamond coating persists across snapshot/restore and cannot
    /// be applied a second time after restore.
    #[test]
    fn cvd_coating_snapshot_round_trip() {
        let data = crate::catalog::checkout::data();
        let make = || {
            let mut w = yard(Some(cvd::FURN_CVD));
            let knife_id = w.place_single_by_id(BENCH, "knife_combat").unwrap();
            let kind = w.instance(knife_id).unwrap().kind;
            let vol = data.definition_for_item(kind).unwrap().volume_ml;
            let batches = cvd::batches_for_volume(vol);
            place_charges(&mut w, BENCH, "plasma", (batches * 5) as u16);
            place_charges(&mut w, BENCH, "charcoal", (batches * 25) as u16);
            (w, knife_id, batches)
        };
        let (mut world, knife_id, batches) = make();
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Square(BENCH),
            pick: knife_id.to_string(),
            tool: None,
            answer: Answer::None,
        };
        world
            .start_work(
                cvd::COAT.id,
                order.clone(),
                batches * cvd::TIME_PER_BATCH_MOVES,
            )
            .expect("coat blade");
        let mut copy = restored(make().0, &world);
        assert!(copy.is_diamond_coated(knife_id));
        assert!(copy.start_work(cvd::COAT.id, order, 100).is_err());
    }

    /// Checks: `OPEN_CORRUPTED` uses `BirthCause` so the spawned
    /// `mon_signal_maw` and `spent_files` survive snapshot/restore cleanly.
    #[test]
    fn corrupted_file_snapshot_round_trip() {
        let make = || {
            let mut w = yard(None);
            let file_id = w.place_single_by_id(BENCH, CORRUPTED_FILE_ID).unwrap();
            (w, file_id)
        };
        let (mut world, file_id) = make();
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Item(file_id),
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        };
        world
            .start_work(OPEN_CORRUPTED.id, order.clone(), CORRUPTED_FILE_MOVES)
            .expect("open file");
        let mut copy = restored(make().0, &world);
        assert!(copy.is_corrupted_file_spent(file_id));
        assert!(copy
            .zombies
            .iter()
            .any(|m| m.definition.is_some_and(|d| d.id == SIGNAL_MAW_ID)));
        assert!(copy
            .start_work(OPEN_CORRUPTED.id, order, CORRUPTED_FILE_MOVES)
            .is_err());
    }

    /// Checks: smelter and CVD jobs reject out-of-reach targets and are
    /// rejected on waves before `gates::LUA_CORE_DEVICES` (e.g. `0.209.0`).
    #[test]
    fn out_of_reach_and_legacy_wave_rejected() {
        let data = crate::catalog::checkout::data();
        let cell = Cell {
            terrain: data.terrain("t_dirt").unwrap(),
            furniture: None,
        };
        let mut cells = vec![cell; 25];
        let far = Point { x: 4, y: 4 };
        cells[4 * 5 + 4].furniture = Some(data.furniture(smelter::FURN_EMPTY).unwrap());
        cells[0].furniture = Some(data.furniture(cvd::FURN_CVD).unwrap());
        let mut world = World::new(Map::from_cells(data, 5, 5, cells), HOME).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.enable_settlement(Calendar::default()).unwrap();

        let far_order = Order {
            worker: Worker::Survivor,
            target: Target::Square(far),
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        };
        assert!(world
            .start_work(smelter::SMELT_START.id, far_order, 100)
            .is_err());

        let knife_id = world.place_single_by_id(BENCH, "knife_combat").unwrap();
        let cvd_far = Order {
            worker: Worker::Survivor,
            target: Target::Square(Point { x: 0, y: 0 }),
            pick: knife_id.to_string(),
            tool: None,
            answer: Answer::None,
        };
        assert!(world.start_work(cvd::COAT.id, cvd_far, 100).is_err());

        // Older wave before LUA_CORE_DEVICES rejects device jobs.
        let cell = Cell {
            terrain: data.terrain("t_dirt").unwrap(),
            furniture: None,
        };
        let mut cells = vec![cell; 9];
        cells[5].furniture = Some(data.furniture(smelter::FURN_EMPTY).unwrap());
        let mut legacy = World::new(Map::from_cells(data, 3, 3, cells), HOME).unwrap();
        legacy
            .enable_wave(Wave::of_release("0.209.0").unwrap())
            .unwrap();
        legacy.enable_settlement(Calendar::default()).unwrap();
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Square(BENCH),
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        };
        assert!(legacy
            .start_work(smelter::SMELT_START.id, order, 100)
            .is_err());
        assert!(legacy.features.devices.is_none());
    }

    /// Checks: CVD rejects steel items with cutting <= 5, floors batches per
    /// 250 ml, and diamond coating adds +30% cut and +10/+35% AP only when
    /// `ITEMS_RELIC_ACTIVE` is open.
    /// Why: matches `cvd_machine.lua` and `ENCH_CVD_MACHINE` in `strikes.rs`.
    /// How: inspect `batches_for_volume`, try coating `shears` (`cutting: 3`),
    /// then coat `knife_combat` and compare `melee_cut_and_ap` on open vs closed
    /// waves.
    #[test]
    fn cvd_diamond_eligibility_floor_batches_and_combat_bonus() {
        assert_eq!(cvd::batches_for_volume(0), 1);
        assert_eq!(cvd::batches_for_volume(499), 1);
        assert_eq!(cvd::batches_for_volume(500), 2);

        let data = crate::catalog::checkout::data();
        let mut world = yard(Some(cvd::FURN_CVD));
        world.set_survivor(crate::Survivor::new(data)).unwrap();
        let shears = world.place_single_by_id(BENCH, "shears").unwrap();
        place_charges(&mut world, BENCH, "plasma", 50);
        place_charges(&mut world, BENCH, "charcoal", 250);
        let bad = Order {
            worker: Worker::Survivor,
            target: Target::Square(BENCH),
            pick: shears.to_string(),
            tool: None,
            answer: Answer::None,
        };
        assert!(world.start_work(cvd::COAT.id, bad, 1000).is_err());

        let knife = world.place_single_by_id(BENCH, "knife_combat").unwrap();
        let kind = world.instance(knife).unwrap().kind;
        assert!(matches!(
            world.apply(crate::Action::Pickup(knife)),
            crate::Outcome::PickedUp(_) | crate::Outcome::Wielded(_)
        ));
        let _ = world.apply(crate::Action::ToggleInstance(knife));
        let base = world.melee_cut_and_ap(kind);
        let batches = cvd::batches_for_volume(data.definition_for_item(kind).unwrap().volume_ml);
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Square(BENCH),
            pick: knife.to_string(),
            tool: None,
            answer: Answer::None,
        };
        world
            .start_work(cvd::COAT.id, order, batches * cvd::TIME_PER_BATCH_MOVES)
            .unwrap();
        assert!(world.is_diamond_coated(knife));
        let coated = world.melee_cut_and_ap(kind);
        assert_eq!(coated.0, base.0 + base.0 * 3 / 10);
        assert!(coated.1.unwrap_or(0) > base.1.unwrap_or(0));
        assert!(coated.2.unwrap_or(0) > base.2.unwrap_or(0));

        // Closed gate keeps the coated weapon at its base cutting and AP.
        world.wave = Some(Wave::of_release("0.209.0").unwrap());
        assert_eq!(world.melee_cut_and_ap(kind), base);
    }
}
