//! One-shot movement and magnetic utility implants: `bio_teleport`,
//! `bio_probability_travel`, and `bio_magnet`.
//! Every rule is gated on [`gates::SM_BIONIC_SENSES`].

use super::super::{items::has_flag, World};
use crate::{random::Random, Direction, Point};
use anyhow::{bail, ensure, Context, Result};

/// The distances of BN's `teleport::teleport`.
const TELEPORT_RANGE: u16 = 12;
const TELEPORT_MIN: u16 = 2;
/// Maximum number of impassable tiles `bio_probability_travel` can cross.
const MAX_TUNNEL: u16 = 24;
/// Radius of `bio_magnet` in map squares (BN `src/bionics.cpp:952`).
const MAGNET_RANGE: u16 = 10;
/// Materials affected by `bio_magnet` (BN `src/bionics.cpp:948`).
const MAGNET_MATERIALS: [&str; 2] = ["iron", "steel"];

impl World<'_> {
    fn tile_blocked_for_arrival(&self, p: Point) -> bool {
        self.map.standing_cost(p).is_none()
            || self.monsters().iter().any(|m| m.position == p)
            || self
                .npcs()
                .any(|n| n.alive() && n.zone == self.active_zone() && n.position == p)
            || self.vehicle_at(p).is_some()
    }

    fn magnet_weight_cap_mg(&self) -> u64 {
        self.survivor.map_or(u64::MAX, |mut s| {
            s.strength = self.implant_strength(s.strength);
            (s.weight_capacity_mg() as f64 * self.mutation_effects().weight_capacity_modifier)
                .round() as u64
        })
    }

    /// BN `bio_teleport`: fold space to a random open, unoccupied square
    /// within [`TELEPORT_RANGE`]. Refuses without spending power if power is
    /// insufficient, mounted, or no valid landing square exists.
    pub(super) fn bionic_teleport(&mut self) -> Result<Point> {
        ensure!(
            self.sense_implants() && self.hp > 0,
            "cannot run this bionic"
        );
        ensure!(self.has_bionic("bio_teleport"), "missing bio_teleport");
        ensure!(
            !self.is_riding() && self.boarded_vehicle().is_none(),
            "cannot teleport while mounted or in a vehicle"
        );
        let b = self
            .map
            .catalog()
            .bionic("bio_teleport")
            .context("unknown bio_teleport")?;
        let cost = u64::from(b.activation_j);
        ensure!(self.bionic_power_j() >= cost, "insufficient power");

        let min_x = self.player.x.saturating_sub(TELEPORT_RANGE);
        let max_x = self
            .player
            .x
            .saturating_add(TELEPORT_RANGE)
            .min(self.map.width().saturating_sub(1));
        let min_y = self.player.y.saturating_sub(TELEPORT_RANGE);
        let max_y = self
            .player
            .y
            .saturating_add(TELEPORT_RANGE)
            .min(self.map.height().saturating_sub(1));
        let mut candidates = Vec::new();
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let p = Point { x, y };
                if self.distance_to(self.player, p) >= TELEPORT_MIN
                    && !self.tile_blocked_for_arrival(p)
                {
                    candidates.push(p);
                }
            }
        }
        ensure!(!candidates.is_empty(), "no valid teleport destination");

        let seed = self.elapsed_moves
            ^ (u64::from(self.player.x) << 32)
            ^ (u64::from(self.player.y) << 16)
            ^ self.bionic_power_j()
            ^ 0x7465_6c65_706f_7274;
        let mut rng = Random(seed);
        let dest = candidates[rng.below(candidates.len() as u64) as usize];

        self.change_implant_power(-(cost as i64));
        self.player = dest;
        self.apply_timed("teleglow", 30 * 60, 1);
        self.invalidate_visibility();
        self.observe();
        let _ = self.advance_time(100);
        Ok(dest)
    }

    /// BN `bio_probability_travel` (`game::phasing_move`): tunnel through
    /// contiguous impassable tiles in `dir`. Costs `activation_j` per tile
    /// crossed. Never stops on a blocked tile and refuses when power is short
    /// or the first adjacent square is already passable.
    pub(super) fn probability_travel(&mut self, dir: Direction) -> Result<Point> {
        ensure!(
            self.sense_implants() && self.hp > 0,
            "cannot run this bionic"
        );
        ensure!(
            self.has_bionic("bio_probability_travel"),
            "missing bio_probability_travel"
        );
        ensure!(
            !self.is_riding() && self.boarded_vehicle().is_none(),
            "cannot phase while mounted or in a vehicle"
        );
        let b = self
            .map
            .catalog()
            .bionic("bio_probability_travel")
            .context("unknown bio_probability_travel")?;
        let per_tile = u64::from(b.activation_j);

        let mut dest = self
            .player
            .neighbor(dir)
            .context("cannot phase beyond the map edge")?;
        ensure!(
            self.map.at(dest).is_some(),
            "cannot phase beyond the map edge"
        );
        ensure!(
            self.map.standing_cost(dest).is_none(),
            "there is nothing to phase through there"
        );

        let mut tunnel: u16 = 0;
        loop {
            let blocked = self.map.standing_cost(dest).is_none()
                || (tunnel > 0
                    && (self.monsters().iter().any(|m| m.position == dest)
                        || self.npcs().any(|n| {
                            n.alive() && n.zone == self.active_zone() && n.position == dest
                        })));
            if !blocked {
                break;
            }
            tunnel += 1;
            ensure!(tunnel <= MAX_TUNNEL, "too dangerous to tunnel that far");
            let Some(next) = dest.neighbor(dir) else {
                bail!("cannot phase beyond the map edge");
            };
            ensure!(
                self.map.at(next).is_some(),
                "cannot phase beyond the map edge"
            );
            dest = next;
        }
        ensure!(
            !self.tile_blocked_for_arrival(dest),
            "blocked teleport destination"
        );

        let cost = per_tile.saturating_mul(u64::from(tunnel));
        ensure!(self.bionic_power_j() >= cost, "insufficient power");

        self.change_implant_power(-(cost as i64));
        self.player = dest;
        self.invalidate_visibility();
        self.observe();
        let moves = 50 + u32::from(tunnel) * 50;
        let _ = self.advance_time(moves);
        Ok(dest)
    }

    /// BN `bio_magnet`: pull the first iron/steel item on each unsealed ground
    /// tile within [`MAGNET_RANGE`] toward the survivor, preserving exact item
    /// IDs and counts. Refuses when power is insufficient.
    pub(super) fn magnet_pull(&mut self) -> Result<usize> {
        ensure!(
            self.sense_implants() && self.hp > 0,
            "cannot run this bionic"
        );
        ensure!(self.has_bionic("bio_magnet"), "missing bio_magnet");
        let b = self
            .map
            .catalog()
            .bionic("bio_magnet")
            .context("unknown bio_magnet")?;
        let cost = u64::from(b.activation_j);
        ensure!(self.bionic_power_j() >= cost, "insufficient power");

        let cap_mg = self.magnet_weight_cap_mg();
        // Collect one eligible ground item id per tile in deterministic order.
        let mut per_tile: std::collections::BTreeMap<(u16, u16), (u64, Point)> =
            std::collections::BTreeMap::new();
        for inst in self.instances() {
            let Some(p) = inst.position else {
                continue;
            };
            if p == self.player
                || p.x.abs_diff(self.player.x).max(p.y.abs_diff(self.player.y)) > MAGNET_RANGE
            {
                continue;
            }
            if per_tile.contains_key(&(p.y, p.x)) {
                continue;
            }
            if self.map.at(p).is_some_and(|c| has_flag(c, "SEALED")) {
                continue;
            }
            let Some(def) = self.item_definition(inst.kind) else {
                continue;
            };
            let ferrous = MAGNET_MATERIALS
                .iter()
                .any(|mat| def.materials.contains(*mat));
            if !ferrous {
                continue;
            }
            let weight = self.dimensions(inst).0;
            if weight >= cap_mg {
                continue;
            }
            per_tile.insert((p.y, p.x), (inst.id, p));
        }

        let player = self.player;
        let moves: Vec<(u64, Point)> = per_tile
            .into_values()
            .filter_map(|(id, from)| {
                let mut landing = from;
                for step in from.line_to(player) {
                    if step == player {
                        break;
                    }
                    if self.map.standing_cost(step).is_none() {
                        break;
                    }
                    landing = step;
                }
                (landing != from).then_some((id, landing))
            })
            .collect();

        self.change_implant_power(-(cost as i64));
        let pulled = moves.len();
        for (id, dest) in moves {
            self.shift_ground_item(id, dest);
        }
        self.invalidate_visibility();
        self.observe();
        let _ = self.advance_time(100);
        Ok(pulled)
    }
}
