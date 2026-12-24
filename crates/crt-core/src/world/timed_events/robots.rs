//! The robots that the police send after an alarm or a failed break-in.

use super::{TimedEvent, TimedEventNotice, TimedEventReport, World};
use crate::{
    overmap::LevelCoord,
    world::lifecycle::{BirthCause, Newborn, Side},
    Distance, Map, MonsterDefinition, Point,
};

/// BN's submap has this many squares on each side.
const SUBMAP: i32 = 12;

/// How far the survivor can go before a police robot loses them, in submaps.
const SEARCH: f64 = 4.;

/// A robot that arrives keeps at least this distance if the map has room.
const APPROACH: u16 = 12;

const EYEBOT: &str = "mon_eyebot";
const POLICE: [&str; 2] = ["mon_copbot", "mon_riotbot"];

/// A robot that came for the survivor. It is an ordinary one in every way.
pub(in crate::world) static ROBOT_RESPONSE: BirthCause = BirthCause {
    name: "robot_response",
    wave: super::WAVE,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none()
            && birth.side == Side::Wild
            && (birth.kind == EYEBOT || POLICE.contains(&birth.kind.as_str()))
    },
    shape: |_, _| {},
};

/// A submap in one of the two grids of the game. Squares of a BN save have
/// their own coordinates, and the regions of a campaign have another origin.
#[derive(Clone, Copy)]
enum Submap {
    Native([i32; 3]),
    Region([i64; 3]),
}

impl Submap {
    fn of(zone: &str, map: &Map<'_>, p: Point) -> Option<[Option<Self>; 2]> {
        let native = map
            .absolute_position(p)
            .map(|[x, y, z]| Self::Native([x.div_euclid(SUBMAP), y.div_euclid(SUBMAP), z]));
        // One region is two submaps wide. The valley is larger and counts by
        // its halves, as it does for the zombie hordes.
        let region = LevelCoord::on_map(zone, map).map(|level| {
            let half = |at: u16, size: u16| i64::from(at >= size / 2);
            Self::Region([
                2 * i64::from(level.region.x) + half(p.x, map.width()),
                2 * i64::from(level.region.y) + half(p.y, map.height()),
                i64::from(level.z),
            ])
        });
        (native.is_some() || region.is_some()).then_some([native, region])
    }

    /// The way from here to `to`, if both are in the same grid.
    fn offset(self, to: Self) -> Option<[f64; 3]> {
        match (self, to) {
            (Self::Native(a), Self::Native(b)) => {
                Some([0, 1, 2].map(|i| f64::from(b[i]) - f64::from(a[i])))
            }
            (Self::Region(a), Self::Region(b)) => Some([0, 1, 2].map(|i| (b[i] - a[i]) as f64)),
            _ => None,
        }
    }
}

