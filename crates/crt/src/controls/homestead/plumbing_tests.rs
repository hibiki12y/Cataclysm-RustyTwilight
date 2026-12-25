//! Plumbing through the commands of the clients: connections, the tank's
//! liquid, pouring and drinking.
use crt_core::{
    character::{CharacterProfile, StartingItem},
    work::Offer,
    Calendar, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;

use crate::{
    client::{
        tests::{campaign, checkout, Table},
        Command, Input,
    },
    controls::{
        panels::tests::{frames, replayed},
        Session,
    },
    mission::CampaignRules,
};

/// The square of the survivor is the last one of its overmap tile, so that the
/// square to the east lies in the next tile.
const AT: Point = Point { x: 23, y: 1 };
const WEST: Point = Point { x: 22, y: 1 };
const EAST: Point = Point { x: 24, y: 1 };
const NORTH: Point = Point { x: 23, y: 0 };

/// A sink to the west, a plumbed tank to the east, water to the south.
fn game(wave: Wave) -> Session<'static> {
    let (data, _) = checkout();
    let row = |middle: &str| format!("{}{middle}{}", ".".repeat(22), ".".repeat(7));
    let mut far = row("...");
    far.replace_range(5..6, "T");
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [far, row("K.T"), row(".w.")],
        "fill_ter": "t_floor",
        "terrain": {"w": "t_water_sh"},
        "furniture": {"K": "f_sink", "T": "f_standing_tank_plumbed"},
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), AT).unwrap();
    world.enable_wave(wave).unwrap();
    let survivor = Survivor::new(data);
    world.set_survivor(survivor).unwrap();
    world.enable_injuries().unwrap();
    world.enable_needs().unwrap();
    world
        .enable_training(&CharacterProfile::valley(survivor, 0))
        .unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_environment(noon, 7).unwrap();
    let gear = |id: &str| StartingItem {
        id: id.to_owned(),
        count: 1,
        flags: ["no_auto_equip".to_owned()].into(),
        ..StartingItem::default()
    };
    let mut items = vec![StartingItem {
        flags: Default::default(),
        ..gear("backpack")
    }];
    let carried = [
        "plumber_toolkit",
        "hose",
        "hose",
        "hose",
        "goggles_welding",
        "bottle_plastic",
    ];
    items.extend(carried.into_iter().chain(["pipe"; 4]).map(gear));
    let profile: CharacterProfile = serde_json::from_value(json!({
        "scenario":"test","profession":"test","title":"test","female":false,"age":30,
        "cash":0,"start_day":0,"location":"test",
        "stats":{"strength":8,"dexterity":8,"intelligence":8,"perception":8},
        "traits":[],"skills":{},"items":items,"known_books":[],
        "points":{"stats":0,"traits":0,"skills":0}
    }))
    .unwrap();
    world.equip_profile(&profile).unwrap();
    // The welder of the connection lies underfoot, with a cell to feed it.
    world.place_single_by_id(NORTH, "welder").unwrap();
    let cell = world
        .place_single_by_id(NORTH, "medium_battery_cell")
        .unwrap();
    world.set_initial_charge(cell, 100).unwrap();
    let mut mission = campaign(CampaignRules::default(), None).mission;
    mission.world = world;
    Session::new(mission)
}

fn offers(game: &Session, job: &str) -> Vec<Offer> {
    let mut offers = game.mission.world.nearby_offers();
    offers.retain(|offer| offer.job.id == job);
    offers
}

/// Choose the offer of `job` with `pick` in the list of nearby work.
fn work(table: &mut Table, game: &mut Session<'static>, job: &str, pick: &str) {
    let offer = offers(game, job)
        .into_iter()
        .find(|offer| offer.order.pick == pick)
        .unwrap_or_else(|| panic!("no offer of {job} {pick}"));
    table.done(
        Command::Choose {
            panel: "work".into(),
            row: offer.row(),
            action: '.',
        },
        game,
    );
    if game.panel().is_some() {
        table.press(Input::Esc, game);
    }
}

fn open_work(table: &mut Table, game: &mut Session<'static>) {
    table.done(Command::Panel { id: "work".into() }, game);
}

/// Water charges on the network of the tile of `p`.
fn stored(game: &Session, p: Point, id: &str) -> u64 {
    let world = &game.mission.world;
    let stats = world.fluid_storage_stats_at(world.fluid_omt_of(p));
    stats.stored_by_type.get(id).copied().unwrap_or(0)
}

