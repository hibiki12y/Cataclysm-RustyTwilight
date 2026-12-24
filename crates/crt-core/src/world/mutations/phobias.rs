//! Pure-Rust port of `data/json/lua/traits/lua_traits.lua` (`L04:traits`):
//! `NYCTOPHOBIA`, `CLAUSTROPHOBIA`, `AGORAPHOBIA`, and `CLUTTER_INTOLERANT`.
//! Runs even when built without the `lua` feature.

use super::World;
use crate::character::{MoraleGain, MoraleSubject};
use crate::world::gates;
use crate::Point;
use serde::{Deserialize, Serialize};

pub const CLUTTER_RADIUS: i16 = 8;
pub const CLUTTER_THRESHOLD: usize = 12;
pub const CLUTTER_STEP: usize = 5;
pub const MAX_PENALTY: i32 = 30;
pub const PHOBIA_PENALTY: i32 = 15;
pub const PHOBIA_MINUTES: i32 = 20;
/// Matches BN `gapi.light_ambient_lit() - 3.0` on CRT's light scale.
pub const NYCTOPHOBIA_DARK_LEVEL: u8 = 7;

pub const MORALE_INDOOR_MISERY: &str = "morale_indoor_misery";
pub const MORALE_OUTDOOR_MISERY: &str = "morale_outdoor_misery";
pub const MORALE_CLUTTER_INTOLERANT: &str = "morale_clutter_intolerant";

/// Saved phase flags and last evaluation second for phobia/clutter traits.
/// Omitted from serialized saves when all fields are default.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct PhobiaState {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) in_darkness: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) seen_clutter: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub(super) last_tick_second: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl PhobiaState {
    pub(super) fn is_empty(&self) -> bool {
        !self.in_darkness && !self.seen_clutter && self.last_tick_second == 0
    }
}

/// Pure penalty curve from `lua_traits.lua::clutter_penalty`.
pub fn clutter_penalty(count: usize) -> i32 {
    if count <= CLUTTER_THRESHOLD {
        return 0;
    }
    let extra = count - CLUTTER_THRESHOLD;
    let steps = extra.div_ceil(CLUTTER_STEP);
    ((steps as i32) * 2).min(MAX_PENALTY)
}

