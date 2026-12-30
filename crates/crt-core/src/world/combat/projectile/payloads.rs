//! Monster gun payload dispatch for `COMBAT_GUN_PAYLOADS` (`C01:payloads`):
//! buckshot/flechette multi-pellet volleys, explosive shells queued through
//! [`BlastQueue`], energy/beam damage types, and recoverable arrows/thrown items.

use super::{Payload, Shot};
use crate::catalog::{Firearm, GunPayload, Round};
use crate::world::gates;
use crate::world::ranged::BlastQueue;
use crate::{BodyPart, Point, ShotStats, World};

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
    /// a blast through [`BlastQueue::push_trap`], arrows/thrown projectiles drop
    /// one recoverable item, and monster-fired `TANGLE`/`NET_TANGLE` rounds tie
    /// surrounding targets (`NET_TANGLE`) or drop their `drop` item when not
    /// already kept on a tangled monster.
    pub(super) fn finish_gun_payload(&mut self, shot: &Shot<'_>, landing: Point, held: usize) {
        if !self.in_wave(gates::COMBAT_GUN_PAYLOADS) {
            return;
        }
        let Payload::Bullet { round, .. } = shot.payload else {
            return;
        };
        if self.in_wave(gates::COMBAT_DISABLING_AMMO) && round.shot.flight.disabling.tangle {
            let drop = self.round_drop(round);
            if round.shot.flight.disabling.net {
                self.apply_net_tangle_aoe(landing, drop.as_deref());
            }
            if self.bound_monsters() <= held {
                if let Some(item) = drop.and_then(|id| self.map.catalog().item_kind(&id)) {
                    let _ = self.place_ground_stack(landing, item, 1);
                }
            }
            return;
        }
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

    /// What a round that struck the monster of `slot` does beside its damage:
    /// the health it took, whether it was critical, and the part.
    pub(super) fn disable_by_round(
        &mut self,
        slot: usize,
        round: &ShotStats,
        drop: Option<String>,
        (dealt, critical, part): (u32, bool, BodyPart),
    ) {
        if !round.flight.disabling.any()
            || !self.in_wave(gates::COMBAT_DISABLING_AMMO)
            || !self.in_wave(gates::COMBAT_CONDITIONS)
            || self.monster_index(slot).is_none()
        {
            return;
        }
        let mut effects = round.flight.disabling.ids();
        if drop.is_none() {
            effects.remove("TANGLE");
        }
        let hit = crate::DisablingAmmoHit {
            effects: &effects,
            damage_dealt: dealt,
            critical,
            head_shot: part == BodyPart::Head,
            drop_item: drop.as_deref(),
        };
        let applied = self.apply_disabling_ammo_effects(slot, hit);
        debug_assert!(applied.is_ok(), "{applied:?}");
    }

    pub(super) fn round_drop(&self, round: &Round) -> Option<String> {
        if round.id.is_empty() {
            return None;
        }
        let data = self.map.catalog();
        data.ammo_stats(data.item_kind(&round.id)?)?.drop.clone()
    }
}