/// Save the world to bytes and load it into a fresh game, as a resume does.
fn resume(game: &Session) -> Session<'static> {
    let bytes = serde_json::to_vec(&game.mission.world.snapshot().unwrap()).unwrap();
    let mut copy = self::game(Wave::CURRENT);
    let snapshot = serde_json::from_slice(&bytes).unwrap();
    copy.mission
        .world
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    let again = serde_json::to_vec(&copy.mission.world.snapshot().unwrap()).unwrap();
    assert_eq!(again, bytes);
    copy
}

fn drink(table: &mut Table, game: &mut Session<'static>) {
    open_work(table, game);
    work(table, game, "fixture_drink", "");
}

fn shown(game: &Session, text: &str) {
    let found = frames(game).iter().any(|frame| frame.contains(text));
    assert!(found, "{text}: {:#?}", frames(game));
}

/// What: the survivor bottles water, connects the plumbing to the next tile,
/// pours the water into the tank there, assigns the sink, drinks from it and
/// disconnects. Why: this is the whole path of a player, and every part of it
/// was a rule that nothing called. How: keys and the list of nearby work, with
/// a save and load in the middle; the replay of the commands must agree.
#[test]
fn water_is_poured_into_a_tank_and_drunk_from_a_sink_of_the_next_tile() {
    let mut game = game(Wave::CURRENT);
    let mut table = Table::new(&game);
    game.replay("|2f.").unwrap();
    open_work(&mut table, &mut game);
    let names: Vec<_> = offers(&game, "fluid_link")
        .into_iter()
        .map(|offer| offer.label.unwrap().en)
        .collect();
    assert_eq!(names.len(), 6, "{names:?}");
    assert!(
        names.contains(&"east: 4 pipe 2 hose".to_owned()),
        "{names:?}"
    );
    frames(&game);
    work(&mut table, &mut game, "fluid_link", "1");
    let world = &game.mission.world;
    assert!(world.fluid_connected(world.fluid_omt_of(WEST), world.fluid_omt_of(EAST)));

    game.replay("|6f").unwrap();
    shown(&game, "Plumbed tank");
    shown(&game, "배관 탱크");
    game.replay(".").unwrap();
    assert_eq!(stored(&game, WEST, "water"), 500);
    let assigned = game.mission.world.fluid_assigned_tank_liquid(EAST);
    assert_eq!(assigned, Some("water"));

    let replay = replayed(&game);
    assert_eq!(crate::report(&replay.mission), crate::report(&game.mission));
    let mut game = resume(&game);
    let mut table = Table::new(&game);
    open_work(&mut table, &mut game);
    work(&mut table, &mut game, "fixture_assign", "water");
    drink(&mut table, &mut game);
    assert_eq!(stored(&game, WEST, "water"), 250);

    open_work(&mut table, &mut game);
    let east = offers(&game, "fluid_link")
        .into_iter()
        .find(|offer| offer.order.pick == "1")
        .unwrap();
    assert_eq!(east.label.unwrap().en, "east: remove");
    frames(&game);
    work(&mut table, &mut game, "fluid_link", "1");
    // Each tile has one tank, so the water is shared half and half.
    assert_eq!(stored(&game, EAST, "water"), 125);
    assert_eq!(stored(&game, WEST, "water"), 125);
}

/// What: a tank keeps its liquid while the other tanks cannot hold it, and is
/// assigned again from the list once they can. Why: BN refuses to unassign a
/// tank whose water has nowhere to go. How: the same keys, first with one tank
/// and then with the network of both tiles.
#[test]
fn a_tank_is_unassigned_only_while_other_tanks_can_hold_its_liquid() {
    let mut game = game(Wave::CURRENT);
    let mut table = Table::new(&game);
    game.replay("|2f.|6f.").unwrap();
    open_work(&mut table, &mut game);
    let lone = offers(&game, "tank_unassign").remove(0);
    let reason = lone.plan.unwrap_err();
    assert_eq!(reason.en, "The other tanks cannot hold its liquid.");
    frames(&game);
    work(&mut table, &mut game, "fluid_link", "1");
    open_work(&mut table, &mut game);
    work(&mut table, &mut game, "tank_unassign", "");
    let mut game = resume(&game);
    assert_eq!(game.mission.world.fluid_assigned_tank_liquid(EAST), None);
    let mut table = Table::new(&game);
    open_work(&mut table, &mut game);
    frames(&game);
    work(&mut table, &mut game, "tank_assign", "water");
    let assigned = game.mission.world.fluid_assigned_tank_liquid(EAST);
    assert_eq!(assigned, Some("water"));
}

