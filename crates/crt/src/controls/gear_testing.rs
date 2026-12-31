//! What the tests of the gear lists, the letters and the pickup rules share.
use crate::{
    checkpoint,
    client::{
        tests::{checkout, encode, Table},
        Command,
    },
    controls::Session,
    mission::{CampaignRules, ClockStart, InjuryStart, PickupMode, Start},
    view::{Language, View},
};
use crt_core::{character::CharacterOptions, Action, Outcome, Survivor};
use unicode_width::UnicodeWidthStr;

/// A new campaign with these items in the bag.
pub(crate) fn game(rules: CampaignRules, items: &[&str]) -> (Session<'static>, Vec<u64>) {
    game_at(rules, ClockStart::default(), items)
}

/// The same from a chosen hour, for work that needs light.
pub(crate) fn game_at(
    rules: CampaignRules,
    clock: ClockStart,
    items: &[&str],
) -> (Session<'static>, Vec<u64>) {
    game_as(rules, clock, None, items)
}

/// The same for a character with chosen skills.
pub(crate) fn game_as(
    rules: CampaignRules,
    clock: ClockStart,
    character: Option<&CharacterOptions>,
    items: &[&str],
) -> (Session<'static>, Vec<u64>) {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: rules,
        seed: Some(42),
        clock,
        character,
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let ids = items.iter().map(|id| give(&mut game, id)).collect();
    (game, ids)
}

/// A new survivor in a cemetery by day, with zombies on all sides.
pub(crate) fn surrounded(rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Kim".into()),
        scenario: "surrounded".into(),
        profession: "unemployed".into(),
        location: Some("sloc_cemetery".into()),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let mission = Start {
        campaign: true,
        campaign_rules: rules,
        scenario_world: true,
        frontier_spawns: Some(false),
        seed: Some(42),
        character: Some(&options),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        injury_start: Some(InjuryStart::default()),
        ..Default::default()
    };
    Session::new(mission.build(data, Some(maps)).unwrap())
}

/// A survivor in a shelter who wears these bags and carries these things.
/// Returns the first bag. A second one has room for all of it.
pub(crate) fn packed(bags: &[&str], items: &[&str]) -> (Session<'static>, u64, Vec<u64>) {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Kim".into()),
        scenario: "evacuee".into(),
        profession: "unemployed".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        scenario_world: true,
        frontier_spawns: Some(false),
        seed: Some(42),
        character: Some(&options),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        pickup: PickupMode::Manual,
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let worn: Vec<_> = bags.iter().map(|id| give(&mut game, id)).collect();
    let ids = items.iter().map(|id| give(&mut game, id)).collect();
    for &bag in &worn {
        let worn = game.mission.world.apply(Action::ToggleInstance(bag));
        assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
    }
    (game, worn[0], ids)
}

/// The save rebuilds the start of a campaign and compares it, so an item can
/// come into the bag only after that.
pub(crate) fn give(game: &mut Session, id: &str) -> u64 {
    let world = &mut game.mission.world;
    let kind = world.map().catalog().item_kind(id).unwrap();
    world.give_starting_item(kind).unwrap()
}

/// An item with a note of its own, so that no other copy shares its line.
pub(crate) fn give_unique(game: &mut Session, id: &str) -> u64 {
    let id = give(game, id);
    let world = &mut game.mission.world;
    let note = ("test_copy".to_owned(), id.to_string());
    let write = world.update_item_state(id, |state| state.vars.extend([note]));
    write.unwrap();
    id
}

/// Commands arrive as JSON, as from a client in another process.
pub(crate) fn send(table: &mut Table, command: serde_json::Value, game: &mut Session<'static>) {
    let command: Command = serde_json::from_value(command).unwrap();
    table.done(command, game);
}

pub(crate) fn reload(game: &Session) -> Session<'static> {
    let (data, maps) = checkout();
    checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
}

/// Every frame in both languages at both sizes. Nothing may be cut off at the
/// edge, and the whole text of `shown` must be there.
pub(crate) fn check_frames(game: &Session, shown: impl Fn(Language) -> Vec<String>) {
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
            // A long text goes on in the next line.
            let packed = |text: &str| text.split_whitespace().collect::<String>();
            for text in shown(language) {
                assert!(packed(&frame).contains(&packed(&text)), "{text}\n{frame}");
            }
        }
    }
}
