//! Monster gun payload dispatch for `COMBAT_GUN_PAYLOADS` (`C01:payloads`):
//! buckshot/flechette multi-pellet volleys, explosive shells queued through
//! [`BlastQueue`], energy/beam damage types, and recoverable arrows/thrown items.

use super::{Payload, Shot};
use crate::catalog::{Firearm, GunPayload, Round};
use crate::world::gates;
use crate::world::ranged::BlastQueue;
use crate::{Point, World};

impl World<'_> {
    /// Fires one cartridge of `round` with its payload rules. Multi-pellet shot
    /// spends 1 unit of ammo (handled by the caller) and rolls each pellet
    /// independently.
    pub(in crate::world) fn fire_gun_payload(
        &mut self,
        shooter: usize,
        defender: Option<usize>,
        gun: &Firearm,
        round: &Round,
        ordinal: u16,
        now: u64,
    ) {
        if !self.in_wave(gates::COMBAT_GUN_PAYLOADS) {
            self.fire_cartridge(shooter, defender, gun, round, ordinal, now);
            return;
        }
        match round.payload {
            GunPayload::Shot { pellets } => {
                let count = pellets.max(1);
                let shooter_slot = self.zombies[shooter].spawn_index;
                let defender_slot = defender.map(|i| self.zombies[i].spawn_index);
                for pellet in 0..count {
                    let Ok(s) = self
                        .zombies
                        .binary_search_by_key(&shooter_slot, |m| m.spawn_index)
                    else {
                        break;
                    };
                    if self.hp == 0 {
                        break;
                    }
                    let d = match defender_slot {
                        Some(slot) => {
                            match self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
                                Ok(i) => Some(i),
                                Err(_) => break,
                            }
                        }
                        None => None,
                    };
                    self.fire_cartridge(s, d, gun, round, ordinal.wrapping_add(pellet), now);
                }
            }
            GunPayload::Bullet
            | GunPayload::Explosive
            | GunPayload::Beam
            | GunPayload::Recoverable => {
                self.fire_cartridge(shooter, defender, gun, round, ordinal, now);
            }
        }
    }

    /// Resolves post-flight payload effects at `landing`: explosive shells queue
    /// a blast through [`BlastQueue::push_trap`], and arrows/thrown projectiles
    /// drop one recoverable item on the landing tile.
    pub(super) fn finish_gun_payload(&mut self, shot: &Shot<'_>, landing: Point) {
        if !self.in_wave(gates::COMBAT_GUN_PAYLOADS) {
            return;
        }
        let Payload::Bullet { round, .. } = shot.payload else {
            return;
        };
        match round.payload {
            GunPayload::Explosive => {
                if let Some(stats) = round.shot.explosion {
                    let mut queue = BlastQueue::default();
                    queue.push_trap(landing, stats);
                    queue.resolve(self);
                }
            }
            GunPayload::Recoverable => {
                if !round.id.is_empty() {
                    if let Some(item) = self.map.catalog().item_kind(&round.id) {
                        let _ = self.place_ground_stack(landing, item, 1);
                    }
                }
            }
            GunPayload::Bullet | GunPayload::Shot { .. } | GunPayload::Beam => {}
        }
    }
}
