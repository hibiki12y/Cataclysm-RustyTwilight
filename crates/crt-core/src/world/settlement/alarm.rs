//! Doors, glass and cases with an alarm, BN's `ALARMED` flag. A blow or a shot
//! on such a square sets off the alarm and calls the police, unless they are
//! on their way already (`map::bash_ter_furn` and `map::shoot`).

use super::World;
use crate::{
    world::{gates, items::has_flag, statistics::Happening},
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
            self.happened(Happening::TriggersAlarm);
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
            if self.noise_volume_from(p, self.player, VOLUME, self.elapsed_moves) > 0 {
                self.note_alarm();
            }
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
                {"type":"terrain","id":"t_glass","copy-from":"t_dirt","flags":["TRANSPARENT","ALARMED"],
                 "bash":{"str_min":1,"str_max":10,"ter_set":"t_dirt","sound":"smash","sound_fail":"thud"}},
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

    /// What: an alarm beyond hearing range does not notify the survivor, though
    /// it still emits noise at its origin. Why: BN plays a distance-attenuated
    /// sound rather than flashing a global alert. How: bash a tile 105 squares
    /// away and check `sound_at(player) == 0` and `!alarm_sounded_since(0)`.
    #[test]
    fn far_alarm_outside_hearing_range_stays_silent_to_survivor() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_glass","copy-from":"t_dirt","flags":["TRANSPARENT","ALARMED"],
                 "bash":{"str_min":1,"str_max":10,"ter_set":"t_dirt","sound":"smash","sound_fail":"thud"}},
            ])
            .to_string(),
        )
        .unwrap();
        let mut row = String::from("g");
        row.extend(std::iter::repeat('.').take(109));
        let spec: MapSpec = serde_json::from_value(
            json!({"rows":[row],"fill_ter":"t_dirt","terrain":{"g":"t_glass"}}),
        )
        .unwrap();
        let map = spec.build(&data).unwrap();
        let player = Point { x: 105, y: 0 };
        let mut w = World::new(map, player).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        let noon = Calendar::new(0, 12, 14).unwrap();
        w.enable_settlement(noon).unwrap();
        w.enable_lifecycle(5).unwrap();
        w.enable_senses(noon).unwrap();
        // Unrelated loud noise right at the survivor must not make the distant
        // alarm appear audible.
        w.noise(player, 90, w.elapsed_moves);
        assert!(w.sound_at(player) > 0);
        w.bash_with_force(Point { x: 0, y: 0 }, 100).unwrap();
        assert!(w.sound_at(Point { x: 0, y: 0 }) > 0);
        assert_eq!(
            w.noise_volume_from(Point { x: 0, y: 0 }, player, super::VOLUME, w.elapsed_moves),
            0
        );
        assert!(!w.alarm_sounded_since(0));
        assert!(!w.event_queued(TimedEventKind::Wanted));
    }

    /// What: a collapse that destroys an alarmed tile triggers the alarm and
    /// counts `triggers_alarm` when the survivor is within 3 squares. Why: BN
    /// `collapse_at` calls `destroy` -> `bash_ter_furn`. How: remove support
    /// beside a collapsible alarmed wall and call `lose_support`.
    #[test]
    fn collapse_destroying_alarmed_tile_sounds_alarm() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_alarm_wall","name":"alarm wall","move_cost":0,"symbol":"#",
                 "flags":["WALL","SUPPORTS_ROOF","COLLAPSES","ALARMED"],
                 "bash":{"str_min":10,"str_max":20,"ter_set":"t_dirt","sound":"crash","sound_fail":"thud"}},
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["...", ".a.", "..."],
            "fill_ter": "t_dirt",
            "terrain": {"a": "t_alarm_wall"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        let noon = Calendar::new(0, 12, 14).unwrap();
        w.enable_settlement(noon).unwrap();
        w.enable_lifecycle(5).unwrap();
        w.enable_senses(noon).unwrap();
        let mut collapsed = false;
        for seed in 0..50 {
            let mut try_w = w.clone();
            let mut rolls = crate::random::Random(seed);
            try_w.lose_support(Point { x: 0, y: 1 }, &mut rolls);
            if try_w.map.at(Point { x: 1, y: 1 }).unwrap().terrain.id == "t_dirt" {
                assert!(try_w.alarm_sounded_since(0));
                assert!(try_w.event_queued(TimedEventKind::Wanted));
                collapsed = true;
                break;
            }
        }
        assert!(collapsed);
    }

    /// What: a nearby alarm still notifies the survivor under moderate weather
    /// sound attenuation (e.g. rain), while attenuation exceeding `VOLUME`
    /// muffles it. Why: `record_noise` subtracts `weather.sound_attenuation`
    /// before storing the sound volume. How: set `sound_attenuation = 8` (then
    /// `95`) on a nearby alarmed tile and check `alarm_sounded_since(0)`.
    #[test]
    fn nearby_alarm_survives_weather_attenuation() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_glass","copy-from":"t_dirt","flags":["TRANSPARENT","ALARMED"],
                 "bash":{"str_min":1,"str_max":10,"ter_set":"t_dirt","sound":"smash","sound_fail":"thud"}},
            ])
            .to_string(),
        )
        .unwrap();
        let make = |attenuation: u8| {
            let spec: MapSpec = serde_json::from_value(
                json!({"rows":["g.."],"fill_ter":"t_dirt","terrain":{"g":"t_glass"}}),
            )
            .unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            let noon = Calendar::new(0, 12, 14).unwrap();
            w.enable_settlement(noon).unwrap();
            w.enable_lifecycle(5).unwrap();
            w.enable_senses(noon).unwrap();
            w.enable_environment(noon, 1).unwrap();
            w.environment
                .as_mut()
                .unwrap()
                .current
                .as_mut()
                .unwrap()
                .sound_attenuation = attenuation;
            w
        };
        let mut rainy = make(8);
        rainy.bash_with_force(Point { x: 0, y: 0 }, 100).unwrap();
        assert!(rainy.alarm_sounded_since(0));
        assert!(rainy.event_queued(TimedEventKind::Wanted));

        let mut storm = make(95);
        storm.bash_with_force(Point { x: 0, y: 0 }, 100).unwrap();
        assert!(!storm.alarm_sounded_since(0));
        assert!(storm.event_queued(TimedEventKind::Wanted));
    }
}
