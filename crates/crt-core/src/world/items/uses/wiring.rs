//! Local power-grid wiring helpers for `VOLTMETER` (`X02:instruments.wiring`).
//! Imported BN worlds keep their native `Networks` banks untouched; new games
//! under `gates::MISC_INSTRUMENTS_WIRING` can connect and disconnect adjacent
//! overmap tiles on demand without adding state until the first wire is laid.

use super::World;
use crate::{world::gates, Map, Point};

/// Six cardinal overmap-tile offsets matching BN `six_cardinal_directions`.
pub(in crate::world) const WIRE_OFFSETS: [[i32; 3]; 6] = [
    [0, -1, 0],
    [1, 0, 0],
    [0, 1, 0],
    [-1, 0, 0],
    [0, 0, 1],
    [0, 0, -1],
];

/// Overmap tile coordinate for `p`: native map-square origin when imported,
/// otherwise the local map's 24x24 tile and elevation.
pub(in crate::world) fn wire_node_at(map: &Map<'_>, p: Point) -> Option<[i32; 3]> {
    if let Some([x, y, z]) = map.absolute_position(p) {
        return Some([x.div_euclid(24), y.div_euclid(24), z]);
    }
    map.at(p)?;
    Some([
        i32::from(p.x).div_euclid(24),
        i32::from(p.y).div_euclid(24),
        i32::from(map.elevation()),
    ])
}

/// Whether two adjacent OMTs stay inside the same overmap and BN z-range.
pub(in crate::world) fn valid_local_wire_edge(from: [i32; 3], to: [i32; 3]) -> bool {
    (-10..=10).contains(&to[2])
        && from[0].div_euclid(180) == to[0].div_euclid(180)
        && from[1].div_euclid(180) == to[1].div_euclid(180)
}

