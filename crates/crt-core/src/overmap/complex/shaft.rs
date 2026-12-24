//! BN's water_tower starts in a closed shaft. Register the exterior and
//! underground floors without moving through the locked gate on turn zero.
use super::{Building, LevelCoord, Point, World, SECTOR_SIZE};
use crate::{overmap::Vertical, Direction, GeneratedMap};
use anyhow::{ensure, Context, Result};

pub(super) fn initial<'a>(g: GeneratedMap<'a>, id: &str, z: i8, seed: u64) -> Result<World<'a>> {
    if id == "water_tower" && z == 0 {
        // The geometric centre is behind a steel door and a chain-link fence.
        // The road gates must instead be in the component outside that fence.
        World::from_frontier(g, seed, Point { x: 0, y: 0 })
    } else {
        World::from_sector(g, seed)
    }
}

impl<'a> Building<'a> {
    /// Find the shaft entrance from the paired generated stairs.
    pub fn shaft_entry(&self) -> Result<Point> {
        ensure!(self.id == "water_tower", "not a water tower");
        let shaft = &self.floors.get(&-1).context("missing shaft")?.initial;
        let top = &self.floors.get(&0).context("missing ground floor")?.initial;
        (0..SECTOR_SIZE)
            .flat_map(|y| (0..SECTOR_SIZE).map(move |x| Point { x, y }))
            .find(|&p| {
                shaft.map().at(p).is_some_and(|c| Vertical::Up.available(c))
                    && top.map().at(p).is_some_and(|c| Vertical::Down.available(c))
                    && shaft.items_at(p).is_empty()
                    && !shaft.monsters().iter().any(|m| m.position == p)
            })
            .context("no water tower stairs")
    }

    /// Start in water_tower_-1zl and keep the real ground floor parked above it.
    pub fn activate_shaft(&self, w: &mut World<'a>) -> Result<()> {
        ensure!(
            self.id == "water_tower"
                && w.active_zone() == "valley"
                && w.elapsed_moves() == 0
                && w.visited_zones().count() == 1,
            "expected a fresh water tower campaign"
        );
        let ground = LevelCoord::surface(Self::REGION);
        let lower = ground.neighbor(Vertical::Down).context("missing shaft")?;
        let shaft = self.fresh(lower.z)?;
        let top = self.fresh(0)?;
        let at = self.shaft_entry()?;
        let mut next = w.clone();
        next.place_in_zone(
            &ground.zone_id(),
            Some(top),
            self.gate(Direction::West)
                .context("missing tower entrance")?,
        )?;
        // The freshly parked ground floor must have the same population
        // history as one visited on foot, even for a start below it.
        if next.community_enabled() {
            next.populate_residents(self.sections(0), self.seed)?;
        }
        if next.vehicles_enabled() {
            next.populate_vehicle_sections(self.sections(0), self.seed)?;
        }
        next.place_in_zone(&lower.zone_id(), Some(shaft), at)?;
        *w = next;
        Ok(())
    }

    fn landing(&self, w: &World<'a>, ledge: Point) -> Option<(LevelCoord, Point, u8)> {
        let p = w.player();
        let from = w.level_coord()?;
        if from.region != Self::REGION
            || from.z <= 0
            || w.elevation() != from.z
            || !w.active_explosives().is_empty()
            || w.hp() == 0
            || p.x.abs_diff(ledge.x).max(p.y.abs_diff(ledge.y)) != 1
            || !w.map().at(ledge)?.terrain.flags.contains("NO_FLOOR")
        {
            return None;
        }
        let origin = self.floors.get(&from.z)?.offset;
        // A descent can only cross previously visited floors. This lets us
        // check the live terrain and avoids creating hidden visits on a fall.
        for z in (0..from.z).rev() {
            let coord = LevelCoord {
                region: from.region,
                z,
            };
            let map = w.zone_map(&coord.zone_id())?;
            let dest = self.floors.get(&z)?.offset;
            let shift = |n: u16, i: usize| {
                u16::try_from(
                    i64::from(n)
                        + (i64::from(origin[i]) - i64::from(dest[i])) * i64::from(SECTOR_SIZE),
                )
                .ok()
            };
            let at = Point {
                x: shift(ledge.x, 0)?,
                y: shift(ledge.y, 1)?,
            };
            let c = map.at(at)?;
            if c.terrain.flags.contains("NO_FLOOR") {
                continue;
            }
            if !super::super::frontier::roads::safe(c) {
                return None;
            }
            return Some((coord, at, (from.z - z) as u8));
        }
        None
    }

    /// Show the full drop before asking a player to confirm the descent.
    pub fn ledge_height(&self, w: &World<'a>, ledge: Point) -> Option<u8> {
        self.landing(w, ledge).map(|(_, _, height)| height)
    }

    /// Descend to the first real floor under adjacent open air. A refused
    /// landing (including an occupied square) consumes no time or random rolls.
    pub fn descend_ledge(&self, w: &mut World<'a>, ledge: Point) -> Result<u8> {
        let (coord, at, height) = self
            .landing(w, ledge)
            .context("no safe landing below this ledge")?;
        let mut next = w.clone();
        // BN stops the haul on the open ledge, so the items stay above.
        let hauled = next.abandon_haul();
        let climbable = next.in_wave(crate::world::gates::W_LEDGES)
            && next.climbing_moves(&coord.zone_id(), at).is_some();
        next.enter_zone_at(&coord.zone_id(), None, at)?;
        next.climb_off_ledge(height, climbable)?;
        if hauled {
            next.tell_haul_stopped();
        }
        *w = next;
        Ok(height)
    }
}
