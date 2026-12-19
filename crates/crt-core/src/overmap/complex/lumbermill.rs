//! The new bunkhouse has no stairs. A supported climb from its clear
//! outside edge reaches the roof, respecting the two different floor offsets.
use super::{Building, Direction, Vertical, World};
use crate::{Map, Point};

/// BN's mapbuffer::climb_difficulty and map_funcs::climbing_cost for a
/// stationary structure. Neighbouring walls and climbable fixtures brace it.
fn climb_cost(ground: &Map<'_>, at: Point) -> Option<u32> {
    ground.standing_cost(at)?;
    let mut difficulty = 10u32;
    let mut blocked = 0;
    for p in Direction::ALL.into_iter().filter_map(|d| at.neighbor(d)) {
        let cell = ground.at(p)?;
        if cell.move_cost().is_none() {
            blocked += 1;
        }
        if cell.terrain.flags.contains("CLIMBABLE")
            || cell
                .furniture
                .is_some_and(|f| f.flags.contains("CLIMBABLE"))
        {
            difficulty = 5;
        }
    }
    let difficulty = difficulty.saturating_sub(blocked);
    (difficulty <= 5).then_some(50 + 100 * difficulty)
}

impl<'a> Building<'a> {
    /// Use the live lower floor for support. The first ascent can land on
    /// earned terrain that is absent from the original empty-air blueprint.
    pub(super) fn mill_climb(
        &self,
        world: &World<'a>,
        dest: &Map<'_>,
        dir: Vertical,
        origin: Point,
    ) -> Option<(Point, u32)> {
        if world.hp() == 0
            || !world.active_explosives().is_empty()
            || world.grabbed()
            || world.is_riding()
            || world.boarded_vehicle().is_some()
            || world.webbed() > 0
        {
            return None;
        }
        let (ground, roof) = match dir {
            Vertical::Up => (world.map(), dest),
            Vertical::Down => (dest, world.map()),
        };
        for direction in Direction::ALL {
            let Some(next) = origin.neighbor(direction) else {
                continue;
            };
            let (lower, air, upper) = match dir {
                Vertical::Up => (world.player(), origin, next),
                Vertical::Down => {
                    let Some(air) = world.player().neighbor(direction) else {
                        continue;
                    };
                    (next, air, world.player())
                }
            };
            if !roof
                .at(air)
                .is_some_and(|c| c.terrain.flags.contains("NO_FLOOR"))
                || world.mill_roof_at(roof, air)
                || !world.mill_roof_at(roof, upper)
            {
                continue;
            }
            if let Some(cost) = climb_cost(ground, lower) {
                return Some((next, cost));
            }
        }
        None
    }
}

impl World<'_> {
    /// A roof without stairs still needs a physical connection to the
    /// occupied mill below. Require the paid job and a supported edge.
    pub(in crate::overmap) fn connected_mill_roof(&self, roof: &Map<'_>) -> bool {
        let Some(ground) = self.zone_map(&Building::REGION.zone_id()) else {
            return false;
        };
        let Some(lower) = ground
            .floor_sections
            .iter()
            .find(|s| s.map == "lumbermill_1_1_ocu")
        else {
            return false;
        };
        let Some(upper) = roof
            .floor_sections
            .iter()
            .find(|s| s.map == "lumbermill_1_1_roof")
        else {
            return false;
        };
        (0..super::SECTOR_SIZE).any(|y| {
            (0..super::SECTOR_SIZE).any(|x| {
                let local = Point { x, y };
                let (Some(air), Some(at)) = (upper.translate(local), lower.translate(local)) else {
                    return false;
                };
                roof.at(air)
                    .is_some_and(|c| c.terrain.flags.contains("NO_FLOOR"))
                    && climb_cost(ground, at).is_some()
                    && Direction::ALL
                        .into_iter()
                        .filter_map(|d| air.neighbor(d))
                        .any(|p| roof.standing_cost(p).is_some() && self.mill_roof_at(roof, p))
            })
        })
    }
}
