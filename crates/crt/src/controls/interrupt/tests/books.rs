//! Books that take hours. A disturbance made a manual and a spellbook teach
//! nothing, so the question matters most for them.
use crt_core::{mods::ModIndex, Calendar, MapSpec, Survivor, World};
use serde_json::json;

use super::*;
use crate::controls::{powers::PowersPage, uses};

const STYLE: &str = "style_karate";

/// The survivor of the other tests without the zombies, which would kill
/// anybody who works for hours. No save can hold what is put here, because it
/// rebuilds the start of a campaign.
pub(super) fn cemetery(rules: CampaignRules) -> Session<'static> {
    let mut game = surrounded(rules);
    let world = &mut game.mission.world;
    while let Some(at) = world.monsters().first().map(|m| m.position) {
        world.clear_starting_monsters(at).unwrap();
    }
    game
}

/// The same with a manual, in sight of an enemy that neither moves nor
/// strikes.
fn watched(rules: CampaignRules) -> (Session<'static>, u64) {
    let mut game = cemetery(rules);
    let manual = give(&mut game, "manual_karate");
    watch(&mut game.mission.world);
    (game, manual)
}

pub(super) fn watch(world: &mut World) {
    let here = world.player();
    let near = |v: u16| v.saturating_sub(3)..=v + 3;
    let squares = near(here.y).flat_map(|y| near(here.x).map(move |x| Point { x, y }));
    let far = |at: &Point| here.x.abs_diff(at.x).max(here.y.abs_diff(at.y)) == 3;
    let mut free = squares
        .filter(far)
        .filter(|&at| world.map().standing_cost(at).is_some() && world.can_see(at));
    let at = free.next().expect("a square in sight");
    world.spawn_monster(at, "debug_mon").unwrap();
}

/// Read as a client does, from the list of uses.
fn read(game: &mut Session<'static>, manual: u64) -> Table {
    let mut table = Table::new(game);
    let id = uses::PANEL.id;
    table.done(Command::Panel { id: id.into() }, game);
    let uses = game.mission.world.item_uses();
    let found = uses.iter().find(|it| it.item == manual);
    let row = uses::row(found.expect("a use of the manual")).unwrap();
    let choose = Command::Choose {
        panel: id.into(),
        row,
        action: '.',
    };
    table.done(choose, game);
    table
}

pub(super) fn ignore_all(table: &mut Table, game: &mut Session<'static>) {
    for _ in 0..5 {
        if title(game, Language::En).is_none() {
            return;
        }
        table.press(Input::Char('i'), game);
    }
    panic!("the same kind of danger asks again");
}

/// What: a disturbed manual asks with BN's verb, the open question survives a
/// save, No reads on from there and Yes tells that the reading is over.
/// Why: the first enemy in sight threw hours of reading away without a word.
/// How: read among zombies, look at the frames, answer both ways and play the
/// commands back.
#[test]
fn a_disturbed_manual_asks_and_reads_on() {
    let mut game = surrounded(Default::default());
    let manual = give(&mut game, "manual_karate");
    let mut game = reload(&game);
    let mut copy = reload(&game);
    let begun = game.commands().len();
    let start = game.mission.world.elapsed_moves();
    read(&mut game, manual);
    let asked = title(&game, Language::En).expect("a question");
    assert!(asked.ends_with(" Stop reading?"), "{asked}");
    let asked = title(&game, Language::Ko).unwrap();
    assert!(asked.ends_with(" 읽기(을)를 멈춥니까?"), "{asked}");
    check_frames(&game, |language| {
        title(&game, language).into_iter().collect()
    });

    let mut game = reload(&game);
    assert_eq!(title(&game, Language::Ko).as_ref(), Some(&asked));
    let mut table = Table::new(&game);
    let mut last = game.mission.world.elapsed_moves();
    assert!(last > start);
    for _ in 0..3 {
        table.press(Input::Char('n'), &mut game);
        let now = game.mission.world.elapsed_moves();
        assert!(now > last, "{now}");
        let asked = title(&game, Language::En).expect("a question");
        assert!(asked.ends_with(" Stop reading?"), "{asked}");
        assert!(told(&game).iter().all(|line| line != "You stop reading."));
        last = now;
    }
    table.press(Input::Char('y'), &mut game);
    assert_eq!(game.scenario_controls.interrupted, None);
    assert_eq!(game.mission.world.elapsed_moves(), last);
    assert_eq!(told(&game)[0], "You stop reading.");
    assert!(!game.mission.world.knows_style(STYLE));

    copy.replay(&game.commands()[begun..]).unwrap();
    assert_same(&copy, &game, "played back");
}

