//! River crossings on the arterial roads, and what a region's map is told about the regions
//! around it. Both belong to the rules of `W_MAPGEN_RULES`; without them a frontier has no
//! crossing and its maps are those of `build_populated`.
//!
//! A crossing is BN's elevated bridge at ground level (`overmap::elevate_bridges`): a
//! `bridgehead_ground` region, the water under the span (`bridge_under`) and the other
//! bridgehead. CRT has no ramps yet, so the deck above cannot be walked and the road ends at
//! each bridgehead; the regions beside the crossing lead around it.

use anyhow::Result;

use super::{side, Frontier, RegionCoord, RegionKind, SIDES};
use crate::{
    random::Random, world::gates, Catalog, Direction, GeneratedMap, MapLibrary, Neighbors,
};

/// The valley's own two roads have none: they are the first way out.
const STRIP: i32 = 7;

/// The part of a crossing that a region holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BridgePart {
    /// A bridgehead. Its road leads away toward `road`, the water lies opposite.
    Head { road: Direction },
    /// The water under the span, which no one can walk to.
    Under { north_south: bool },
}

impl BridgePart {
    /// The BN overmap terrain and mapgen id.
    pub fn id(self) -> &'static str {
        match self {
            Self::Head { .. } => "bridgehead_ground",
            Self::Under { .. } => "bridge_under",
        }
    }

    /// Quarter turns of the BN record, which has the road of a head to the north.
    fn turns(self) -> u16 {
        match self {
            Self::Head { road } => side(road).map_or(0, |side| side as u16),
            Self::Under { north_south } => u16::from(!north_south),
        }
    }

    /// No way through the boundary toward `direction`.
    fn closed(self, direction: Direction) -> bool {
        match self {
            Self::Head { road } => direction != road,
            Self::Under { .. } => true,
        }
    }
}

fn opposite(direction: Direction) -> Direction {
    side(direction).map_or(direction, |side| SIDES[(side + 2) % 4])
}

impl Frontier {
    fn ruled(&self) -> bool {
        self.wave
            .is_some_and(|wave| wave.reaches(gates::W_MAPGEN_RULES))
    }

    /// The crossing whose water region is `middle` along the road through `line`.
    fn spans(&self, line: i32, middle: i32, north_south: bool) -> bool {
        let at = |along: i32| {
            if north_south {
                RegionCoord::new(line, along)
            } else {
                RegionCoord::new(along, line)
            }
        };
        let straight = |along| {
            let (dx, dy) = self.offsets(at(along));
            let across = if north_south { dx } else { dy };
            across == 0 && self.kind(at(along)) == RegionKind::Road
        };
        middle.rem_euclid(STRIP) == 3
            && line.saturating_add(3).div_euclid(STRIP) != 0
            // Each bridgehead needs an open road on its only usable side.
            && self.allows_region(at(middle.saturating_sub(2)))
            && self.allows_region(at(middle.saturating_add(2)))
            && (middle.saturating_sub(1)..=middle.saturating_add(1)).all(straight)
            && Random(self.seed ^ 0x6272_6964_6765 ^ Random(at(middle).bits()).next()).below(2) == 0
    }

    /// The part of a river crossing at `coord`, if the game has crossings and one is here.
    pub fn bridge(&self, coord: RegionCoord) -> Option<BridgePart> {
        if !self.ruled() {
            return None;
        }
        [true, false].into_iter().find_map(|north_south| {
            let (line, along, back, ahead) = if north_south {
                (coord.x, coord.y, Direction::North, Direction::South)
            } else {
                (coord.y, coord.x, Direction::West, Direction::East)
            };
            if self.spans(line, along, north_south) {
                Some(BridgePart::Under { north_south })
            } else if self.spans(line, along.saturating_add(1), north_south) {
                Some(BridgePart::Head { road: back })
            } else if self.spans(line, along.saturating_sub(1), north_south) {
                Some(BridgePart::Head { road: ahead })
            } else {
                None
            }
        })
    }

    /// Whether water closes the boundary of `coord` toward `direction`, from either side.
    pub(super) fn waterlogged(&self, coord: RegionCoord, direction: Direction) -> bool {
        let closed = |at, toward| self.bridge(at).is_some_and(|part| part.closed(toward));
        closed(coord, direction)
            || coord
                .neighbor(direction)
                .is_some_and(|other| closed(other, opposite(direction)))
    }

    /// The overmap terrain that stands for a region in BN's neighbor conditions.
    pub(super) fn terrain(&self, coord: RegionCoord) -> &'static str {
        if self.is_rock_border(coord) {
            return super::ROCK_BORDER;
        }
        if let Some(part) = self.bridge(coord) {
            return part.id();
        }
        match self.kind(coord) {
            RegionKind::Road => "road",
            RegionKind::City => "house",
            RegionKind::Wilderness => "forest",
            RegionKind::Valley | RegionKind::Special => "field",
        }
    }

    /// What lies around a region, as its map's conditions and ground see it.
    pub(in crate::overmap) fn neighbors(&self, coord: RegionCoord) -> Neighbors {
        let mut around = Neighbors::default();
        let own = self.bridge(coord);
        let at = |dx: i32, dy: i32| {
            Some(RegionCoord::new(
                coord.x.checked_add(dx)?,
                coord.y.checked_add(dy)?,
            ))
        };
        let steps = [
            ("north", 0, -1),
            ("east", 1, 0),
            ("south", 0, 1),
            ("west", -1, 0),
            ("north_east", 1, -1),
            ("south_east", 1, 1),
            ("south_west", -1, 1),
            ("north_west", -1, -1),
        ];
        for (name, dx, dy) in steps {
            if let Some(other) = at(dx, dy) {
                around.set(name, self.terrain(other));
            }
        }
        // The river runs across a crossing, though no region holds more of it.
        match own {
            Some(BridgePart::Under { north_south }) => {
                let banks = if north_south {
                    ["east", "west"]
                } else {
                    ["north", "south"]
                };
                for name in banks.into_iter().chain([
                    "north_east",
                    "south_east",
                    "south_west",
                    "north_west",
                ]) {
                    around.set(name, "river_center");
                }
            }
            Some(BridgePart::Head { road }) => {
                let water = opposite(road);
                for (index, name) in ["north", "east", "south", "west"].into_iter().enumerate() {
                    if SIDES[index] != road && SIDES[index] != water {
                        around.set(name, "river");
                    }
                }
                let corners = match water {
                    Direction::North => ["north_east", "north_west"],
                    Direction::East => ["north_east", "south_east"],
                    Direction::South => ["south_east", "south_west"],
                    _ => ["south_west", "north_west"],
                };
                for name in corners {
                    around.set(name, "river");
                }
            }
            None => {}
        }
        around
    }

    /// The map of one site before the frontier joins its roads.
    pub(super) fn site_map<'a>(
        &self,
        catalog: &'a Catalog,
        maps: &MapLibrary,
        coord: RegionCoord,
        id: &str,
    ) -> Result<GeneratedMap<'a>> {
        let seed = self.region_seed(coord);
        if id == "slimepit_down" {
            let entrances: Vec<_> = super::SIDES
                .iter()
                .filter_map(|&d| self.gate(coord, d))
                .collect();
            return maps.slime_pit_entrance(catalog, seed, &entrances, &self.neighbors(coord));
        }
        if !self.ruled() {
            return maps.build_populated(catalog, id, seed);
        }
        let turns = self.bridge(coord).map_or(0, BridgePart::turns);
        maps.build_on(catalog, id, seed, &self.neighbors(coord), turns)
    }
}
