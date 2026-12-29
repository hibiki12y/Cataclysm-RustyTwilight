//! The flash and the cloud of a bomb: BN's `explosion_funcs::flashbang` and
//! the gas of `explosion_iuse::trigger_explosion`. A bomb releases its cloud,
//! then its pulse, its pressure and its flash, which is the order of BN's
//! explosion queue.
//!
//! The noise of a flash is 180 dB. What that noise does to the ears of the
//! survivor belongs to the hearing rules.

use super::{BlastKind, BlastQueue, BombSound};
use crate::{
    catalog::FLASH_RANGE,
    fingerprint::Fingerprint,
    random::Random,
    world::{death::seeps_through, gates, senses::square, MonsterCondition},
    BodyPart, Dose, Flash, GasCloud, Item, Payload, PayloadTool, Point, World, MOVES_PER_TURN,
};
use std::collections::BTreeSet;

/// The loudness of the flash.
const BOOM: u8 = 180;
/// The longest stun that a save keeps.
const STUN_LIMIT: u64 = 255;

/// Who set off a bomb. It decides who gets the kill.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BombSource {
    Survivor,
    /// The monster of this spawn slot.
    Monster {
        slot: usize,
    },
}

/// How one bomb goes off.
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Bomb {
    pub source: BombSource,
    /// Gives two bombs of one kind on one square their own rolls.
    pub salt: u64,
    /// Whether a pulse comes from an item that lies on the map.
    pub on_ground: bool,
}

/// Seconds of the states that a flash gives a monster.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Glare {
    stun: u8,
    blind: u8,
    deaf: u8,
}

/// The flash at this distance: stunned up to 4 squares, blinded and
/// deafened up to 8.
fn glare(distance: u16) -> Option<Glare> {
    let d = u8::try_from(distance)
        .ok()
        .filter(|_| distance <= FLASH_RANGE)?;
    Some(Glare {
        stun: if d <= 4 { 10 - d } else { 0 },
        blind: 18 - d,
        deaf: 60 - 4 * d,
    })
}

/// The dice of the flash against the survivor's eyes. Protection only lowers
/// the strength; BN divides toward zero.
fn survivor_strength(distance: u16, guard: u8) -> u16 {
    let strength = (12 - i32::from(guard) - i32::from(distance)) / 2;
    strength.max(0) as u16
}

