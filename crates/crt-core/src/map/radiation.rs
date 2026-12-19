//! Background radiation belongs to the square, independently of visible
//! clouds. Cloned and parked maps share the initial, usually empty layer.
use super::{Map, Point};
use crate::fingerprint::Fingerprint;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, Default)]
pub(crate) struct Radiation(Arc<BTreeMap<u32, u32>>);

fn key(p: Point) -> u32 {
    (u32::from(p.y) << 16) | u32::from(p.x)
}

fn point(k: u32) -> Point {
    Point {
        x: k as u16,
        y: (k >> 16) as u16,
    }
}

impl Radiation {
    pub(crate) fn set(&mut self, p: Point, value: u32) {
        if value > 0 {
            Arc::make_mut(&mut self.0).insert(key(p), value);
        } else if self.0.contains_key(&key(p)) {
            Arc::make_mut(&mut self.0).remove(&key(p));
        }
    }
    pub(crate) fn stamp(&mut self, origin: Point, site: &Map<'_>) {
        if !self.0.is_empty() {
            Arc::make_mut(&mut self.0).retain(|&k, _| {
                let p = point(k);
                p.x < origin.x
                    || p.y < origin.y
                    || p.x - origin.x >= site.width
                    || p.y - origin.y >= site.height
            });
        }
        self.append(origin, site);
    }
    pub(crate) fn append(&mut self, origin: Point, site: &Map<'_>) {
        for (p, n) in site.irradiated_squares() {
            self.set(
                Point {
                    x: p.x + origin.x,
                    y: p.y + origin.y,
                },
                n,
            );
        }
    }
    pub(crate) fn transform(&self, transform: impl Fn(Point) -> Option<Point>) -> Self {
        let mut result = Self::default();
        for (&k, &n) in self.0.iter() {
            if let Some(at) = transform(point(k)) {
                result.set(at, n);
            }
        }
        result
    }
    pub(crate) fn fingerprint(&self) -> Option<u64> {
        if self.0.is_empty() {
            return None;
        }
        let mut h = Fingerprint::new();
        h.record(self.0.as_ref()).expect("radiation map");
        Some(h.finish())
    }
}

impl Map<'_> {
    /// Return the original BN map reading before any later contamination.
    pub fn initial_radiation(&self, p: Point) -> Option<u32> {
        self.at(p)?;
        Some(self.radiation.0.get(&key(p)).copied().unwrap_or(0))
    }
    pub fn irradiated_squares(&self) -> impl Iterator<Item = (Point, u32)> + '_ {
        self.radiation.0.iter().map(|(&k, &n)| (point(k), n))
    }
}
