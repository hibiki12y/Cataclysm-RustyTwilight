//! Lessons from fighting as a game sees them: through actions and saves.
use crt_core::{
    character::CharacterProfile, Action, Calendar, Catalog, Direction::East, MapSpec, Outcome,
    Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const AT: Point = Point { x: 2, y: 1 };
const FOE: Point = Point { x: 3, y: 1 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

struct Game {
    wave: Wave,
    monster: Option<&'static str>,
    wall: Option<&'static str>,
    melee: u8,
    extra: usize,
    seed: u64,
}

impl Default for Game {
    fn default() -> Self {
        Self {
            wave: Wave::CURRENT,
            monster: Some("mon_zombie"),
            wall: None,
            melee: 0,
            extra: 0,
            seed: 1,
        }
    }
}

impl Game {
    fn build(&self) -> World<'static> {
        let mut rows = [".......", ".......", "......."].map(str::to_owned);
        if self.wall.is_some() {
            rows[1] = "...#...".into();
        }
        let furniture = self.wall.filter(|w| w.starts_with("f_"));
        let terrain = self.wall.filter(|w| !w.starts_with("f_"));
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows, "fill_ter": "t_floor",
            "terrain": {"#": terrain.unwrap_or("t_floor")},
            "furniture": furniture.map_or(json!({}), |f| json!({"#": f})),
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), AT).unwrap();
        w.enable_wave(self.wave).unwrap();
        let survivor = Survivor {
            melee: self.melee,
            ..Survivor::new(data())
        };
        w.set_survivor(survivor).unwrap();
        w.enable_injuries().unwrap();
        w.seed_combat(self.seed);
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        let calendar = Calendar::new(0, 12, 14).unwrap();
        w.enable_senses(calendar).unwrap();
        w.enable_settlement(calendar).unwrap();
        let bat = data().item_kind("bat").unwrap();
        let id = w.give_starting_item(bat).unwrap();
        w.wield_starting_item(id).unwrap();
        if let Some(monster) = self.monster {
            w.spawn_monster(FOE, monster).unwrap();
        }
        let mut profile = CharacterProfile::valley(survivor, 0);
        for i in 0..self.extra {
            profile.skills.insert(format!("skill_{i:04}"), 0);
        }
        w.enable_training(&profile).unwrap();
        w
    }

    fn old() -> Self {
        Self {
            wave: Wave::of_release("0.209.0").unwrap(),
            ..Self::default()
        }
    }
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(game: &Game, w: &World<'_>) -> World<'static> {
    let mut copy = game.build();
    let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    copy.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&copy), state(w));
    copy
}

fn experience(w: &World<'_>, skill: &str) -> u32 {
    let training = w.training().unwrap();
    training.practice.get(skill).copied().unwrap_or(0)
}

/// Strike and be struck, save in the middle, and play the same actions in the
/// restored game. The lessons must continue with the same numbers and bytes.
#[test]
fn lessons_resume_after_a_save() {
    let game = Game::default();
    let mut w = game.build();
    for _ in 0..2 {
        assert_ne!(w.apply(Action::Step(East)), Outcome::Blocked);
    }
    assert!(experience(&w, "bashing") > 0);
    let mut copy = resume(&game, &w);
    for _ in 0..3 {
        assert_eq!(w.apply(Action::Step(East)), copy.apply(Action::Step(East)));
        assert_eq!(state(&w), state(&copy));
    }
    assert!(experience(&w, "dodge") > 0);
}

/// A campaign of 0.209.0 keeps the flat melee award of 4, 12 or 20 and learns
/// no weapon skill or dodge, also after a save.
#[test]
fn an_earlier_campaign_keeps_its_melee_award() {
    let game = Game::old();
    let mut w = game.build();
    let outcome = w.apply(Action::Step(East));
    let wanted = if outcome == Outcome::Missed { 4 } else { 12 };
    assert_eq!(experience(&w, "melee"), wanted);
    let mut copy = resume(&game, &w);
    for _ in 0..4 {
        assert_eq!(w.apply(Action::Step(East)), copy.apply(Action::Step(East)));
    }
    assert_eq!(state(&w), state(&copy));
    let training = w.training().unwrap();
    assert!(training.practice.keys().all(|skill| skill == "melee"));
    assert!(training.skill_gains().is_empty());
}

