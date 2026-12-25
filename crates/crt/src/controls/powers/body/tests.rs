use crt_core::{MapSpec, Point, Survivor, Wave, World};
use unicode_width::UnicodeWidthStr;

use crate::{
    client::tests::checkout,
    controls::Session,
    mission::{CampaignRules, Mission, Start},
    view::{Language, View},
};

const HERE: Point = Point { x: 4, y: 4 };

/// A campaign mission in a small yard, with the two body powers and a zombie
/// three squares to the east.
fn yard() -> Mission<'static> {
    yard_with(&["BARBS", "SLIMESPAWNER"], "mon_zombie", 7)
}

/// The same yard with other mutations and an enemy at `east`.
fn yard_with(traits: &[&str], enemy: &str, east: u16) -> Mission<'static> {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut mission = start.build(data, Some(maps)).unwrap();
    let rows = vec!["........."; 9];
    let spec: MapSpec =
        serde_json::from_value(serde_json::json!({"rows": rows, "fill_ter": "t_floor"})).unwrap();
    let mut world = World::new(spec.build(data).unwrap(), HERE).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_needs().unwrap();
    world.enable_combat().unwrap();
    world.enable_lifecycle(3).unwrap();
    world.enable_mutations(traits).unwrap();
    world.enable_bionics(&[], 0).unwrap();
    world.seed_combat(42);
    world.spawn_monster(Point { x: east, y: 4 }, enemy).unwrap();
    mission.world = world;
    mission
}

fn screens(game: &Session, check: impl Fn(Language, &str)) {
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
            check(language, &frame);
        }
    }
}

/// What: the two body powers on the Abilities page. Why: they must be used from
/// the powers screen, BARBS with a target. How: fire at the zombie, birth a
/// slimespring, check both screens and play the recorded keys again.
#[test]
fn barbs_and_slimespawner_are_used_from_the_powers_screen() {
    let initial = yard();
    let mut game = Session::new(initial.clone());
    game.key('0').unwrap();
    game.key('a').unwrap();
    screens(&game, |_, frame| {
        assert!(
            frame.contains("Assault barbs") && frame.contains("Omnicellular"),
            "{frame}"
        );
    });
    screens(&game, |language, frame| {
        assert!(
            frame.contains(language.text("대상 zombie", "Target zombie"))
                || frame.contains(language.text("대상", "Target")),
            "{frame}"
        );
    });
    let hp = game.mission.world.monsters()[0].hp;
    let hunger = game.mission.world.needs().unwrap().hunger;
    game.key('.').unwrap();
    assert_eq!(game.mission.world.monsters()[0].hp, hp - 6);
    assert!(game.mission.world.needs().unwrap().hunger > hunger);

    game.key('0').unwrap();
    game.key('a').unwrap();
    game.key('2').unwrap();
    screens(&game, |_, frame| {
        assert!(frame.contains("240 kcal"), "{frame}")
    });
    let before = game.mission.world.monsters().len();
    game.key('.').unwrap();
    assert_eq!(game.mission.world.monsters().len(), before + 1);
    let log: Vec<_> = game
        .history
        .rows()
        .map(|(_, e)| e.message.text(Language::En).to_owned())
        .collect();
    assert!(log.iter().any(|l| l.contains("quills")), "{log:?}");
    assert!(log.iter().any(|l| l.contains("new slimespring")), "{log:?}");
    screens(&game, |language, frame| {
        if language == Language::En {
            assert!(frame.contains("You focus"), "{frame}");
        }
    });

    let mut again = Session::new(initial);
    again.replay(game.commands()).unwrap();
    assert_eq!(again.commands(), game.commands());
    assert_eq!(
        again.mission.world.monsters().len(),
        game.mission.world.monsters().len()
    );
    assert_eq!(
        again.mission.world.monsters()[0].hp,
        game.mission.world.monsters()[0].hp
    );
}

/// What: a refusal. Why: nothing may change. How: aim out of range.
#[test]
fn barbs_without_a_target_change_nothing() {
    let mut mission = yard();
    mission.world = {
        let mut world = mission.world.clone();
        world
            .spawn_monster(Point { x: 0, y: 0 }, "mon_zombie")
            .unwrap();
        world
    };
    let mut game = Session::new(mission);
    game.key('0').unwrap();
    game.key('a').unwrap();
    for key in ['h', 'h', 'h', 'h'] {
        game.key(key).unwrap();
    }
    let hunger = game.mission.world.needs().unwrap().hunger;
    assert!(game.key('h').is_err());
    assert_eq!(game.mission.world.needs().unwrap().hunger, hunger);
}

/// What: a zombie hulk beating the survivor. Why: BN's slimespring splits off
/// inside the damage path, and the player is told. How: wait until a slime
/// stands by; the same blows bring none without the trait.
#[test]
fn a_heavy_blow_tears_a_slime_off_while_turns_pass() {
    let slimes = |game: &Session| {
        let monsters = game.mission.world.monsters().iter();
        monsters
            .filter(|m| m.kind.id() == "mon_player_blob")
            .count()
    };
    let beaten = |traits: &[&str]| {
        let mut game = Session::new(yard_with(traits, "mon_zombie_hulk", 5));
        for _ in 0..200 {
            if game.mission.phase.finished() || slimes(&game) > 0 {
                break;
            }
            game.key('.').unwrap();
        }
        let told = game
            .history
            .rows()
            .any(|(_, e)| e.message.text(Language::En).starts_with("Slime is torn"));
        (slimes(&game) > 0, told)
    };
    assert_eq!(beaten(&["SLIMESPAWNER"]), (true, true));
    assert_eq!(beaten(&[]), (false, false));
}
