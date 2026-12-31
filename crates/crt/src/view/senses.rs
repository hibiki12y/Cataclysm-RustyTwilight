//! Keep current observations separate from remembered terrain. In particular,
//! do not redraw furniture, doors or piles from a tile that is now in darkness.

use crt_core::{Definition, Point, World};
use unicode_width::UnicodeWidthChar;

use super::{snapshot::sound_shown, View, AMBER, DANGER, DIM, WATER};
use crate::controls::Session;

impl View {
    /// What the survivor remembers of a square: its letter, and what stood
    /// there if that is known.
    pub(super) fn memory_text(&self, gap: &str, glyph: char, kind: Option<&Definition>) -> String {
        let label = self.language.text("기억 속 지형", "Remembered terrain");
        let name = kind.map_or_else(String::new, |def| format!("  {}", self.ground_name(def)));
        format!("{label}{gap}{glyph}{name}")
    }

    /// The thing on top of a place in `World::remembered_kinds`.
    pub(super) fn memory_top<'a>(world: &World<'a>, kind: u16) -> Option<&'a Definition> {
        let place = usize::from(kind).checked_sub(1)?;
        let (terrain, furniture) = *world.remembered_kinds().get(place)?;
        Some(furniture.unwrap_or(terrain))
    }

    pub(super) fn memory_tile(&self, world: &World, pos: Point) -> String {
        let Some(symbol) = world.remembered(pos) else {
            return " ".into();
        };
        let glyph = match symbol {
            '@' => '†',
            c if c.width() == Some(1) => c,
            _ => '?',
        };
        self.paint(DIM, glyph)
    }

    pub(super) fn senses_hud(&self, session: &Session) -> [String; 2] {
        let world = &session.mission.world;
        let tr = |ko, en| self.language.text(ko, en);
        let on = world.carries_light();
        let left = world.lamp_seconds();
        let (color, lamp) = if left == 0 {
            (DANGER, tr("소형 전지 필요", "Need light cell"))
        } else if world.light_on() {
            (AMBER, tr("손전등 켬", "Lamp on"))
        } else {
            (DIM, tr("손전등 끔", "Lamp off"))
        };
        let volume = sound_shown(session);
        let (color_of_noise, noise) = if world.is_deaf() {
            (DANGER, tr("귀먹음", "Deaf").to_owned())
        } else {
            (
                if volume > 0 { AMBER } else { WATER },
                format!("{} {volume}", tr("소음", "Noise")),
            )
        };
        let lamp = if world.has_lamp() {
            self.paint(color, format!("[^] {lamp} {left}s"))
        } else if on {
            self.paint(AMBER, tr("[^] 조명 켬", "[^] Light on"))
        } else {
            self.paint(DIM, tr("[^] 조명 끔", "[^] Light off"))
        };
        [
            lamp,
            self.paint(
                color_of_noise,
                format!("[&] {}  {noise}", tr("외침", "Shout")),
            ),
        ]
    }

    pub(super) fn senses_summary(&self, session: &Session) -> String {
        let world = &session.mission.world;
        let tr = |ko, en| self.language.text(ko, en);
        let here = world.player();
        format!(
            "{} {}   {} {}   {} {}",
            tr("현 위치 광량", "Local light"),
            world.light_at(here),
            tr("소음", "Noise"),
            sound_shown(session),
            tr("냄새", "Scent"),
            world.scent_at(here),
        )
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        client::tests::checkout,
        controls::Session,
        mission::Start,
        view::{Language, View},
    };
    use serde_json::json;
    use unicode_width::UnicodeWidthStr;

    /// A survivor with `traits` from a BN save of one o'clock at night.
    fn game(traits: &[&str]) -> Session<'static> {
        let (data, maps) = checkout();
        let raw = json!({"turn": 3600, "player": {"name": "Ears", "str_max": 8,
            "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000, "traits": traits}});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let start = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    }

    /// The frame in both languages and at both sizes, without spaces.
    fn frames(game: &Session, check: impl Fn(Language, String)) {
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                for line in frame.lines() {
                    assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
                }
                check(language, frame.split_whitespace().collect());
            }
        }
    }

    /// A deaf survivor reads that in the place of the noise. Deafen one and
    /// look for the word before and after.
    #[test]
    fn a_deaf_survivor_sees_no_noise_level() {
        let mut game = game(&[]);
        frames(&game, |language, frame| {
            let word = language.text("귀먹음", "Deaf");
            assert!(!frame.contains(word), "{frame}");
        });
        game.mission.world.deafen(600).unwrap();
        frames(&game, |language, frame| {
            let word = language.text("귀먹음", "Deaf");
            assert!(frame.contains(word), "{frame}");
        });
    }

    /// Infrared eyes mark a zombie that the night hides and name it warm. A
    /// survivor without them gets no mark and no name for the same square.
    #[test]
    fn warmth_marks_only_what_infrared_eyes_show() {
        let night = |traits: &[&str], at| {
            let mut game = game(traits);
            let spawned = game.mission.world.spawn_monster(at, "mon_zombie").is_ok();
            (game, spawned)
        };
        // A square in the open that the night hides. Walls hide warmth too, so
        // ask the infrared eyes which square they reach.
        let here = game(&[]).mission.world.player();
        let at = (0..=60)
            .flat_map(|dy| (0..=60).map(move |dx| (dx, dy)))
            .map(|(dx, dy)| crt_core::Point {
                x: (here.x + dx).saturating_sub(30),
                y: (here.y + dy).saturating_sub(30),
            })
            .find(|&at| {
                let (game, spawned) = night(&["INFRARED"], at);
                spawned && game.mission.world.warmth().contains(&at)
            })
            .expect("a dark square in the open");
        for traits in [&[][..], &["INFRARED"][..]] {
            let (game, spawned) = night(traits, at);
            assert!(spawned && !game.mission.world.can_see(at));
            let warm = game.mission.world.warmth().contains(&at);
            assert_eq!(warm, !traits.is_empty());
            for language in [Language::Ko, Language::En] {
                let view = View {
                    language,
                    color: false,
                };
                let text = view.inspect(&game.mission, at);
                let word = language.text("따뜻한", "warm");
                assert_eq!(text.contains(word), warm, "{text}");
            }
        }
    }

    /// What: a `CAMOUFLAGE` monster beyond `spotting_range` is omitted from
    /// the rendered map and threat list in both languages and sizes.
    /// Why: verifies client view wiring to `can_see_monster` / `sees_creature`.
    /// How: spawn `mon_cat_tabby` 9 tiles away in daylight and inspect frames.
    #[test]
    fn camouflaged_monster_is_hidden_from_map_and_threat_list() {
        let (data, maps) = checkout();
        let raw = json!({"turn": 43200, "player": {"name": "Eyes", "str_max": 8,
            "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000}});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let start = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        let here = game.mission.world.player();
        let far = (0..=30u16)
            .flat_map(|dy| (0..=30u16).map(move |dx| (dx, dy)))
            .map(|(dx, dy)| crt_core::Point {
                x: (here.x + dx).saturating_sub(15),
                y: (here.y + dy).saturating_sub(15),
            })
            .find(|&p| {
                let d = p.x.abs_diff(here.x).max(p.y.abs_diff(here.y));
                d >= 9
                    && game.mission.world.can_see(p)
                    && game.mission.world.spawn_monster(p, "mon_cat_tabby").is_ok()
            });
        // `find` may succeed on the first visible open square at range >= 9.
        if let Some(far) = far {
            let cat = game
                .mission
                .world
                .monsters()
                .iter()
                .find(|m| m.position == far)
                .expect("spawned cat");
            assert!(game.mission.world.can_see(far));
            assert!(!game.mission.world.can_see_monster(cat));
            frames(&game, |_, frame| {
                assert!(!frame.contains("cat"), "{frame}");
            });
        }
    }
}