/// What: under the rules of an older game nothing of the plumbing is offered
/// and the tank takes no water. Why: old saves must play as before.
#[test]
fn an_older_game_has_no_plumbing_work() {
    let mut game = game(Wave::of_release("0.209.0").unwrap());
    game.replay("|2f.").unwrap();
    for job in ["fluid_link", "tank_assign", "tank_unassign"] {
        assert!(offers(&game, job).is_empty(), "{job}");
    }
    game.replay("|6f.").unwrap_err();
}

/// What: the tank's screen warns before regular water goes into clean water,
/// asks a second `.` for it as BN does, and says when there is nothing to
/// pour. Why: the mix spoils the clean water, and every line must fit both
/// screen sizes. How: water drawn from the sink, poured into a tank that holds
/// clean water too (as after a split of two tanks).
#[test]
fn the_tank_screen_asks_before_it_spoils_clean_water() {
    let mut game = game(Wave::CURRENT);
    let mut table = Table::new(&game);
    let omt = game.mission.world.fluid_omt_of(WEST);
    game.mission
        .world
        .fluid_add_liquid_charges(omt, "water", 1)
        .unwrap();
    open_work(&mut table, &mut game);
    let fill = offers(&game, "fixture_assign").remove(0).order.pick;
    work(&mut table, &mut game, "fixture_assign", &fill);
    open_work(&mut table, &mut game);
    let fill = offers(&game, "fixture_fill").remove(0).order.pick;
    work(&mut table, &mut game, "fixture_fill", &fill);
    let omt = game.mission.world.fluid_omt_of(EAST);
    game.mission
        .world
        .fluid_assign_tank_liquid(EAST, "water")
        .unwrap();
    game.mission
        .world
        .fluid_add_liquid_charges(omt, "water_clean", 1)
        .unwrap();
    game.replay("|6f").unwrap();
    shown(&game, "Warning: mixing spoils the clean water.");
    shown(&game, "경고: 섞이면 깨끗한 물이 오염됩니다.");
    shown(&game, "Assigned   water");
    game.replay(".").unwrap();
    assert_eq!(stored(&game, EAST, "water_clean"), 250);
    shown(&game, ". again: mix it in");
    shown(&game, ". 한 번 더: 섞어 붓기");
    // Any other key keeps the water apart.
    game.replay("j.").unwrap();
    assert_eq!(stored(&game, EAST, "water_clean"), 250);
    game.replay(".").unwrap();
    assert_eq!(stored(&game, EAST, "water_clean"), 0);
    assert_eq!(stored(&game, EAST, "water"), 500);
    game.replay("|6f").unwrap();
    shown(&game, "Nothing to pour in, or the tank is full.");
}

/// What: the player takes the tank off the grid, puts it back, drinks from it
/// and fills the bottle, all from the list of nearby work. Why: BN offers
/// these at the tank, and the rows must fit both screen sizes. How: the list,
/// a save and load after the disconnection, then the two kinds of use.
#[test]
fn a_tank_is_unplumbed_plumbed_and_used_from_the_list() {
    let mut game = game(Wave::CURRENT);
    let mut table = Table::new(&game);
    open_work(&mut table, &mut game);
    shown(&game, "Disconnect from fluid grid");
    shown(&game, "배관에서 떼기");
    let pick = offers(&game, "tank_disconnect").remove(0).order.pick;
    work(&mut table, &mut game, "tank_disconnect", &pick);

    let mut game = resume(&game);
    let mut table = Table::new(&game);
    open_work(&mut table, &mut game);
    shown(&game, "Add to fluid grid");
    shown(&game, "배관에 연결하기");
    let pick = offers(&game, "tank_connect").remove(0).order.pick;
    work(&mut table, &mut game, "tank_connect", &pick);

    let omt = game.mission.world.fluid_omt_of(EAST);
    game.mission
        .world
        .fluid_assign_tank_liquid(EAST, "water")
        .unwrap();
    game.mission
        .world
        .fluid_add_liquid_charges(omt, "water", 4)
        .unwrap();
    let before = stored(&game, EAST, "water");
    open_work(&mut table, &mut game);
    let pick = offers(&game, "tank_drink").remove(0).order.pick;
    work(&mut table, &mut game, "tank_drink", &pick);
    assert_eq!(stored(&game, EAST, "water"), before - 250);
    open_work(&mut table, &mut game);
    let pick = offers(&game, "tank_fill").remove(0).order.pick;
    work(&mut table, &mut game, "tank_fill", &pick);
    assert!(stored(&game, EAST, "water") < before - 250);
}
