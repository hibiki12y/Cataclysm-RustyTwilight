//! BN fills a connected puddle in rounds. A new litre can deepen an
//! existing tile or reach one more open tile on the puddle's boundary.
use super::{index, Cloud, Direction, FieldKind, Point, Result, World};
use anyhow::ensure;
use std::collections::{BTreeMap, BTreeSet};

const MAX_TILES: usize = 90;
const MAX_AMOUNT: u64 = MAX_TILES as u64 * 3;

impl World<'_> {
    pub(in crate::world) fn spill_milk(&mut self, center: Point, ml: u64) -> Result<()> {
        ensure!(
            self.native_companion_actions_enabled() && self.environment.is_some(),
            "milk spills require native fields"
        );
        let key = |p: Point| (self.distance_to(center, p), p.x, p.y);
        let neighbors = |p: Point| {
            Direction::ALL
                .into_iter()
                .filter_map(move |d| p.neighbor(d))
        };
        let mut open = BTreeSet::new();
        let mut pool = BTreeMap::new();
        let mut existing = 0;
        let mut visit = vec![center];
        while let Some(p) = visit.pop() {
            if pool.contains_key(&key(p)) {
                continue;
            }
            let depth = self.field_at(p, FieldKind::Milk);
            if depth == 0 {
                if p == center || self.map.standing_cost(p).is_some() && !self.vehicle_obstacle(p) {
                    open.insert(key(p));
                }
                continue;
            }
            pool.insert(key(p), depth);
            existing += u64::from(depth);
            if existing >= MAX_AMOUNT {
                return Ok(());
            }
            visit.extend(neighbors(p));
        }

        let mut left = ml.div_ceil(1000).clamp(1, MAX_AMOUNT - existing);
        while left > 0 {
            let before = left;
            for depth in pool.values_mut() {
                if *depth < 3 {
                    *depth += 1;
                    left -= 1;
                    if left == 0 {
                        break;
                    }
                }
            }
            if left > 0 && pool.len() < MAX_TILES {
                if let Some(tile @ (_, x, y)) = open.pop_first() {
                    pool.insert(tile, 1);
                    left -= 1;
                    for p in neighbors(Point { x, y }) {
                        if !pool.contains_key(&key(p))
                            && self.field_at(p, FieldKind::Milk) == 0
                            && self.map.standing_cost(p).is_some()
                            && !self.vehicle_obstacle(p)
                        {
                            open.insert(key(p));
                        }
                    }
                }
            }
            if before == left {
                break;
            }
        }

        // BN modifies the intensity of an old spill without resetting its age.
        let fields = &mut self.environment.as_mut().expect("checked above").here;
        for ((_, x, y), intensity) in pool {
            fields
                .cells
                .entry(index(&self.map, Point { x, y }))
                .or_default()
                .entry(FieldKind::Milk)
                .and_modify(|cloud| cloud.intensity = intensity)
                .or_insert(Cloud { intensity, age: 0 });
        }
        self.invalidate_visibility();
        self.observe();
        Ok(())
    }
}