impl World<'_> {
    /// About once in 50 seconds an eyebot looks for a survivor who is not
    /// below ground. BN lets a world switch these robots off.
    pub(super) fn eyebot_searches(&self, event: &TimedEvent, second: u64) -> bool {
        self.elevation() >= 0
            && event.stream(second).below(50) == 0
            && self.map.catalog().options().bool("DISABLE_ROBOT_RESPONSE") != Some(true)
    }

    /// Land an eyebot on any outdoor square. If there is none, the survivor is
    /// safe for now and the search goes on.
    pub(super) fn send_eyebot(&mut self, event: &TimedEvent, second: u64) -> bool {
        let mut rng = event.stream(second);
        rng.below(50); // The search has used this number.
        let landing: Vec<_> = self
            .robot_squares(EYEBOT)
            .filter(|&p| self.map.outdoors(p))
            .collect();
        if landing.is_empty() {
            return false;
        }
        let at = landing[rng.below(landing.len() as u64) as usize];
        if !self.add_robot(EYEBOT, at) {
            return false;
        }
        if self.can_see(at) {
            self.timed_events.report = Some(TimedEventReport {
                notice: TimedEventNotice::Eyebot,
                second,
            });
        }
        true
    }

    /// Send one of the two police robots, unless the survivor has gone too far
    /// from the place that was reported.
    pub(super) fn send_police_robot(&mut self, event: &TimedEvent) {
        let Some([dx, dy, dz]) = self.way_from(event) else {
            return;
        };
        let distance = match self.distance {
            Distance::Square => dx.abs().max(dy.abs()).max(dz.abs()),
            Distance::Circular => dx.hypot(dy).hypot(dz).round(),
        };
        if distance > SEARCH {
            return;
        }
        let kind = POLICE[event.stream(event.until).below(2) as usize];
        // It comes in at the corner on the side of the report. BN takes the
        // far corner for a survivor who did not leave.
        let corner = Point {
            x: if dx > 0. { 0 } else { self.map.width() - 1 },
            y: if dy > 0. { 0 } else { self.map.height() - 1 },
        };
        let gap = |a: Point, b: Point| a.x.abs_diff(b.x).max(a.y.abs_diff(b.y));
        let entry = self
            .robot_squares(kind)
            .min_by_key(|&p| (gap(p, self.player) < APPROACH, gap(p, corner)));
        if let Some(at) = entry {
            self.add_robot(kind, at);
        }
    }

    /// How far the survivor is from the place of an event, in submaps. A site
    /// with a map of its own has no way to any other place.
    fn way_from(&self, event: &TimedEvent) -> Option<[f64; 3]> {
        let here = self.active_zone();
        if here == event.zone && self.map.absolute_position(self.player).is_none() {
            let submaps = |to: u16, from: u16| f64::from(to / 12) - f64::from(from / 12);
            return Some([
                submaps(self.player.x, event.square.x),
                submaps(self.player.y, event.square.y),
                0.,
            ]);
        }
        let from = Submap::of(&event.zone, self.zone_map(&event.zone)?, event.square)?;
        let to = Submap::of(here, &self.map, self.player)?;
        from.into_iter()
            .zip(to)
            .find_map(|(from, to)| from?.offset(to?))
    }

    /// The free squares where such a robot can stand.
    fn robot_squares(&self, kind: &str) -> impl Iterator<Item = Point> + '_ {
        let robot = self.map.catalog().monster_definition(kind);
        self.squares()
            .filter(move |&p| robot.is_some_and(|def| self.has_room_for(def, p)))
    }

    pub(in crate::world) fn has_room_for(&self, def: &MonsterDefinition, p: Point) -> bool {
        self.map.standing_cost(p).is_some()
            && self.map.at(p).is_some_and(|c| def.allows_water_depth(c))
            && self.player != p
            && self.zombies.iter().all(|m| m.position != p)
            && self.npc_at(p).is_none()
            && self.vehicle_at(p).is_none()
    }

    /// A mod can remove the robot. Then nobody comes, as in BN.
    fn add_robot(&mut self, kind: &str, position: Point) -> bool {
        self.give_birth(
            &ROBOT_RESPONSE,
            Newborn {
                kind,
                maker: None,
                side: Side::Wild,
                position,
            },
        )
        .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Catalog, MapSpec, Point, TimedEventKind, Wave, World};
    use serde_json::json;

    /// BN sends no eyebot below ground, whatever the ceiling is made of, but
    /// the police robots do go down there. Run both on a floor of each kind.
    #[test]
    fn eyebots_stay_above_ground() {
        let robot =
            |id: &str| json!({"type":"MONSTER","id":id,"hp":20,"speed":0,"flags":["IMMOBILE"]});
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                robot("mon_eyebot"), robot("mon_copbot"), robot("mon_riotbot")
            ])
            .to_string(),
        )
        .unwrap();
        for (z, eyebots) in [(-1, 0), (0, 1), (1, 1)] {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_dirt"})).unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.map.set_elevation(z);
            w.enable_wave(Wave::CURRENT).unwrap();
            w.enable_lifecycle(7).unwrap();
            w.schedule_event(TimedEventKind::Wanted, 1800).unwrap();
            w.advance_time(180_000).unwrap();
            assert_eq!(w.monsters().len(), eyebots, "{z}");
            assert!(w.timed_events().is_empty());
            w.schedule_event(TimedEventKind::RobotAttack, 20).unwrap();
            w.advance_time(2000).unwrap();
            assert_eq!(w.monsters().len(), eyebots + 1, "{z}");
        }
    }
}
