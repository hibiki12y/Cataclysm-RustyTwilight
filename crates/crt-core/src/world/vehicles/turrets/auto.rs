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
        let mut candidates: Vec<_> = self
            .zombies
            .iter()
            .filter(|m| {
                m.hp > 0
                    && !self.is_friendly_animal(m)
                    && m.attitude(self.player) == MonsterAttitude::Attack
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
