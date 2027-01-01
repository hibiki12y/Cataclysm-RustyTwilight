//! Individual engine on/off switches (`#247`, BN `vehicle_part::enabled` /
//! `control_engines`). Omitted from snapshots while an engine is enabled.

use super::{
    systems::{Case, System},
    World,
};
use crate::world::gates;
use anyhow::{ensure, Context, Result};

pub(super) const ROW: System = System {
    name: "engine_off",
    wave: gates::VEH_ENGINE_TOGGLE,
    check: Some(check),
    ..System::NONE
};

fn check(case: &Case<'_, '_>) -> Result<()> {
    for p in &case.vehicle.parts {
        if p.systems.engine_off {
            ensure!(
                case.data
                    .parts()
                    .get(&p.part)
                    .is_some_and(|d| d.has_flag("ENGINE")),
                "only an engine can be switched off individually"
            );
        }
    }
    Ok(())
}

/// Summary of one engine mounted on any deck of a vehicle.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VehicleEngine {
    pub deck_id: u32,
    pub part: usize,
    pub part_id: String,
    pub working: bool,
    pub enabled: bool,
    pub power_w: i32,
}

impl World<'_> {
    /// Whether individual engine toggling (`VEH_ENGINE_TOGGLE`) is active.
    pub fn engine_toggle_enabled(&self) -> bool {
        self.fleet.is_some() && self.in_wave(gates::VEH_ENGINE_TOGGLE)
    }

    /// All engine parts across every deck of vehicle `id`, in deck/part order.
    pub fn vehicle_engines(&self, id: u32) -> Vec<VehicleEngine> {
        let Some(fleet) = &self.fleet else {
            return Vec::new();
        };
        let Some(v) = self.vehicle(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for deck in fleet.state.decks(v.base()) {
            for (part, p) in deck.parts.iter().enumerate() {
                let def = fleet.data.part_def(p);
                if def.has_flag("ENGINE") {
                    out.push(VehicleEngine {
                        deck_id: deck.id,
                        part,
                        part_id: p.part.clone(),
                        working: p.hp > 0,
                        enabled: !p.systems.engine_off,
                        power_w: def.power,
                    });
                }
            }
        }
        out
    }

    /// Toggle one engine part's individual enabled state (`#247`).
    /// Returns the new enabled state (`true` = enabled, `false` = switched off).
    pub fn toggle_vehicle_engine(
        &mut self,
        id: u32,
        deck_id: u32,
        part_idx: usize,
    ) -> Result<bool> {
        ensure!(
            self.engine_toggle_enabled(),
            "individual engine controls require wave {}",
            gates::VEH_ENGINE_TOGGLE
        );
        ensure!(self.hp > 0, "cannot operate engines while dead");
        ensure!(!self.passenger_only(), "passengers cannot toggle engines");
        let (base_id, data) = {
            let fleet = self.fleet.as_ref().context("vehicles disabled")?;
            let v = self.vehicle(id).context("unknown vehicle")?;
            let base = v.base();
            ensure!(
                fleet.state.decks(base).any(|d| d.id == deck_id),
                "engine deck does not belong to this vehicle"
            );
            (base, fleet.data.clone())
        };
        let aboard = self.boarded_vehicle().map(|v| v.base());
        let remote = self.vehicle_remote_controlled(id);
        let nearby = {
            let deck = self.vehicle(deck_id).context("unknown engine deck")?;
            self.nearby(deck)
        };
        ensure!(
            aboard.map_or(true, |b| b == base_id) && (remote || aboard == Some(base_id) || nearby),
            "vehicle out of reach"
        );
        {
            let deck = self.vehicle(deck_id).context("unknown engine deck")?;
            let part = deck.parts.get(part_idx).context("unknown engine part")?;
            ensure!(
                data.part_def(part).has_flag("ENGINE"),
                "part is not an engine"
            );
            ensure!(part.hp > 0, "cannot toggle a broken engine");
        }
        let mut next = self.clone();
        let enabled = {
            let p = &mut next.vehicle_mut(deck_id).parts[part_idx];
            p.systems.engine_off = !p.systems.engine_off;
            !p.systems.engine_off
        };
        if !enabled {
            let base_copy = next.vehicle(base_id).expect("checked").clone();
            if base_copy.engine_on && next.drive_source(&base_copy, &data, 2).is_none() {
                ensure!(
                    !next
                        .aloft(&base_copy, &data)
                        .is_some_and(|f| f.needs_rotors()),
                    super::drive::DriveRefusal::RotorsAloft
                );
                ensure!(
                    base_copy.speed == 0,
                    "stop the vehicle before turning off the last engine"
                );
                let hull = next.vehicle_mut(base_id);
                hull.engine_on = false;
                hull.stop_autopilot_if_active();
            }
        }
        *self = next;
        Ok(enabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        world::vehicles::{towing::Gauge, VehicleAction},
        Calendar, Catalog, Direction, Map, MapSpec, Point, Survivor, Wave,
    };
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
        })
    }

    fn fresh_world(wave: Wave, map: Map<'static>, player: Point) -> World<'static> {
        let data = data();
        let mut w = World::new(map, player).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
            .unwrap();
        w
    }

    fn hybrid_world(wave: Wave) -> (World<'static>, u32) {
        let data = data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".".repeat(30); 30],
            "fill_ter": "t_pavement",
        }))
        .unwrap();
        let mut w = fresh_world(wave, spec.build(data).unwrap(), Point { x: 5, y: 5 });
        let id = w
            .spawn_vehicle("4x4_car", Point { x: 14, y: 14 }, Direction::East, 100)
            .unwrap();
        let fleet_data = w.fleet.as_ref().unwrap().data.clone();
        let seat = {
            let v = w.vehicle(id).unwrap();
            v.seat_with_animal(&fleet_data, false)
                .expect("4x4_car seat with controls")
        };
        w.player = seat;
        let v = w.vehicle_mut(id);
        let elec = v
            .parts
            .iter()
            .position(|p| p.part == "engine_v6")
            .expect("4x4_car engine_v6");
        let offset = v.parts[elec].offset;
        let motor = fleet_data.parts().get("engine_electric").unwrap();
        v.parts.push(crate::world::vehicles::VehiclePart {
            part: "engine_electric".to_owned(),
            part_id: Default::default(),
            offset,
            hp: motor.durability,
            fuel: None,
            charges: 0,
            liquid: None,
            contents: Vec::new(),
            systems: Default::default(),
        });
        v.sync_part_ids(&fleet_data);
        v.battery_j = 500_000;
        (w, id)
    }

    /// Why: disabling an individual engine (`#247`) must remove it from
    /// `drive_source`, `engine_power`, persistence, and turn `engine_on` off
    /// when the last running engine stops, while pre-gate saves and non-engine
    /// parts reject `engine_off: true`.
    /// Setup: `4x4_car` fitted with an extra `engine_electric` on Wave::CURRENT
    /// and a pre-gate world on `gates::VEH_ENGINE_TOGGLE - 1`.
    #[test]
    fn individual_engine_toggle_switches_power_persists_and_respects_wave() {
        let (mut w, id) = hybrid_world(Wave::CURRENT);
        let engines = w.vehicle_engines(id);
        assert_eq!(engines.len(), 2);
        let gas = engines.iter().find(|e| e.part_id == "engine_v6").unwrap();
        let elec = engines
            .iter()
            .find(|e| e.part_id == "engine_electric")
            .unwrap();
        let data = w.fleet.as_ref().unwrap().data.clone();
        let full_power = w.engine_power(
            w.vehicle(id).unwrap(),
            &data,
            Gauge {
                fueled: true,
                safe: false,
            },
        );
        assert!(matches!(
            w.drive_source(w.vehicle(id).unwrap(), &data, 2),
            Some(crate::world::vehicles::power::Source::Liquid(..))
        ));

        // Disable the V6: drive falls back to battery and power drops.
        assert!(!w.toggle_vehicle_engine(id, gas.deck_id, gas.part).unwrap());
        let elec_only_power = w.engine_power(
            w.vehicle(id).unwrap(),
            &data,
            Gauge {
                fueled: true,
                safe: false,
            },
        );
        assert!(elec_only_power < full_power);
        assert!(matches!(
            w.drive_source(w.vehicle(id).unwrap(), &data, 2),
            Some(crate::world::vehicles::power::Source::Battery(..))
        ));

        // Snapshot round-trip retains `engine_off`.
        let snap = w.snapshot().unwrap();
        let mut restored = fresh_world(Wave::CURRENT, w.map().clone(), w.player());
        restored
            .restore_snapshot(&snap, |_| anyhow::bail!("no zones"))
            .unwrap();
        let gas_restored = restored
            .vehicle_engines(id)
            .into_iter()
            .find(|e| e.part == gas.part)
            .unwrap();
        assert!(!gas_restored.enabled);

        // Start on electric only, refuse turning off while moving, stop when parked.
        w.vehicle_action(id, VehicleAction::Board).unwrap();
        w.vehicle_mut(id).engine_on = true;
        w.vehicle_mut(id).speed = 1;
        assert!(w
            .toggle_vehicle_engine(id, elec.deck_id, elec.part)
            .is_err());
        w.vehicle_mut(id).speed = 0;
        assert!(!w
            .toggle_vehicle_engine(id, elec.deck_id, elec.part)
            .unwrap());
        assert!(!w.vehicle(id).unwrap().engine_on);
        assert!(w.drive_source(w.vehicle(id).unwrap(), &data, 2).is_none());
        let start_err = w.vehicle_action(id, VehicleAction::Start).unwrap_err();
        assert_ne!(
            start_err.downcast_ref::<super::super::drive::DriveRefusal>(),
            Some(&super::super::drive::DriveRefusal::OutOfFuel)
        );
        assert!(start_err.to_string().contains("engine unavailable"));

        // Non-engine part with `engine_off: true` fails save validation.
        let mut bad_val = serde_json::to_value(&snap).unwrap();
        let frame_idx = w
            .vehicle(id)
            .unwrap()
            .parts
            .iter()
            .position(|p| !data.part_def(p).has_flag("ENGINE"))
            .unwrap();
        bad_val["vehicles"]["vehicles"][0]["parts"][frame_idx]["systems"] =
            json!({ "engine_off": true });
        let bad_part = serde_json::from_value(bad_val).unwrap();
        let mut check_bad = fresh_world(Wave::CURRENT, w.map().clone(), w.player());
        assert!(check_bad
            .restore_snapshot(&bad_part, |_| anyhow::bail!("no zones"))
            .is_err());

        // Pre-gate world rejects toggling and rejects `engine_off: true` in saves.
        let old_wave = Wave::of_release("0.267.0").unwrap();
        let (mut old, old_id) = hybrid_world(old_wave);
        assert!(!old.engine_toggle_enabled());
        assert!(old.toggle_vehicle_engine(old_id, old_id, gas.part).is_err());
        let mut old_val = serde_json::to_value(old.snapshot().unwrap()).unwrap();
        old_val["vehicles"]["vehicles"][0]["parts"][gas.part]["systems"] =
            json!({ "engine_off": true });
        let old_bad = serde_json::from_value(old_val).unwrap();
        let mut old_check = fresh_world(old_wave, old.map().clone(), old.player());
        assert!(old_check
            .restore_snapshot(&old_bad, |_| anyhow::bail!("no zones"))
            .is_err());
    }
}