/// A survivor with 4,096 skills cannot take another one, or the save would no
/// longer load. The known melee skill still rises and the save reads back.
#[test]
fn a_full_skill_list_stays_loadable() {
    let game = Game {
        extra: 4095,
        ..Game::default()
    };
    let mut w = game.build();
    assert_eq!(w.training().unwrap().skills.len(), 4096);
    for _ in 0..6 {
        w.apply(Action::Step(East));
    }
    let training = w.training().unwrap();
    assert_eq!(training.skills.len(), 4096);
    assert!(experience(&w, "melee") > 0);
    assert!(!training.skills.contains_key("bashing"));
    assert!(!training.skills.contains_key("dodge"));
    resume(&game, &w);
}

/// A blow at a wall that holds, a window that breaks or a chair teaches melee by
/// rng(0,1) * rng(0,1), but only to a survivor without the skill and only in
/// a campaign with the rule.
#[test]
fn a_blow_at_terrain_teaches_the_untrained() {
    for wall in ["t_wall", "t_window", "f_chair"] {
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..64 {
            let game = Game {
                monster: None,
                wall: Some(wall),
                seed,
                ..Game::default()
            };
            let mut w = game.build();
            // The training stream is seeded with the combat seed.
            w.bash_at(FOE).unwrap();
            seen.insert(experience(&w, "melee"));
            assert!(w
                .training()
                .unwrap()
                .practice
                .keys()
                .all(|skill| skill == "melee"));
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), [0, 1], "{wall}");
    }
    for game in [
        Game {
            melee: 1,
            ..Game::default()
        },
        Game::old(),
    ] {
        for seed in 0..32 {
            let mut w = Game {
                monster: None,
                wall: Some("t_window"),
                seed,
                wave: game.wave,
                melee: game.melee,
                ..Game::default()
            }
            .build();
            w.bash_at(FOE).unwrap();
            assert_eq!(experience(&w, "melee"), 0);
        }
    }
}

/// BN prices a blow at terrain before its lesson. A level that the lesson
/// gives makes the next blow cheaper, not the same one. Melee 0 with 99
/// exercise needs 1 more, which rng(0,1) * rng(0,1) sometimes gives.
#[test]
fn a_blow_at_terrain_is_priced_before_its_lesson() {
    let mut rose = 0;
    for seed in 0..64 {
        let game = Game {
            monster: None,
            wall: Some("t_wall"),
            seed,
            ..Game::default()
        };
        let mut untouched = game.build();
        let mut w = game.build();
        assert_eq!(w.practice("melee", 99, 10), 99);
        untouched.bash_at(FOE).unwrap();
        w.bash_at(FOE).unwrap();
        if w.training().unwrap().skills["melee"] == 1 {
            rose += 1;
            assert_eq!(w.elapsed_moves(), untouched.elapsed_moves(), "{seed}");
        }
    }
    assert!(rose > 0);
}

/// A snapshot that is restored in memory keeps no news, like one that went
/// through a save.
#[test]
fn a_restored_game_tells_no_old_level() {
    let game = Game::default();
    let mut w = game.build();
    assert!(w.practice("melee", 1000, 10) > 0);
    assert_eq!(w.training().unwrap().skill_gains().len(), 1);
    let snapshot = w.snapshot().unwrap();
    let mut copy = game.build();
    copy.restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert!(copy.training().unwrap().skill_gains().is_empty());
}

/// A level that an action gives is told once: the next action and a restored
/// game have nothing to tell.
#[test]
fn a_gained_level_is_told_for_one_action() {
    let game = Game {
        monster: None,
        ..Game::default()
    };
    let mut w = game.build();
    assert!(w.practice("melee", 1000, 10) > 0);
    let gains = w.training().unwrap().skill_gains();
    assert_eq!(
        (gains[0].skill.as_str(), gains[0].level, gains[0].trivial),
        ("melee", 1, false)
    );
    let copy = resume(&game, &w);
    assert!(copy.training().unwrap().skill_gains().is_empty());
    w.apply(Action::Wait);
    assert!(w.training().unwrap().skill_gains().is_empty());
}
