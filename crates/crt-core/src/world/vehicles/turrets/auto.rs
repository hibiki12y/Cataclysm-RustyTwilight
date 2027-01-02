//! Automatic firing for vehicle turrets (`src/vehicle/turret.cpp`:
//! `turrets_set_targeting`, `turrets_set_mode`, `automatic_fire_turret`).
//!
//! Each enabled non-manual turret fires at one hostile creature within range
//! and line of sight per turn, even on an empty vehicle in the active zone.
//! It holds fire whenever the survivor, a living resident or a friendly animal
//! stands on the shot path.

use super::{TurretFault, TurretRef, World};
use crate::{world::gates, Monster, MonsterAttitude, Point, MOVES_PER_TURN};

/// BN `automatic_fire_turret`: `int max_range = 20;`.
const MAX_AUTO_RANGE: u16 = 20;
const SECOND: u64 = MOVES_PER_TURN as u64;

impl World<'_> {
    /// True when the campaign has both vehicle turrets and automatic targeting.
    pub fn auto_turrets_enabled(&self) -> bool {
        self.turrets_enabled() && self.in_wave(gates::VEH_TURRET_AUTO)
    }

    fn turret_in_active_zone(&self, vehicle: u32) -> bool {
        self.vehicle(vehicle)
            .is_some_and(|v| v.zone == self.active_zone() && v.folded_item.is_none())
    }

    fn turret_is_manual(&self, at: TurretRef) -> bool {
        let (Some(fleet), Ok((v, part))) = (&self.fleet, self.turret_part(at)) else {
            return false;
        };
        v.parts
            .iter()
            .any(|p| p.offset == part.offset && fleet.data.part_def(p).flags.contains("MANUAL"))
    }

    /// True when automatic targeting is enabled on `at`.
    pub fn turret_auto_fire(&self, at: TurretRef) -> bool {
        self.auto_turrets_enabled()
            && self
                .vehicle(at.vehicle)
                .and_then(|v| v.parts.get(at.part))
                .and_then(|p| p.systems.turret.as_ref())
                .is_some_and(|t| t.auto_fire)
    }

    /// Switch automatic targeting on or off for one non-manual turret part.
    /// Disabling an untouched turret leaves no saved state behind.
    pub fn set_turret_auto_fire(
        &mut self,
        at: TurretRef,
        enabled: bool,
    ) -> Result<(), TurretFault> {
        if !self.auto_turrets_enabled() {
            return Err(TurretFault::Unsupported);
        }
        if !self.turret_in_active_zone(at.vehicle) {
            return Err(TurretFault::OutOfReach);
        }
        let (_, part) = self.turret_part(at)?;
        if part.hp == 0 {
            return Err(TurretFault::Broken);
        }
        if enabled && self.turret_is_manual(at) {
            return Err(TurretFault::HandOnly);
        }
        if !enabled && part.systems.turret.is_none() {
            return Ok(());
        }
        let mut next = self.clone();
        next.issue_turret_gun(at)
            .map_err(|_| TurretFault::Blocked)?;
        if let Some(state) = &mut next.vehicle_mut(at.vehicle).parts[at.part].systems.turret {
            state.auto_fire = enabled;
        }
        *self = next;
        Ok(())
    }

    fn is_friendly_animal(&self, m: &Monster<'_>) -> bool {
        m.friendly_animal()
            || m.mission_pet.is_some()
            || m.timers
                .friendly_until
                .is_some_and(|until| until > self.elapsed_moves)
    }

    fn line_has_friendly(&self, path: &[Point]) -> bool {
        let zone = self.active_zone();
        path.iter().any(|&p| {
            p == self.player
                || self
                    .npcs()
                    .any(|n| n.alive() && n.zone == zone && n.position == p)
                || self
                    .zombies
                    .iter()
                    .any(|m| m.hp > 0 && m.position == p && self.is_friendly_animal(m))
        })
    }

    /// Deterministic target for one automatic turret: the nearest hostile
    /// creature within `min(gun.range, 20)` and line of sight whose shot path
    /// contains no friendly actor (survivor, resident or pet). Ties break by
    /// `(y, x, spawn_index)` so reloads pick the exact same target.
    pub fn auto_turret_target(&self, at: TurretRef) -> Option<Point> {
        if !self.turret_auto_fire(at)
            || !self.turret_in_active_zone(at.vehicle)
            || self.turret_is_manual(at)
            || self.turret_state_fault(at).is_some()
        {
            return None;
        }
        let square = self.turret_square(at)?;
        let gun = self.turret_gun(at).ok()?;
        let range = self.turret_range(at, &gun).min(MAX_AUTO_RANGE);
        let use_world_attitude = self.in_wave(gates::VEH_TURRET_AUTO_ATTITUDE);
        let mut candidates: Vec<_> = self
            .zombies
            .iter()
            .filter(|m| {
                let attitude = if use_world_attitude {
                    self.monster_attitude(m)
                } else {
                    m.attitude(self.player)
                };
                m.hp > 0 && !self.is_friendly_animal(m) && attitude == MonsterAttitude::Attack
            })
            .filter_map(|m| {
                let dist = self.distance_to(square, m.position);
                (dist > 0 && dist <= range).then_some((
                    dist,
                    m.position.y,
                    m.position.x,
                    m.spawn_index,
                    m.position,
                ))
            })
            .collect();
        candidates.sort_unstable_by_key(|&(dist, y, x, slot, _)| (dist, y, x, slot));
        candidates.into_iter().find_map(|(_, _, _, _, pos)| {
            if !self.sees(square, pos) {
                return None;
            }
            let path = self.turret_path(at, pos);
            (!path.is_empty() && !self.line_has_friendly(&path)).then_some(pos)
        })
    }
}

