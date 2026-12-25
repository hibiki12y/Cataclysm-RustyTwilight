//! A death releases a finite amount of material. Visit each connected
//! square in distance order, breaking ties with a separate event stream.
//! The regular atmosphere then owns diffusion, exposure and ageing.
use crate::{catalog::FieldRelease, random::Random, Direction, FieldKind, Monster, Point, World};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet},
};

mod bile;
pub(in crate::world) use bile::{seeps_through, BURST_DAZE};

impl World<'_> {
    pub(in crate::world) fn release_death_fields(&mut self, actor: &Monster<'_>) {
        if !self.death_effects_enabled() {
            return;
        }
        crate::world::tactics::fungi::fungal_death(self, actor);
        let Some(def) = actor.definition else {
            return;
        };
        let splashes = self.in_wave(1);
        if splashes {
            self.burst_bile(actor, def);
        }
        if self.environment.is_none() {
            return;
        }
        for release in def.death_fields() {
            let kind = release.kind;
            if splashes && kind == FieldKind::Bile {
                continue;
            }
            let mut rolls = self.field_rolls(
                self.elapsed_moves,
                kind,
                actor.spawn_index as u64 ^ 0x6465_6174_6800_0000,
            );
            let cells = self.release_cells(actor.position, release, &mut rolls);
            self.place_field_area(kind, cells);
        }
    }

    pub(super) fn spread_fire(&mut self, actor: &Monster<'_>, amount: u16) {
        self.spread_release(actor, FieldKind::Fire, amount, 3);
    }

    /// BN shares the remaining fire or bile evenly between the squares of the
    /// next ring, with one level up to the peak for each. A small fire is
    /// therefore thin around its center, and walls make it denser instead of
    /// weaker.
    fn spread_release(&mut self, actor: &Monster<'_>, kind: FieldKind, amount: u16, peak: u8) {
        if self.environment.is_none() {
            return;
        }
        let mut rolls = self.field_rolls(
            self.elapsed_moves,
            kind,
            actor.spawn_index as u64 ^ 0x6465_6174_6800_0000,
        );
        let cells = self.ring_cells(actor.position, kind, [amount, peak.into()], &mut rolls);
        self.place_field_area(kind, cells);
    }

    fn ring_cells(
        &self,
        center: Point,
        kind: FieldKind,
        [amount, peak]: [u16; 2],
        rolls: &mut Random,
    ) -> Vec<(Point, u8)> {
        let mut remaining = amount;
        let mut result = Vec::new();
        let mut seen = HashSet::from([center]);
        let mut ring = vec![(0, center)];
        while !ring.is_empty() {
            let share = (remaining / ring.len() as u16).clamp(1, peak);
            // The last units reach a random part of their ring.
            ring.sort_by_key(|&(order, _)| order);
            let mut next = Vec::new();
            for (_, at) in ring {
                if remaining == 0 {
                    return result;
                }
                let added = share
                    .min(peak.saturating_sub(self.field_at(at, kind).into()))
                    .min(remaining);
                if added > 0 {
                    result.push((at, added as u8));
                }
                // A square that is already full still uses up one unit.
                remaining -= added.max(1);
                for dir in Direction::ALL {
                    let Some(p) = at.neighbor(dir) else {
                        continue;
                    };
                    let diagonal = at.x != p.x && at.y != p.y;
                    let sealed = diagonal
                        && !self.admits_field(Point { x: p.x, y: at.y })
                        && !self.admits_field(Point { x: at.x, y: p.y });
                    if !sealed && self.admits_field(p) && seen.insert(p) {
                        next.push((rolls.next(), p));
                    }
                }
            }
            ring = next;
        }
        result
    }

    fn admits_field(&self, p: Point) -> bool {
        self.map
            .resident(p)
            .is_some_and(|c| c.move_cost().is_some())
            && !self.vehicle_obstacle(p)
    }

    fn release_cells(
        &self,
        center: Point,
        release: FieldRelease,
        rolls: &mut Random,
    ) -> Vec<(Point, u8)> {
        let mut remaining =
            release.minimum + rolls.below(u64::from(release.maximum - release.minimum) + 1) as u16;
        let mut result = Vec::new();
        let mut queue = BinaryHeap::from([Reverse((0u16, 0u64, center.y, center.x))]);
        let mut best = HashMap::from([(center, 0u16)]);
        while let Some(Reverse((distance, _, y, x))) = queue.pop() {
            let at = Point { x, y };
            if best[&at] != distance {
                continue;
            }
            let density = if distance <= release.dense {
                release.intensity
            } else {
                1 + rolls.below(u64::from(release.intensity)) as u8
            };
            let available = density.min(3 - self.field_at(at, release.kind));
            let added = u16::from(available).min(remaining);
            if added > 0 {
                remaining -= added;
                result.push((at, added as u8));
                if remaining == 0 {
                    break;
                }
            }
            if distance >= release.reach {
                continue;
            }
            for dir in Direction::ALL {
                let Some(p) = at.neighbor(dir) else {
                    continue;
                };
                let diagonal = x != p.x && y != p.y;
                let cost = distance + if diagonal { 14 } else { 10 };
                if cost > release.reach
                    || best.get(&p).is_some_and(|&d| d <= cost)
                    || !self.admits_field(p)
                {
                    continue;
                }
                // Two closed faces meeting at a corner seal that passage.
                if diagonal
                    && !self.admits_field(Point { x: p.x, y })
                    && !self.admits_field(Point { x, y: p.y })
                {
                    continue;
                }
                best.insert(p, cost);
                queue.push(Reverse((cost, rolls.next(), p.y, p.x)));
            }
        }
        result
    }
}