impl World<'_> {
    /// Whether bombs of this campaign have a flash and clouds.
    pub fn payloads_enabled(&self) -> bool {
        self.in_wave(gates::COMBAT_FLASH_AND_GAS)
    }

    /// The flash and cloud of a bomb, for this campaign.
    pub fn payload_tool(&self, item: Item) -> Option<PayloadTool> {
        self.map
            .catalog()
            .payload_tool(item)
            .filter(|_| self.payloads_enabled())
    }

    /// The effects of a bomb that are not pressure or fragments.
    pub fn payload(&self, item: Item) -> Option<Payload> {
        self.payload_tool(item).map(|tool| tool.payload)
    }

    /// Set off the bomb `item_id` at `center`, as a monster's built-in bomb
    /// does. The armed item and its active form give the same effects.
    /// False if the item is no bomb of this campaign.
    pub fn release_bomb(&mut self, item_id: &str, center: Point, source: BombSource) -> bool {
        if !self.ranged_enabled() || self.map.at(center).is_none() {
            return false;
        }
        let salt = match source {
            BombSource::Survivor => self.active_explosives().len() as u64,
            BombSource::Monster { slot } => slot as u64,
        };
        let now = self.elapsed_moves;
        let bomb = Bomb {
            source,
            salt,
            on_ground: false,
        };
        if self.detonate_payload(item_id, center, bomb, now) {
            return true;
        }
        let Some(stats) = self
            .map
            .catalog()
            .item_kind(item_id)
            .and_then(|item| self.explosion_stats(item))
        else {
            return false;
        };
        match source {
            BombSource::Survivor => self.detonate_tool(item_id, center, stats, now, false),
            BombSource::Monster { slot } => {
                let catalog = self.map.catalog();
                let pulse = catalog
                    .item_kind(item_id)
                    .filter(|_| self.robot_pulses_enabled())
                    .and_then(|kind| catalog.pulse_tool(kind));
                let pressure = match pulse {
                    Some(tool) => {
                        self.apply_pulses(center, tool.radii, now, false);
                        tool.pressure
                    }
                    None => Some(stats),
                };
                if let Some(pressure) = pressure {
                    self.monster_pressure(center, pressure, slot, now);
                }
            }
        }
        true
    }

    /// Pressure that a monster's bomb deals: the monster is the attacker.
    pub(in crate::world) fn monster_pressure(
        &mut self,
        center: Point,
        stats: crate::ExplosionStats,
        slot: usize,
        now: u64,
    ) {
        let id = self
            .monster_index(slot)
            .map_or("", |i| self.zombies[i].kind.id())
            .to_owned();
        let rolls = self.bomb_rolls("monster", center, slot as u64, now);
        let mut queue = BlastQueue::default();
        queue.push(&id, center, stats, rolls);
        queue.resolve(self);
    }

    /// A stream of its own, so that a bomb moves no other rolls.
    fn bomb_rolls(&self, event: &str, center: Point, salt: u64, now: u64) -> Random {
        let seed = self.ranged.as_ref().map_or(0, |s| s.rolls.0);
        let mut key = Fingerprint::new();
        key.record(&(event, seed, now, center.x, center.y, salt))
            .expect("event identity");
        Random(key.finish())
    }

    /// A bomb with a flash or a cloud, in BN's order. False if the item has
    /// neither in this campaign.
    pub(in crate::world) fn detonate_payload(
        &mut self,
        id: &str,
        center: Point,
        bomb: Bomb,
        now: u64,
    ) -> bool {
        let Bomb { source, salt, .. } = bomb;
        let catalog = self.map.catalog();
        let Some(item) = catalog.item_kind(id) else {
            return false;
        };
        let Some(tool) = self.payload_tool(item) else {
            return false;
        };
        if let Some(cloud) = tool.payload.cloud {
            self.release_cloud(center, cloud, salt, now);
        }
        let pulse = catalog
            .pulse_tool(item)
            .filter(|_| self.robot_pulses_enabled());
        if let Some(pulse) = pulse {
            self.apply_pulses(center, pulse.radii, now, bomb.on_ground);
        }
        if let Some(pressure) = tool.pressure {
            match source {
                BombSource::Survivor => self.blast_at(center, pressure, now),
                BombSource::Monster { slot } => {
                    self.monster_pressure(center, pressure, slot, now);
                }
            }
        }
        if let Some(flash) = tool.payload.flash {
            self.flashbang(center, flash, salt, now);
        }
        true
    }

    /// One flash with its noise, for bombs, implants, spells and ammunition.
    pub(in crate::world) fn flashbang(&mut self, center: Point, flash: Flash, salt: u64, now: u64) {
        if !self.payloads_enabled() {
            return;
        }
        self.see_ring(center, BlastKind::Flash, FLASH_RANGE);
        if !flash.spares_survivor {
            self.blind_survivor(center, salt, now);
        }
        let caught: Vec<_> = self
            .zombies
            .iter()
            .filter(|m| {
                m.definition.is_some_and(|d| !d.species.contains("ROBOT"))
                    && self.distance_to(m.position, center) <= FLASH_RANGE
            })
            .map(|m| m.spawn_index)
            .collect();
        for slot in caught {
            self.dazzle_monster(slot, center, now);
        }
        self.bomb_noise(center, BOOM, now, BombSound::Flash);
    }

    /// Whether `from` sees the center of a flash. BN asks for a clear line
    /// within 8 squares and ignores the light.
    fn sees_flash(&self, from: Point, center: Point) -> bool {
        self.distance_to(from, center) <= FLASH_RANGE
            && self.sees(from, center)
            && self
                .environment
                .as_ref()
                .map_or(true, |e| e.unobscured(&self.map, from, center))
    }

    fn blind_survivor(&mut self, center: Point, salt: u64, now: u64) {
        if self.hp == 0 || !self.ailments_enabled() || !self.sees_flash(self.player, center) {
            return;
        }
        let distance = self.distance_to(self.player, center);
        let strength = survivor_strength(distance, self.flash_guard());
        let sealing = self.sealing(BodyPart::Eyes);
        let mut rolls = self.bomb_rolls("flash", center, salt, now);
        if seeps_through(strength, sealing, &mut rolls) {
            // No character is immune; a refusal changes nothing.
            let _ = self.take_dose(Dose {
                id: "blind",
                seconds: u32::from(10 - distance.min(FLASH_RANGE)),
                ..Dose::default()
            });
        }
    }

    fn dazzle_monster(&mut self, slot: usize, center: Point, now: u64) {
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let actor = &self.zombies[index];
        let position = actor.position;
        let immune = actor.has_monster_flag("STUN_IMMUNE")
            || actor
                .definition
                .is_some_and(|d| d.flags.contains("STUN_IMMUNE"));
        let Some(glare) = glare(self.distance_to(position, center)) else {
            return;
        };
        if glare.stun > 0 && !immune && self.advanced_tactics_enabled() {
            // BN adds the seconds to the time left.
            let second = u64::from(MOVES_PER_TURN);
            let until =
                self.zombies[index].stunned_until().max(now) + u64::from(glare.stun) * second;
            self.zombies[index].timers.stunned_until = until.min(now + STUN_LIMIT * second);
        }
        let mut states = BTreeSet::new();
        if self.sees_flash(position, center) {
            states.insert((MonsterCondition::Blind, glare.blind));
        }
        states.insert((MonsterCondition::Deaf, glare.deaf));
        for (kind, seconds) in states {
            // A monster that cannot see or hear refuses its state.
            if self.in_wave(gates::COMBAT_CONDITIONS) && self.combat_enabled() {
                let _ = self.afflict_monster(slot, kind, u32::from(seconds), 0);
            }
        }
    }

    /// The largest `FLASH_PROTECTION` of the survivor. Flash gear and
    /// blindfolds count as 3.
    fn flash_guard(&self) -> u8 {
        let data = self.map.catalog();
        let gear = self.wears("BLIND") || self.wears("FLASH_PROTECTION");
        let mut guard = if gear { 3 } else { 0 };
        let traits = self.mutations().flat_map(|m| &m.flash);
        guard = traits.fold(guard, |best, row| best.max(row.max));
        for (implant, _) in self.installed_bionics() {
            let on = self.bionic_active(&implant.id);
            for row in implant.flash.iter().filter(|row| !row.active || on) {
                guard = guard.max(row.max);
            }
        }
        let worn: BTreeSet<_> = self.worn_armor_ids().collect();
        let carried = self
            .items
            .batches()
            .filter(|(_, batch)| batch.position.is_none());
        for (first, batch) in carried {
            let (rows, powered) = data.item_flash_rows(batch.kind);
            let on = (0..batch.units()).any(|n| worn.contains(&(first + u64::from(n))));
            for row in rows
                .iter()
                .filter(|row| (!row.worn || on) && (!row.active || powered))
            {
                guard = guard.max(row.max);
            }
        }
        guard
    }

    /// BN's `points_for_gas_cloud` and one intensity for each square.
    fn release_cloud(&mut self, center: Point, cloud: GasCloud, salt: u64, now: u64) {
        if self.environment.is_none() {
            return;
        }
        let squares: Vec<_> = square(&self.map, center, cloud.radius)
            .filter(|&p| {
                self.map
                    .resident(p)
                    .is_some_and(|c| c.move_cost().is_some())
                    && !self.vehicle_obstacle(p)
                    && (p == center
                        || self.distance_to(center, p) <= cloud.radius
                            && center
                                .line_to(p)
                                .all(|q| q == p || !self.obstacle(q) && !self.vehicle_obstacle(q)))
            })
            .collect();
        let levels = self.map.catalog().field_levels(cloud.kind);
        let span = u64::from(cloud.max - cloud.min) + 1;
        let mut rolls = self.bomb_rolls("cloud", center, salt, now);
        let cells: Vec<_> = squares
            .into_iter()
            .filter_map(|p| {
                let n = (cloud.min + rolls.below(span) as u8).min(levels);
                (n > 0).then_some((p, n))
            })
            .collect();
        self.place_field_area(cloud.kind, cells);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks: the durations of each distance. Why: BN's numbers. How: table.
    #[test]
    fn a_flash_weakens_with_distance() {
        let rows: Vec<_> = (0..=9)
            .map(|d| glare(d).map(|g| (g.stun, g.blind, g.deaf)))
            .collect();
        assert_eq!(rows[0], Some((10, 18, 60)));
        assert_eq!(rows[4], Some((6, 14, 44)));
        assert_eq!(rows[5], Some((0, 13, 40)));
        assert_eq!(rows[8], Some((0, 10, 28)));
        assert_eq!(rows[9], None);
    }

    /// Checks: the strength against the eyes for each protection. Why: flash
    /// gear lowers it before the halving, which truncates toward zero. How:
    /// every distance with 0, 3 and 6.
    #[test]
    fn protection_lowers_the_strength_before_halving() {
        let row = |guard| {
            (0..=8)
                .map(|d| survivor_strength(d, guard))
                .collect::<Vec<_>>()
        };
        assert_eq!(row(0), [6, 5, 5, 4, 4, 3, 3, 2, 2]);
        assert_eq!(row(3), [4, 4, 3, 3, 2, 2, 1, 1, 0]);
        assert_eq!(row(6), [3, 2, 2, 1, 1, 0, 0, 0, 0]);
    }
}