/// Fire every automatic turret on `vehicle` once per elapsed turn (second) if
/// the survivor is alive and the vehicle is in the active zone.
pub(super) fn pass(world: &mut World<'_>, vehicle: u32, start: u64) {
    if !world.auto_turrets_enabled() || world.hp == 0 || !world.turret_in_active_zone(vehicle) {
        return;
    }
    let (from, to) = (start / SECOND, world.elapsed_moves / SECOND);
    if to == from {
        return;
    }
    if !world.vehicle(vehicle).is_some_and(|v| {
        v.parts
            .iter()
            .any(|p| p.systems.turret.as_ref().is_some_and(|t| t.auto_fire))
    }) {
        return;
    }
    let turrets = world.vehicle_turrets(vehicle);
    for at in turrets {
        let Some(target) = world.auto_turret_target(at) else {
            continue;
        };
        let _ = world.fire_auto_turret(at, target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::data, vehicles::VehicleCatalog, Action, Calendar, Direction, MapSpec,
        Outcome, Survivor, Wave,
    };
    use serde_json::{json, Value};

    const SEAT: Point = Point { x: 10, y: 10 };
    const PLAYER: Point = Point { x: 11, y: 9 };
    const TURRET: TurretRef = TurretRef {
        vehicle: 1,
        part: 4,
    };

    fn part(id: &str, item: &str, location: &str, flags: &[&str]) -> Value {
        json!({
            "type": "vehicle_part",
            "id": id,
            "item": item,
            "location": location,
            "symbol": "+",
            "durability": 100,
            "flags": flags
        })
    }

    fn rig_catalog() -> VehicleCatalog {
        let mut gun = part("m249", "m249", "on_turret", &["TURRET"]);
        gun["requirements"] = json!({"install": {"time": 100}, "removal": {"time": 100}});
        let rows = vec![
            part(
                "frame",
                "frame",
                "structure",
                &["MOUNTABLE", "INITIAL_PART"],
            ),
            part(
                "bench",
                "frame",
                "center",
                &["SEAT", "BOARDABLE", "CONTROLS"],
            ),
            part("turret_mount", "turret_mount", "center", &["TURRET_MOUNT"]),
            part("battery", "storage_battery", "fuel_source", &[]),
            gun,
            json!({
                "type": "vehicle",
                "id": "rig",
                "name": "rig",
                "parts": [
                    { "x": 0, "y": 0, "parts": ["frame", "bench"] },
                    { "x": 1, "y": 0, "parts": ["frame", "turret_mount", "m249"] },
                    { "x": 0, "y": 1, "parts": ["frame", "battery"] }
                ]
            }),
        ];
        VehicleCatalog::from_json(&Value::from(rows).to_string()).unwrap()
    }

    fn base_yard(wave: Wave) -> World<'static> {
        let d = data();
        let spec: MapSpec = serde_json::from_value(
            json!({"fill_ter": "t_floor", "rows": vec![".".repeat(40); 21]}),
        )
        .unwrap();
        let mut w = World::new(spec.build(d).unwrap(), PLAYER).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(d)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_ranged().unwrap();
        w.prepare_gun_mods().unwrap();
        w.prepare_advanced_gun_mods().unwrap();
        w.prepare_burst_fire().unwrap();
        w.seed_combat(42);
        w.enable_vehicles(&rig_catalog(), Calendar::default())
            .unwrap();
        w.spawn_vehicle("rig", SEAT, Direction::East, 100).unwrap();
        w
    }

    fn turret_yard(wave: Wave) -> World<'static> {
        let d = data();
        let mut w = base_yard(wave);
        for id in ["belt223", "223"] {
            let kind = d.item_kind(id).unwrap();
            w.give_starting_item(kind).unwrap();
        }
        w.reload_turret(TURRET).unwrap();
        w.set_turret_auto_fire(TURRET, true).unwrap();
        w
    }

    /// Targets a `NETHER_ATTENTION` creature (`mon_blank`) once the survivor bears Being Watched
    /// (`attention`) and fires on wait, while ignoring it without `attention`, ignoring non-hostile
    /// wildlife (`mon_cow`), and ignoring friendly creatures even under `attention`.
    #[test]
    fn auto_turret_engages_nether_attention_hostiles_only_when_watched_and_not_friendly() {
        let mut w = turret_yard(Wave::CURRENT);
        let cow = Point { x: 14, y: 10 };
        let blank = Point { x: 16, y: 10 };
        w.spawn_monster(cow, "mon_cow").unwrap();
        w.spawn_monster(blank, "mon_blank").unwrap();

        // Without Being Watched, neither the cow nor the blank body is hostile.
        assert!(!w.has_attention());
        assert_eq!(w.monster_attitude(&w.zombies[1]), MonsterAttitude::Ignore);
        assert_eq!(w.auto_turret_target(TURRET), None);

        // With Being Watched active, mon_blank turns hostile via NETHER_ATTENTION while mon_cow
        // remains neutral; the turret must skip the closer cow and acquire mon_blank.
        w.apply_timed("attention", 80 * 60, 1);
        assert!(w.has_attention());
        assert_eq!(w.monster_attitude(&w.zombies[0]), MonsterAttitude::Ignore);
        assert_eq!(w.monster_attitude(&w.zombies[1]), MonsterAttitude::Attack);
        assert_eq!(w.auto_turret_target(TURRET), Some(blank));

        // Waiting fires the automatic turret at mon_blank and spends ammo.
        let rounds_before = w.turret(TURRET).unwrap().rounds;
        assert_eq!(w.apply(Action::Wait), Outcome::Waited);
        assert!(
            w.turret(TURRET).unwrap().rounds < rounds_before,
            "expected turret to fire at NETHER_ATTENTION hostile"
        );

        // A friendly NETHER_ATTENTION creature must never be targeted even while watched.
        let mut pet_world = turret_yard(Wave::CURRENT);
        pet_world.spawn_monster(blank, "mon_blank").unwrap();
        pet_world.zombies[0].timers.friendly_until = Some(u64::MAX);
        pet_world.apply_timed("attention", 80 * 60, 1);
        assert!(pet_world.has_attention());
        assert_eq!(
            pet_world.monster_attitude(&pet_world.zombies[0]),
            MonsterAttitude::Friend
        );
        assert_eq!(pet_world.auto_turret_target(TURRET), None);
    }

    /// Preserves legacy `Monster::attitude(false)` targeting on pre-wave-78 saves (`0.284.0`)
    /// so older replays stay deterministic while still engaging ordinary hostiles (`mon_zombie`).
    #[test]
    fn auto_turret_nether_attention_respects_wave_gate_and_reloads() {
        let legacy = Wave::of_release("0.284.0").unwrap();
        let mut old = turret_yard(legacy);
        let blank = Point { x: 16, y: 10 };
        old.spawn_monster(blank, "mon_blank").unwrap();
        old.apply_timed("attention", 80 * 60, 1);
        assert!(old.has_attention());
        assert_eq!(
            old.monster_attitude(&old.zombies[0]),
            MonsterAttitude::Attack
        );
        assert_eq!(old.auto_turret_target(TURRET), None);

        let zombie = Point { x: 18, y: 10 };
        old.spawn_monster(zombie, "mon_zombie").unwrap();
        assert_eq!(old.auto_turret_target(TURRET), Some(zombie));

        // Snapshot round-trip keeps the same NETHER_ATTENTION target on Wave::CURRENT.
        let mut watched = turret_yard(Wave::CURRENT);
        watched.spawn_monster(blank, "mon_blank").unwrap();
        watched.apply_timed("attention", 80 * 60, 1);
        assert_eq!(watched.auto_turret_target(TURRET), Some(blank));
        let bytes = serde_json::to_vec(&watched.snapshot().unwrap()).unwrap();
        let mut restored = base_yard(Wave::CURRENT);
        restored.spawn_monster(blank, "mon_blank").unwrap();
        restored
            .restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(restored.auto_turret_target(TURRET), Some(blank));
    }
}
