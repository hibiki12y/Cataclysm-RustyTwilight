//! A death releases a finite amount of material. Visit each connected
//! square in distance order, breaking ties with a separate event stream.
//! The regular atmosphere then owns diffusion, exposure and ageing.
use crate::{catalog::FieldRelease, random::Random, Direction, Monster, Point, World};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

impl World<'_> {
    pub(super) fn release_death_fields(&mut self, actor: &Monster<'_>) {
        if self.environment.is_none() || !self.death_effects_enabled() {
            return;
        }
        let Some(def) = actor.definition else {
            return;
        };
        for release in def.death_fields() {
            self.release_field(actor, release);
        }
    }

    pub(super) fn release_field(&mut self, actor: &Monster<'_>, release: FieldRelease) {
        let kind = release.kind;
        let mut rolls = self.field_rolls(
            self.elapsed_moves,
            kind,
            actor.spawn_index as u64 ^ 0x6465_6174_6800_0000,
        );
        let cells = self.release_cells(actor.position, release, &mut rolls);
        self.place_field_area(kind, cells);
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
        let open = |p| {
            self.map
                .resident(p)
                .is_some_and(|c| c.move_cost().is_some())
                && !self.vehicle_obstacle(p)
        };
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
                if cost > release.reach || best.get(&p).is_some_and(|&d| d <= cost) || !open(p) {
                    continue;
                }
                // Two closed faces meeting at a corner seal that passage.
                if diagonal && !open(Point { x: p.x, y }) && !open(Point { x, y: p.y }) {
                    continue;
                }
                best.insert(p, cost);
                queue.push(Reverse((cost, rolls.next(), p.y, p.x)));
            }
        }
        result
    }
}