impl World<'_> {
    fn phobia_traits_enabled(&self) -> bool {
        self.in_wave(gates::LUA_CORE_TRAITS)
    }

    fn is_outside_tile(&self, p: Point) -> bool {
        self.map.outdoors(p)
    }

    fn is_floor_clutter_tile(&self, p: Point) -> bool {
        let Some(cell) = self.map.at(p) else {
            return false;
        };
        !cell.furniture.is_some_and(|f| {
            f.flags.contains("CONTAINER")
                || f.flags.contains("SEALED")
                || f.flags.contains("PLACE_ITEM")
        })
    }

    /// Count loose top-level ground items visible within `CLUTTER_RADIUS` on
    /// non-storage floor tiles.
    pub fn count_clutter(&self, center: Point) -> usize {
        let mut total = 0;
        for dy in -CLUTTER_RADIUS..=CLUTTER_RADIUS {
            for dx in -CLUTTER_RADIUS..=CLUTTER_RADIUS {
                let (Some(x), Some(y)) = (
                    center.x.checked_add_signed(dx),
                    center.y.checked_add_signed(dy),
                ) else {
                    continue;
                };
                let p = Point { x, y };
                if !self.can_see(p) || !self.is_floor_clutter_tile(p) {
                    continue;
                }
                total += self.instances().filter(|it| it.position == Some(p)).count();
            }
        }
        total
    }

    /// Whether `p` is dark enough to trigger `NYCTOPHOBIA`.
    pub fn nyctophobia_dark(&self, p: Point) -> bool {
        self.light_at(p) < NYCTOPHOBIA_DARK_LEVEL
    }

    /// Whether `NYCTOPHOBIA` blocks walking into `dest`. Running always passes.
    pub fn nyctophobia_blocks_move(&self, dest: Point, running: bool) -> bool {
        self.phobia_traits_enabled()
            && self.has_mutation("NYCTOPHOBIA")
            && !running
            && self.nyctophobia_dark(dest)
    }

    fn set_phobia_morale(&mut self, kind: &str, penalty: i32) {
        self.remove_morale(kind);
        if penalty <= 0 || self.elapsed_moves == 0 {
            return;
        }
        let mag = penalty.min(MAX_PENALTY);
        let gain = MoraleGain {
            kind,
            subject: MoraleSubject::None,
            bonus: -mag,
            max: -mag,
            lasts: PHOBIA_MINUTES,
            fades: PHOBIA_MINUTES,
            capped: true,
        };
        let _ = self.add_morale(&gain);
    }

    /// Evaluate `CLAUSTROPHOBIA`, `AGORAPHOBIA`, `CLUTTER_INTOLERANT`, and
    /// `NYCTOPHOBIA` at `second`. Clears misery morale when conditions end.
    pub fn tick_phobias(&mut self, second: u64) {
        if !self.phobia_traits_enabled() || self.hp == 0 {
            return;
        }
        let has_claustro = self.has_mutation("CLAUSTROPHOBIA");
        let has_agora = self.has_mutation("AGORAPHOBIA");
        let has_clutter = self.has_mutation("CLUTTER_INTOLERANT");
        let has_nycto = self.has_mutation("NYCTOPHOBIA");
        let had_state = self
            .mutations
            .as_ref()
            .is_some_and(|m| !m.phobias.is_empty());
        if !(has_claustro || has_agora || has_clutter || has_nycto || had_state) {
            return;
        }
        let pos = self.player;
        let is_outside = self.is_outside_tile(pos);
        let dark_here = has_nycto && self.nyctophobia_dark(pos);

        if has_claustro && !is_outside {
            self.set_phobia_morale(MORALE_INDOOR_MISERY, PHOBIA_PENALTY);
        } else {
            self.remove_morale(MORALE_INDOOR_MISERY);
        }

        if has_agora && is_outside {
            self.set_phobia_morale(MORALE_OUTDOOR_MISERY, PHOBIA_PENALTY);
        } else {
            self.remove_morale(MORALE_OUTDOOR_MISERY);
        }

        let clutter_pen = if has_clutter {
            clutter_penalty(self.count_clutter(pos))
        } else {
            0
        };
        if clutter_pen > 0 {
            self.set_phobia_morale(MORALE_CLUTTER_INTOLERANT, clutter_pen);
        } else {
            self.remove_morale(MORALE_CLUTTER_INTOLERANT);
        }

        if let Some(m) = &mut self.mutations {
            m.phobias.in_darkness = dark_here;
            m.phobias.seen_clutter = clutter_pen > 0;
            m.phobias.last_tick_second = second;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn catalog() -> Catalog {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"roof":"t_flat_roof","flags":["TRANSPARENT","INDOORS"]},
            {"type":"terrain","id":"t_flat_roof","name":"roof","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_grass","name":"grass","symbol":",","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"furniture","id":"f_crate","name":"crate","symbol":"#","move_cost_mod":0,"flags":["CONTAINER","TRANSPARENT"]},
            {"type":"morale_type","id":"morale_indoor_misery","text":"Hates indoors"},
            {"type":"morale_type","id":"morale_outdoor_misery","text":"Hates outdoors"},
            {"type":"morale_type","id":"morale_clutter_intolerant","text":"Too much clutter"},
            {"type":"mutation","id":"CLAUSTROPHOBIA","name":"Claustrophobia","points":-2,"description":"x","valid":true},
            {"type":"mutation","id":"AGORAPHOBIA","name":"Agoraphobia","points":-2,"description":"x","valid":true},
            {"type":"mutation","id":"CLUTTER_INTOLERANT","name":"Clutter Intolerant","points":-1,"description":"x","valid":true},
            {"type":"mutation","id":"NYCTOPHOBIA","name":"Nyctophobia","points":-2,"description":"x","valid":true},
            {"type":"GENERIC","id":"rag","name":"rag","symbol":",","weight":"50 g","volume":"100 ml"},
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    }

    fn world<'a>(data: &'a Catalog, wave: Wave, traits: &[&str]) -> World<'a> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [
                ".....,,,,,",
                ".....,,,,,",
                ".....,,,,,",
                ".....,,,,,",
                ".....,,,,,",
            ],
            "fill_ter": "t_grass",
            "terrain": { ".": "t_floor", ",": "t_grass" },
            "furniture": { "c": "f_crate" },
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), at(1, 1)).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        let profile = crate::character::CharacterProfile::valley(Survivor::new(data), 0);
        w.enable_training(&profile).unwrap();
        w.enable_mutations(traits).unwrap();
        w
    }

    /// Checks the pure clutter penalty step curve matches `lua_traits.lua`.
    #[test]
    fn clutter_penalty_curve_matches_bn() {
        assert_eq!(clutter_penalty(0), 0);
        assert_eq!(clutter_penalty(12), 0);
        assert_eq!(clutter_penalty(13), 2);
        assert_eq!(clutter_penalty(17), 2);
        assert_eq!(clutter_penalty(18), 4);
        assert_eq!(clutter_penalty(500), 30);
    }

    /// Checks that `CLAUSTROPHOBIA` and `AGORAPHOBIA` apply `-15` morale in
    /// their trigger environment and clear it immediately when leaving.
    #[test]
    fn claustro_and_agoraphobia_toggle_with_environment() {
        let data = catalog();
        let mut w = world(&data, Wave::CURRENT, &["CLAUSTROPHOBIA", "AGORAPHOBIA"]);
        w.apply(Action::Wait);

        // Starts indoors at (1, 1).
        w.tick_phobias(1);
        let sources = w.training().unwrap().morale_sources();
        assert!(sources
            .iter()
            .any(|s| s.kind == MORALE_INDOOR_MISERY && s.points == -15));
        assert!(!sources.iter().any(|s| s.kind == MORALE_OUTDOOR_MISERY));

        // Move outdoors to (6, 1).
        w.player = at(6, 1);
        w.tick_phobias(2);
        let sources = w.training().unwrap().morale_sources();
        assert!(!sources.iter().any(|s| s.kind == MORALE_INDOOR_MISERY));
        assert!(sources
            .iter()
            .any(|s| s.kind == MORALE_OUTDOOR_MISERY && s.points == -15));
    }

    /// Checks that `CLUTTER_INTOLERANT` penalizes loose visible items above 12
    /// and clears the penalty when clutter drops back to 12 or below.
    #[test]
    fn clutter_intolerant_tracks_loose_items_and_clears() {
        let data = catalog();
        let mut w = world(&data, Wave::CURRENT, &["CLUTTER_INTOLERANT"]);
        w.apply(Action::Wait);
        for i in 0..13 {
            let p = at(2 + (i % 4), 1 + (i / 4));
            w.place_single_by_id(p, "rag").unwrap();
        }
        w.tick_phobias(1);
        assert!(w
            .training()
            .unwrap()
            .morale_sources()
            .iter()
            .any(|s| s.kind == MORALE_CLUTTER_INTOLERANT && s.points == -2));

        // Dismiss one rag -> 12 left -> penalty clears.
        let one = w.instances().next().unwrap().id;
        w.dismiss_item(one);
        w.tick_phobias(2);
        assert!(!w
            .training()
            .unwrap()
            .morale_sources()
            .iter()
            .any(|s| s.kind == MORALE_CLUTTER_INTOLERANT));
    }

    /// Checks that `PhobiaState` is omitted when default and survives a
    /// snapshot round-trip when non-default.
    #[test]
    fn phobia_state_omits_when_empty_and_roundtrips() {
        let data = catalog();
        let w = world(&data, Wave::CURRENT, &[]);
        let json = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(json["mutations"].get("phobias").is_none());

        let mut w2 = world(&data, Wave::CURRENT, &["CLAUSTROPHOBIA"]);
        w2.apply(Action::Wait);
        w2.tick_phobias(1);
        let saved = w2.snapshot().unwrap();
        let mut restored = world(&data, Wave::CURRENT, &["CLAUSTROPHOBIA"]);
        restored
            .restore_snapshot(&saved, |_| Err(anyhow::anyhow!("no other zone")))
            .unwrap();
        assert_eq!(
            restored
                .mutations
                .as_ref()
                .unwrap()
                .phobias
                .last_tick_second,
            1
        );

        // Tampered future last_tick_second is rejected on restore.
        let mut tampered_val = serde_json::to_value(&saved).unwrap();
        tampered_val["mutations"]["phobias"]["last_tick_second"] = json!(u64::MAX);
        let tampered: crate::WorldSnapshot = serde_json::from_value(tampered_val).unwrap();
        let mut bad = world(&data, Wave::CURRENT, &["CLAUSTROPHOBIA"]);
        assert!(bad
            .restore_snapshot(&tampered, |_| Err(anyhow::anyhow!("no other zone")))
            .is_err());

        // Pre-wave snapshot rejects non-empty phobias.
        let earlier = Wave::of_release("0.209.0").unwrap();
        let mut old_val = serde_json::to_value(&saved).unwrap();
        old_val["wave"] = serde_json::to_value(earlier).unwrap();
        let old_snap: crate::WorldSnapshot = serde_json::from_value(old_val).unwrap();
        let mut old_world = world(&data, earlier, &["CLAUSTROPHOBIA"]);
        assert!(old_world
            .restore_snapshot(&old_snap, |_| Err(anyhow::anyhow!("no other zone")))
            .is_err());
    }

    /// Checks that `Action::Wait` triggers `tick_phobias` automatically through
    /// `advance_needs`.
    #[test]
    fn advance_time_ticks_phobias_automatically() {
        let data = catalog();
        let mut w = world(&data, Wave::CURRENT, &["CLAUSTROPHOBIA"]);
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.apply(Action::Wait);
        assert!(w
            .training()
            .unwrap()
            .morale_sources()
            .iter()
            .any(|s| s.kind == MORALE_INDOOR_MISERY && s.points == -15));
        assert_eq!(w.mutations.as_ref().unwrap().phobias.last_tick_second, 1);
    }

    /// Checks that `NYCTOPHOBIA` blocks walking (`Action::Step`) into a dark
    /// tile and allows moving there when running.
    #[test]
    fn nyctophobia_blocks_walk_and_allows_run() {
        let data = catalog();
        let mut w = world(&data, Wave::CURRENT, &["NYCTOPHOBIA"]);
        w.enable_senses(crate::Calendar::new(0, 0, 14).unwrap())
            .unwrap();
        // Midnight (hour 0) has light level < NYCTOPHOBIA_DARK_LEVEL.
        assert!(w.nyctophobia_dark(at(2, 1)));
        assert_eq!(
            w.apply(Action::Step(crate::Direction::East)),
            crate::Outcome::Blocked
        );
        assert_eq!(w.player, at(1, 1));
        w.running = true;
        assert_eq!(
            w.apply(Action::Step(crate::Direction::East)),
            crate::Outcome::Moved
        );
        assert_eq!(w.player, at(2, 1));
    }

    /// Checks that phobias are disabled on waves before `gates::LUA_CORE_TRAITS`.
    #[test]
    fn phobias_are_gated_on_wave() {
        let data = catalog();
        let earlier = Wave::of_release("0.209.0").unwrap();
        let mut w = world(&data, earlier, &["CLAUSTROPHOBIA"]);
        w.tick_phobias(1);
        assert!(w.training().unwrap().morale_sources().is_empty());
    }
}