impl World<'_> {
    /// Whether new-game `VOLTMETER` wiring is enabled by wave rules.
    pub fn local_wiring_enabled(&self) -> bool {
        self.in_wave(gates::MISC_INSTRUMENTS_WIRING)
    }

    /// Prefer a carried meter. Otherwise the electrosense kit can supply
    /// the tool without turning on its separate creature scanner.
    pub(in crate::world) fn voltmeter_cost_j(&self) -> Option<u64> {
        if self
            .instances()
            .any(|it| it.position.is_none() && self.item_id(it.kind) == "voltmeter")
        {
            return Some(0);
        }
        const METER: &str = "bio_electrosense_voltmeter";
        if !self.has_bionic(METER) {
            return None;
        }
        self.map
            .catalog()
            .bionic(METER)
            .map(|b| u64::from(b.activation_j))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::{data, implants},
        Action, Calendar, Catalog, Cell, Map, Point, Survivor, Wave, WorldSnapshot,
    };

    const START: Point = Point { x: 1, y: 1 };
    const AT: Point = Point { x: 2, y: 1 };

    fn start(wave: Wave) -> World<'static> {
        start_with(data(), wave)
    }

    fn start_with(data: &'static Catalog, wave: Wave) -> World<'static> {
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 5, 3, vec![floor; 15]);
        let mut w = World::new(map, START).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w
    }

    fn give(w: &mut World<'static>, id: &str) -> u64 {
        let item = w.place_single_by_id(AT, id).unwrap();
        w.apply(Action::Pickup(item));
        item
    }

    /// Wire a local grid with the scanner off. A successful change alone
    /// uses the meter's charge, and a carried meter works even below 10 J.
    #[test]
    fn electrosense_voltmeter_bills_completed_changes_only() -> anyhow::Result<()> {
        let data = implants();
        let recipes = data.recipe_catalog()?;
        let equipped = || -> anyhow::Result<World<'static>> {
            let mut w = start_with(data, Wave::CURRENT);
            w.enable_injuries()?;
            w.enable_starting_surgery(
                &[
                    "bio_power_storage",
                    "bio_electrosense",
                    "bio_electrosense_voltmeter",
                ],
                8,
            )?;
            Ok(w)
        };
        let mut w = equipped()?;
        assert!(!w.bionic_active("bio_electrosense"));
        let plan = w.wire_plan(1).unwrap();
        assert!(plan.meter && !plan.connected);
        assert_eq!(plan.bionic_cost_j, Some(10));
        assert!(w.toggle_wire(1, recipes).is_err());
        assert_eq!((w.bionic_power_j(), w.elapsed_moves()), (100_000, 0));
        give(&mut w, "cable");
        let iron = give(&mut w, "soldering_ethanol");
        w.items.isolate(iron).stored_charges = Some(100);
        w.toggle_wire(1, recipes)?;
        assert_eq!(w.bionic_power_j(), 99_990);
        let saved = serde_json::to_vec(&w.snapshot()?)?;
        let mut resumed = equipped()?;
        resumed.restore_snapshot(&serde_json::from_slice(&saved)?, |_| unreachable!())?;
        assert_eq!(resumed.bionic_power_j(), 99_990);
        assert!(resumed.wire_plan(1).unwrap().connected);
        resumed.drain_bionic_power_j(99_980);
        assert!(resumed.wire_plan(1).unwrap().meter);
        resumed.toggle_wire(1, recipes)?;
        assert_eq!(resumed.bionic_power_j(), 0);
        assert!(!resumed.wire_plan(1).unwrap().connected);

        w.drain_bionic_power_j(99_981);
        let plan = w.wire_plan(1).unwrap();
        assert!(!plan.meter && plan.connected);
        assert_eq!(plan.bionic_cost_j, Some(10));
        assert!(w.toggle_wire(1, recipes).is_err());
        assert_eq!(w.bionic_power_j(), 9);
        give(&mut w, "voltmeter");
        let plan = w.wire_plan(1).unwrap();
        assert!(plan.meter && plan.connected);
        assert_eq!(plan.bionic_cost_j, None);
        w.toggle_wire(1, recipes)?;
        assert_eq!(w.bionic_power_j(), 9);
        Ok(())
    }

    /// What: a new game without imported BN banks can connect and disconnect
    /// adjacent OMTs with a voltmeter and save/restore the connection.
    /// Why: `X02:instruments.wiring` extends existing `wire_plan`/`toggle_wire`.
    /// How: carry voltmeter + cable, toggle east wire on, roundtrip save, toggle off.
    #[test]
    fn new_game_wiring_connects_disconnects_and_roundtrips_saves() {
        let recipes = data().recipe_catalog().unwrap();
        let mut w = start(Wave::CURRENT);
        assert!(!w.has_native_networks());
        assert!(!w.wire_plan(1).unwrap().connected);
        assert_eq!(w.wire_plan(1).unwrap().units, 2);
        assert!(!w.wire_plan(1).unwrap().meter);
        assert!(w.toggle_wire(1, recipes).is_err());

        give(&mut w, "voltmeter");
        give(&mut w, "cable");
        let iron = give(&mut w, "soldering_ethanol");
        w.items.isolate(iron).stored_charges = Some(100);
        let plan = w.wire_plan(1).unwrap();
        assert!(plan.meter && !plan.connected && plan.units == 2);

        let power = w.grid();
        assert!(power.is_some());
        w.toggle_wire(1, recipes).unwrap();
        assert!(!w.has_native_networks());
        assert_eq!(w.grid(), power, "a wire hides no power");
        assert!(w.wire_plan(1).unwrap().connected);
        assert_eq!(w.wire_plan(1).unwrap().units, 0);

        let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        let saved: WorldSnapshot = serde_json::from_slice(&saved).unwrap();
        let mut resumed = start(Wave::CURRENT);
        resumed
            .restore_snapshot(&saved, |_| panic!("one map"))
            .unwrap();
        assert!(!resumed.has_native_networks());
        assert!(resumed.wire_plan(1).unwrap().connected);

        // Removing the last wire clears local network state cleanly.
        resumed.toggle_wire(1, recipes).unwrap();
        assert!(!resumed.wire_plan(1).unwrap().connected);
        let cleared = serde_json::to_vec(&resumed.snapshot().unwrap()).unwrap();
        let cleared: WorldSnapshot = serde_json::from_slice(&cleared).unwrap();
        let mut after = start(Wave::CURRENT);
        after
            .restore_snapshot(&cleared, |_| panic!("one map"))
            .unwrap();
        assert!(!after.wire_plan(1).unwrap().connected);
    }

    /// What: older waves refuse local wiring and boundary checks match BN.
    /// Why: preserve pre-gate saves and BN overmap/z limits.
    /// How: check `wire_plan` in wave 2 and test `valid_local_wire_edge`.
    #[test]
    fn new_game_wiring_respects_gate_and_bounds() {
        let old = start(Wave::try_from(2).unwrap());
        assert!(old.wire_plan(1).is_none());
        assert!(valid_local_wire_edge([0, 0, 0], [1, 0, 0]));
        assert!(!valid_local_wire_edge([0, 0, 10], [0, 0, 11]));
        assert!(!valid_local_wire_edge([179, 0, 0], [180, 0, 0]));
    }
}
