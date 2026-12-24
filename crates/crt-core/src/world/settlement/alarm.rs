//! Doors, glass and cases with an alarm, BN's `ALARMED` flag. A blow or a shot
//! on such a square sets off the alarm and calls the police, unless they are
//! on their way already (`map::bash_ter_furn` and `map::shoot`).

use super::World;
use crate::{
    world::{gates, items::has_flag},
    Point, TimedEventKind,
};

/// BN's volume of the alarm.
const VOLUME: u8 = 90;

/// A blow reports the survivor only if they are this close to the square.
const BLAME: u16 = 3;

/// BN lets the police search for 30 minutes.
const SEARCH_SECONDS: u32 = 30 * 60;

impl World<'_> {
    /// A blow of anyone lands on the square.
    pub(in crate::world) fn alarm_bashed(&mut self, p: Point) {
        if self.ring_alarm(p) && self.distance_to(self.player, p) <= BLAME {
            self.call_police(p);
        }
    }

    /// A shot touches the square. BN blames the survivor from any distance.
    pub(in crate::world) fn alarm_shot(&mut self, p: Point) {
        if self.ring_alarm(p) {
            self.call_police(p);
        }
    }

    /// True if the alarm of the square went off. It stays silent while the
    /// police are on their way.
    fn ring_alarm(&mut self, p: Point) -> bool {
        let rings = self.in_wave(gates::W_ALARM)
            && !self.event_queued(TimedEventKind::Wanted)
            && self.map.at(p).is_some_and(|c| has_flag(c, "ALARMED"));
        if rings {
            self.noise(p, VOLUME, self.elapsed_moves);
            self.note_alarm();
        }
        rings
    }

    fn call_police(&mut self, p: Point) {
        // A world that cannot play the police only hears the alarm.
        if self
            .schedule_event(TimedEventKind::Wanted, SEARCH_SECONDS)
            .is_ok()
        {
            self.place_last_event(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Calendar, Catalog, MapSpec, Point, Survivor, TimedEventKind, Wave, World};
    use serde_json::json;

    /// What: a blow of someone else, four squares away, is heard all over but
    /// does not blame the survivor; three squares away it does. Why: monsters
    /// follow this noise, and BN tests `rl_dist <= 3` before the police event.
    /// How: ring the alarm without any other noise and read the sound field.
    #[test]
    fn a_far_blow_is_loud_but_calls_no_police() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_glass","copy-from":"t_dirt","flags":["TRANSPARENT","ALARMED"]},
            ])
            .to_string(),
        )
        .unwrap();
        for (x, called) in [(4, false), (3, true)] {
            let spec: MapSpec = serde_json::from_value(
                json!({"rows":["g.........."],"fill_ter":"t_dirt","terrain":{"g":"t_glass"}}),
            )
            .unwrap();
            let map = spec.build(&data).unwrap();
            let mut w = World::new(map, Point { x, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            let noon = Calendar::new(0, 12, 14).unwrap();
            w.enable_settlement(noon).unwrap();
            w.enable_lifecycle(5).unwrap();
            w.enable_senses(noon).unwrap();
            let far = Point { x: 10, y: 0 };
            assert_eq!(w.sound_at(far), 0);
            w.alarm_bashed(Point { x: 0, y: 0 });
            assert!(w.sound_at(far) > 0);
            assert_eq!(w.event_queued(TimedEventKind::Wanted), called, "{x}");
        }
    }
}
