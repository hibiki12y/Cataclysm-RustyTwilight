//! BN overmap::move_hordes, overmap::signal_hordes and
//! sounds::get_signal_for_hordes. Distances are in submaps.
use super::*;
use crate::overmap::LevelCoord;

impl Submap {
    pub(super) fn offset(self, rolls: &mut Random, radius: i64) -> Self {
        let mut shift = || rolls.below((2 * radius + 1) as u64) as i64 - radius;
        let point = Self(self.0 + shift(), self.1 + shift());
        if point.valid() {
            point
        } else {
            self
        }
    }
}

impl Pack {
    pub(super) fn retarget(&mut self, frontier: Frontier, rolls: &mut Random) {
        if self.city {
            // Prefer the closest real intersection. Adjacent bands can
            // be closer when their arterial has a one-tile offset.
            let here = self.pos.region();
            let mut best = None;
            for x in [-7, 0, 7] {
                for y in [-7, 0, 7] {
                    let hub = frontier.city_center(RegionCoord::new(
                        here.x.saturating_add(x),
                        here.y.saturating_add(y),
                    ));
                    if hub == RegionCoord::VALLEY {
                        continue;
                    }
                    let point = Submap::center(hub);
                    let candidate = (self.pos.distance(point), point);
                    if best.map_or(true, |old| candidate < old) {
                        best = Some(candidate);
                    }
                }
            }
            if let Some((_, hub)) = best {
                self.target = hub.offset(rolls, 2);
                self.interest = 100;
                return;
            }
        }
        self.target = self.pos.offset(rolls, 10);
        self.interest = 30;
    }
    pub(super) fn signal(&mut self, rolls: &mut Random, source: Submap, power: u64) {
        let distance = self.pos.distance(source);
        if distance > power {
            return;
        }
        let calculated = (power + 1 - distance) * 15;
        let initial = calculated.max(30);
        if rolls.below(u64::from(self.interest) + 1) >= initial {
            return;
        }
        if self.target.distance(source) < 5 {
            self.target = Submap(
                (self.target.0 + source.0) / 2,
                (self.target.1 + source.1) / 2,
            );
            self.interest =
                (u64::from(self.interest) + 3 + rolls.below(calculated - 2)).min(100) as u8;
        } else {
            self.target = source;
            self.interest = initial.min(100) as u8;
        }
    }

    /// Compare to the exact mean, preserving fractional speeds.
    pub(super) fn sets_out(&self, roster: &[roster::Entry], rolls: &mut Random) -> bool {
        let speed = self
            .members
            .iter()
            .map(|&uid| u64::from(roster[usize::from(uid)].speed))
            .sum::<u64>();
        rolls.below(101) < u64::from(self.interest)
            && rolls.below(201) * (self.members.len() as u64) < speed
    }
}

impl Hordes {
    pub(super) fn advance(&mut self, frontier: Frontier) {
        for pack in &mut self.packs {
            pack.interest = pack.interest.saturating_sub(1);
            if pack.interest <= 15 || pack.target == pack.pos {
                pack.retarget(frontier, &mut self.rolls);
            }
            // Wilderness is the frontier's forest class. It has no
            // separate dense forest or river-center terrain classes.
            if frontier.kind(pack.pos.region()) == RegionKind::Wilderness
                && self.rolls.below(3) != 0
                || !pack.sets_out(&self.roster, &mut self.rolls)
            {
                continue;
            }
            pack.pos.0 += (pack.target.0 - pack.pos.0).signum();
            pack.pos.1 += (pack.target.1 - pack.pos.1).signum();
        }
    }
}

pub(super) fn power(volume: u8, region: RegionKind, season: Season, z: i8) -> Option<u64> {
    let absorption = match region {
        RegionKind::Road => 0,
        RegionKind::Wilderness if season == Season::Autumn => 20,
        RegionKind::Wilderness => 26,
        _ => 12,
    } + if season == Season::Winter { 42 } else { 0 };
    carry(volume, absorption, z.min(0).unsigned_abs())
}

/// BN weighs every sound by its way up to the ground, even for a group that
/// stands beside it in the same sewer. Count the floors to the pack instead.
/// A sound made in a tunnel meets walls, but no leaves and no snow.
pub(super) fn power_below(
    volume: u8,
    region: RegionKind,
    season: Season,
    z: i8,
    pack: i8,
) -> Option<u64> {
    if z == 0 {
        power(volume, region, season, pack)
    } else {
        carry(volume, 12, z.abs_diff(pack))
    }
}

fn carry(volume: u8, absorption: i32, floors: u8) -> Option<u64> {
    let adjusted = i32::from(volume) - i32::from(floors) * 42;
    if adjusted < 110 {
        return None;
    }
    let outgoing = adjusted - 50 - absorption;
    // Weather already attenuates the input in World::noise. BN compares
    // the remaining sound with a 35 dB ground-level ambient baseline.
    if outgoing < 35 {
        return None;
    }
    Some((8 + (outgoing as u64 * 1000).div_ceil(3333)).min(26))
}

impl World<'_> {
    pub(in crate::world) fn signal_hordes(&mut self, source: Point, volume: u8, at: u64) {
        let Some(life) = self.lifecycle.as_mut() else {
            return;
        };
        let Some(hordes) = &mut life.hordes else {
            return;
        };
        let Some(senses) = &self.senses else { return };
        let id = self.zones.active.as_deref().unwrap_or("valley");
        let Some(level) = LevelCoord::on_map(id, &self.map) else {
            return;
        };
        let frontier = Frontier::new(life.seed);
        let kind = frontier.kind(level.region);
        let season = senses.calendar.at(at).season;
        let pos = Submap::at(level.region, &self.map, source);
        if let Some(power) = power(volume, kind, season, level.z) {
            for pack in &mut hordes.packs {
                pack.signal(&mut hordes.rolls, pos, power);
            }
        }
        if let Some(below) = &mut hordes.underground {
            let tunnels = Tunnels::new(frontier, life.zones.keys());
            below.signal(&tunnels, pos, |z| {
                power_below(volume, kind, season, level.z, z)
            });
        }
    }
}
