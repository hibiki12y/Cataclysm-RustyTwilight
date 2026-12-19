//! Only show what can actually be observed. Reports from an adjacent
//! survivor give a single nearby region, with no counts or destinations.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct HordeSighting {
    pub region: RegionCoord,
    /// A second size band is only available on direct observation.
    pub large: Option<bool>,
}

impl World<'_> {
    pub fn horde_sightings(&self) -> Vec<HordeSighting> {
        let Some(hordes) = self.lifecycle.as_ref().and_then(|l| l.hordes.as_ref()) else {
            return vec![];
        };
        let Some(here) = RegionCoord::from_zone_id(self.active_zone()) else {
            return vec![];
        };
        if self.map.elevation() != 0 || !self.senses_enabled() || self.hp == 0 {
            return vec![];
        }
        let daylight = self.ambient_light() >= 40 && !self.sheltered(self.player);
        let neighbor = self.npcs().any(|n| {
            n.alive()
                && !n.hostile
                && n.zone == self.active_zone()
                && self.distance_to(self.player, n.position) <= 2
                && self.can_see(n.position)
        });
        let mut counts = BTreeMap::<RegionCoord, usize>::new();
        for pack in &hordes.packs {
            let region = pack.pos.region();
            if region != here && region.x.abs_diff(here.x).max(region.y.abs_diff(here.y)) <= 3 {
                *counts.entry(region).or_default() += pack.members.len();
            }
        }
        let local = self
            .zombies
            .iter()
            .filter(|m| self.from_horde(m) && self.can_see(m.position))
            .count();
        let mut result = Vec::new();
        if local >= 3 {
            result.push(HordeSighting {
                region: here,
                large: Some(local > 6),
            });
        }
        let mut rumor = None;
        for (region, size) in counts {
            if size < 3 {
                continue;
            }
            let dx = region.x - here.x;
            let dy = region.y - here.y;
            let distance = dx.abs().max(dy.abs());
            let edge = |d: i32, p: u16, n: u16| match d.signum() {
                -1 => 0,
                0 => p,
                _ => n - 1,
            };
            let p = Point {
                x: edge(dx, self.player.x, self.map.width()),
                y: edge(dy, self.player.y, self.map.height()),
            };
            if distance == 1 && daylight && self.map.outdoors(p) && self.can_see(p) {
                result.push(HordeSighting {
                    region,
                    large: Some(size > 6),
                });
            } else if neighbor && rumor.map_or(true, |(d, _)| distance < d) {
                rumor = Some((distance, region));
            }
        }
        if let Some((_, region)) = rumor {
            result.push(HordeSighting {
                region,
                large: None,
            });
        }
        result
    }
}