/// What: Ignore reads the chapter to its end, which teaches the style.
/// Why: an enemy nearby would ask again each second for hours.
/// How: ignore an enemy that never moves and read the news.
#[test]
fn an_ignored_enemy_lets_the_chapter_end() {
    let (mut game, manual) = watched(Default::default());
    let mut table = read(&mut game, manual);
    ignore_all(&mut table, &mut game);
    assert!(game.mission.world.knows_style(STYLE));
    let news = told(&game).remove(0);
    assert!(news.starts_with("You learn "), "{news}");
}

/// What: a game of 0.211.0 stops reading without a question.
/// Why: a started game keeps its rules.
/// How: read the same manual under those rules.
#[test]
fn an_older_game_stops_reading_as_before() {
    let rules = CampaignRules::Wave(Wave::of_release("0.211.0").unwrap());
    let (mut game, manual) = watched(rules);
    read(&mut game, manual);
    assert_eq!(game.scenario_controls.interrupted, None);
    assert_eq!(told(&game)[0], "You stop reading.");
    assert!(!game.mission.world.knows_style(STYLE));
}

/// What: a new spell asks with the verb of its own activity, and its report
/// counts the whole reading.
/// Why: a spellbook has another screen, which tells the end there.
/// How: learn a spell near the same enemy on a small floor with magic, and
/// ignore the enemy.
#[test]
fn a_spellbook_asks_with_its_own_verb() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
    let mods = ModIndex::discover(&root).unwrap();
    let chosen = mods.resolve(&["MagicalNights"]).unwrap();
    let mut data = chosen.load_for_mission().unwrap();
    data.enable_spell_effects(&root.join("MagicalNights"))
        .unwrap();
    let data = Box::leak(Box::new(data));

    let (mut game, _) = watched(Default::default());
    let spec = json!({"rows": vec!["............"; 9], "fill_ter": "t_floor"});
    let spec: MapSpec = serde_json::from_value(spec).unwrap();
    let here = Point { x: 4, y: 4 };
    let mut world = World::new(spec.build(data).unwrap(), here).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.seed_combat(3);
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_environment(noon, 42).unwrap();
    world.enable_mutations(&[]).unwrap();
    world.enable_bionics(&[], 0).unwrap();
    world.enable_magic(8, &[]).unwrap();
    let kind = data.item_kind("wizard_beginner").unwrap();
    world.give_starting_item(kind).unwrap();
    watch(&mut world);
    game.mission.world = world;

    game.begin_powers().unwrap();
    game.powers.page = PowersPage::Books;
    let known = game.mission.world.known_spells().count();
    let mut table = Table::new(&game);
    table.press(Input::Char('.'), &mut game);
    let asked = [Language::En, Language::Ko].map(|language| title(&game, language).unwrap());
    assert!(asked[0].ends_with(" Stop studying?"), "{asked:?}");
    assert!(asked[1].ends_with(" 공부(을)를 멈춥니까?"), "{asked:?}");
    ignore_all(&mut table, &mut game);
    let world = &game.mission.world;
    assert_eq!(world.known_spells().count(), known + 1);
    let campaign = game.mission.campaign.as_ref().unwrap();
    let report = campaign.powers_report.as_ref().unwrap();
    assert!(report.complete);
    assert_eq!(report.moves, world.elapsed_moves());
}
