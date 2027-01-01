//! Exercise vehicles through ordinary campaign keys and the real checkpoint codec.
mod cables;
mod tanks;

use super::*;
use crate::controls::VehicleInput;
use crt_core::community::Duty;

use crate::{compat, mission::CampaignRules};
use crt_core::BnSave;
use serde_json::{json, Value};
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

fn parked_vehicles(
    rules: CampaignRules,
    turn: u32,
    items: Value,
    vehicles: Value,
) -> Session<'static> {
    parked_among(rules, turn, items, vehicles, json!([]), 42)
}

fn parked_among(
    rules: CampaignRules,
    turn: u32,
    items: Value,
    vehicles: Value,
    traps: Value,
    seed: u64,
) -> Session<'static> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let (data, maps) = checkout();
    let root = std::env::temp_dir().join(format!(
        "crt-parked-vehicles-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    let character = json!({"turn":turn,"player":{
        "id":1,"name":"Kai","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,
        "per_max":8,"stamina":8000,"worn":[{"typeid":"backpack"}],"inv":items
    }});
    let map = json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",144]],"traps":traps,"vehicles":vehicles}]);
    let path = root.join("test.sav");
    fs::write(&path, format!("# version 30\n{character}")).unwrap();
    fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = BnSave::load_world(&path, data).unwrap();
    fs::remove_dir_all(root).unwrap();
    let save = imported_by(save, rules);
    let mut game = Start {
        campaign: true,
        seed: Some(seed),
        campaign_rules: rules,
        bn_import: Some(&save),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let setup = compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    compat::activate(&mut game, data, setup, &[]).unwrap();
    Session::new(game)
}

fn panel(run: &Session, labels: &[(&str, &str)]) {
    for (cols, rows) in [(56, 21), (80, 24)] {
        for language in [Language::Ko, Language::En] {
            let frame = View {
                language,
                color: false,
            }
            .frame(run, cols, rows);
            assert!(frame.lines().count() <= usize::from(rows), "{frame}");
            assert!(
                frame.lines().all(|line| line.width() <= usize::from(cols)),
                "{frame}"
            );
            for (ko, en) in labels {
                assert!(frame.contains(language.text(ko, en)), "{frame}");
            }
        }
    }
}

/// A blocked transfer still lets the player inspect the vehicle and
/// go back. Neither the panel nor F1 should offer unavailable commands.
fn check_empty_transfer(run: &Session) {
    for language in [Language::Ko, Language::En] {
        let (contextual, commands) = language.actions(run);
        assert!(contextual);
        assert_eq!(
            commands,
            [('g', language.text("차량 메뉴", "Vehicle menu"))]
        );
        let frame = View {
            language,
            color: false,
        }
        .frame(run, 56, 21);
        assert!(
            frame.contains(language.text("G 차량 메뉴", "G Vehicle menu")),
            "{frame}"
        );
        assert!(
            !frame.contains(language.text("* 수량", "* amount")),
            "{frame}"
        );
        assert!(
            !frame.contains(language.text(". 실행", ". confirm")),
            "{frame}"
        );
    }
}

fn at_bike() -> Session<'static> {
    let (data, maps) = checkout();
    let mut game = Session::new(
        Start {
            campaign: true,
            campaign_rules: crate::mission::CampaignRules::pinned(),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    game.replay("aeddvawssssssssssssss1aaa").unwrap();
    game
}

/// Reinstall the actual horn removed at the shelter. Save halfway through
/// typing its id and make sure the literal r cannot restart the campaign.
#[test]
fn saved_bike_work_keeps_the_mount_and_the_tool() {
    let mut game = at_bike();
    let w = &game.mission.world;
    let original = w.vehicle(1).unwrap().parts[2].clone();
    let before = w.elapsed_moves();
    let tool = w
        .instances()
        .find(|i| {
            w.item_id(i.kind) == "screwdriver" && i.position == Some(w.vehicle(1).unwrap().origin)
        })
        .unwrap();
    game.replay("$x3.$i1/horn_bi").unwrap();
    let mut game = resume(&game);
    assert!(game.editing());
    assert_eq!(game.vehicle.part, "horn_bi");
    assert_eq!(game.mission.vehicle_report().unwrap().produced, 1);
    let horn = game
        .mission
        .world
        .instances()
        .find(|i| game.mission.world.item_id(i.kind) == "horn_bicycle")
        .unwrap()
        .id;
    game.replay("cycle..").unwrap();
    let game = resume(&game);
    let w = &game.mission.world;
    assert_eq!(w.elapsed_moves() - before, 30_000);
    assert_eq!(w.instance(tool.id), Some(tool));
    assert!(w.instance(horn).is_none());
    assert_eq!(w.vehicle(1).unwrap().parts.last(), Some(&original));
    assert_eq!(
        game.mission.vehicle_report().unwrap().input,
        VehicleInput::Install
    );
}

/// Carry a bandage pack on the electric bicycle. Confirm its physical id and
/// charges survive loading, driving under lights and dismounting to retrieve it.
#[test]
fn bike_basket_and_headlight_survive_a_moving_save() {
    let mut game = at_bike();
    let initial = game.mission.world.instance(10).unwrap();
    let charge = game.mission.world.vehicle(1).unwrap().battery_j;
    game.replay("$o1.$l$b$ew").unwrap();
    let mut game = resume(&game);
    let w = &game.mission.world;
    let bike = w.boarded_vehicle().unwrap();
    assert_eq!((bike.speed, bike.facing), (1, Direction::West));
    assert!(bike.lights_on && bike.engine_on && bike.battery_j < charge);
    assert_eq!(w.cargo_item(10), Some(initial));
    assert!(w.instance(10).is_none());
    let before = crate::report(&game.mission);
    for key in ['~', '>', '[', '|', '6'] {
        assert!(game.key(key).is_err());
    }
    assert_eq!(before, crate::report(&game.mission));
    game.replay("5$e$b$t1.").unwrap();
    let game = resume(&game);
    let w = &game.mission.world;
    assert!(w.boarded_vehicle().is_none());
    assert!(w.cargo_item(10).is_none());
    assert_eq!(w.instance(10), Some(initial));
}

/// Recruit the shelter resident, walk to the west road and save on both sides
/// of the gate. Reverse to the valley and verify that both riders dismount.
#[test]
fn companion_car_crosses_and_returns_from_a_moving_save() {
    let mut game = start(4);
    game.replay(concat!(
        "aeddva\"f.88888888874444111221121222112222122222122222222222221323222111",
        "....88....22222....88....221....$l$b$ew....."
    ))
    .unwrap();
    let mut game = resume(&game);
    let w = &game.mission.world;
    let car = w.boarded_vehicle().unwrap();
    assert_eq!(w.active_zone(), "valley");
    assert_eq!(car.prototype, "car");
    assert!(car.lights_on && car.engine_on && w.is_vehicle_passenger(1));
    assert_eq!(car.speed, 1);
    let id = car.id;
    game.key('.').unwrap();
    let mut resumed = resume(&game);
    let w = &resumed.mission.world;
    let car = w.boarded_vehicle().unwrap();
    let npc = w.npc(1).unwrap();
    assert_eq!(w.active_zone(), "frontier/-1/0");
    assert_eq!(npc.zone, w.active_zone());
    assert_eq!(car.id, id);
    assert!(w.is_vehicle_passenger(1) && car.occupies(npc.position));
    assert_eq!(car.speed, 1);
    for trial in [&mut game, &mut resumed] {
        trial.replay("5s5$e$b").unwrap();
    }
    assert_eq!(
        crate::report(&game.mission),
        crate::report(&resumed.mission)
    );
    let game = resume(&resumed);
    let w = &game.mission.world;
    assert_eq!(w.active_zone(), "valley");
    assert!(w.boarded_vehicle().is_none() && !w.is_vehicle_passenger(1));
    assert!(!w.vehicle(id).unwrap().engine_on);
    let npc = w.npc(1).unwrap();
    assert_eq!(npc.duty, Duty::Follow);
    assert_eq!(npc.zone, "valley");
    assert!(w.vehicle_at(npc.position).is_none() && w.vehicle_at(w.player()).is_none());
    assert_eq!(game.mission.visited_regions().count(), 2);
}

/// Ride a bicycle over a trap, then report something else: with a list choice
/// that takes no time, with one that says nothing, and with a plain report.
/// The wheel contact belongs to the drive report, so it has to go with it, or
/// the next load would refuse the save. A choice that is refused after time
/// has passed keeps both, and the save has the same bytes as before.
#[test]
fn other_news_after_a_wheel_contact_can_be_saved() {
    use crate::{controls::panels::tests::SAMPLE, messages::Message, view::marks::Tone};
    let part = |id: &str, item: &str, dx: i32| json!({"id":id,"mount_dx":dx,"mount_dy":0,"base":{"typeid":item}});
    let bike = json!([{"type":"bicycle","posx":5,"posy":6,"faceDir":0,"parts":[
        part("xlframe_vertical_2","xlframe",0), part("saddle_pedal","saddle",0),
        part("foot_pedals","foot_crank",0), part("wheel_bicycle","wheel_bicycle",1),
        part("wheel_bicycle_rear","wheel_bicycle",-1)
    ]}]);
    let traps = json!([[7, 6, "tr_shotgun_2"]]);
    let mut ride = parked_among(CampaignRules::pinned(), 123, json!([]), bike, traps, 8);
    let start = ride.mission.clone();
    ride.replay("$b$ew").unwrap();
    // With seed 8 the wheel does not slip past the trap.
    let ride = resume(&ride);
    assert!(ride.mission.world.wheel_hit().is_some());
    for action in ['t', 'g', 'e'] {
        let mut run = resume(&ride);
        run.open_panel(SAMPLE.id).unwrap();
        let before = checkpoint::encode(&checkout().0, &run).unwrap();
        assert!(run.pick(SAMPLE.id, 0, 'f').is_err());
        assert!(checkpoint::encode(&checkout().0, &run).unwrap() == before);
        assert!(run.mission.vehicle_report().is_some());
        resume(&run);
        run.pick(SAMPLE.id, 0, action).unwrap();
        assert!(run.mission.world.wheel_hit().is_none(), "{action}");
        let copy = resume(&run);
        assert_eq!(copy.report, run.report);
        let mut again = Session::new(start.clone());
        again.replay(run.commands()).unwrap();
        assert_eq!(crate::report(&again.mission), crate::report(&run.mission));
    }
    let mut run = resume(&ride);
    run.tell(Message::new(Tone::Good, "알림", "News"));
    assert_eq!(resume(&run).report, run.report);
}

/// A survivor on pavement with a trunk door of two linked leaves south of him.
fn at_a_trunk(rules: CampaignRules, turn: u32) -> Session<'static> {
    let mount = |id: &str, item: &str, y: i32| json!({"id":id,"base":{"typeid":item},"mount_dx":0,"mount_dy":y});
    let parts = [0, 1].map(|y| {
        [
            mount("xlframe_vertical_2", "xlframe", y),
            mount("door_trunk", "frame", y),
        ]
    });
    parked_vehicles(
        rules,
        turn,
        json!([]),
        json!([{"type":"none","posx":5,"posy":6,"faceDir":0,"parts":parts.concat()}]),
    )
}

/// The same trunk in a long wall of boards, so that the only way south is
/// through both leaves.
fn at_a_walled_trunk() -> Session<'static> {
    let mount = |id: &str, item: &str, x: i32, y: i32| json!({"id":id,"base":{"typeid":item},"mount_dx":x,"mount_dy":y});
    let parts: Vec<Value> = (-5..=5)
        .flat_map(|x| [0, 1].map(|y| (x, y)))
        .flat_map(|(x, y)| {
            let (top, item) = if x == 0 {
                ("door_trunk", "frame")
            } else {
                ("board_vertical", "sheet_metal")
            };
            [
                mount("xlframe_vertical_2", "xlframe", x, y),
                mount(top, item, x, y),
            ]
        })
        .collect();
    parked_vehicles(
        CampaignRules::default(),
        43200,
        json!([]),
        json!([{"type":"none","posx":5,"posy":6,"faceDir":0,"parts":parts}]),
    )
}

/// Open the trunk with `o`, walk in, save and replay, and be told why a
/// second open fails. Why: the commands are the old ones, so a checkpoint must
/// read back the same, and the warning is part of it.
#[test]
fn a_door_opens_by_key_and_a_refusal_is_kept() {
    let mut game = at_a_trunk(CampaignRules::default(), 43200);
    let door = game
        .mission
        .world
        .player()
        .neighbor(Direction::South)
        .unwrap();
    assert_eq!(game.mission.world.vehicle_door(door), Some(false));
    game.replay("c2").unwrap();
    panel(&game, &[("이미 닫혀", "already closed")]);
    let game_again = resume(&game);
    panel(&game_again, &[("이미 닫혀", "already closed")]);
    assert_eq!(game_again.mission.world.elapsed_moves(), 0);

    game.replay("o2").unwrap();
    assert_eq!(game.mission.world.vehicle_door(door), Some(true));
    game.replay("2").unwrap();
    assert_eq!(game.mission.world.player(), door);
    let mut game = resume(&game);
    game.replay("o2").unwrap();
    panel(&game, &[("이미 열려", "already open")]);
}

/// Always changes the theft setting even when the lock stops the door.
/// Wait and retry after a normal save, a pre-fix save and a fresh replay.
#[test]
fn always_on_a_locked_vehicle_door_survives_replay_and_restore() {
    use crate::client::tests::assert_same;
    use crt_core::ThiefMode;

    let mut parked = at_a_trunk(CampaignRules::default(), 43200);
    let world = &mut parked.mission.world;
    let at = world.player().neighbor(Direction::South).unwrap();
    let id = world.vehicle_at(at).unwrap().id;
    world.set_vehicle_owner(id, Some("free_merchants")).unwrap();
    let locked = forged(&parked, |game| {
        let parts = &mut game["state"]["world"]["vehicles"]["vehicles"][id as usize - 1]["parts"];
        for part in parts.as_array_mut().unwrap() {
            if part["part"] == "door_trunk" {
                part["systems"]["locked"] = json!(true);
            }
        }
    })
    .unwrap();
    assert!(locked.mission.world.vehicle_door_locked(at));
    let mut game = resume(&locked);
    game.replay("o2a").unwrap();
    assert_eq!(game.action_number(), 1);
    let mut restored = resume(&game);
    let mut older = forged(&game, |saved| saved["state"]["committed"] = json!(0)).unwrap();
    for run in [&mut game, &mut restored, &mut older] {
        assert_eq!(run.recent_commands(), ("o2a", 3));
        assert_eq!(run.mission.world.thief_mode(), ThiefMode::Always);
        assert_eq!(
            run.report.as_ref().unwrap().text(Language::En),
            "The door is locked."
        );
        assert_eq!(run.mission.world.elapsed_moves(), 0);
        run.replay(".o2").unwrap();
        assert_eq!(run.recent_commands(), ("o2a.o2", 4));
        assert!(run.theft.is_none());
        assert!(run.mission.world.vehicle_door_locked(at));
    }
    let mut replay = resume(&locked);
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "always after a lock refusal");
    assert_same(&game, &restored, "resumed after a lock refusal");
    assert_same(&game, &older, "older command boundary");

    // Yes is only for this attempt. A successful Always is already paid
    // for by the door action and must not commit a second setting.
    let mut once = resume(&locked);
    once.replay("o2y").unwrap();
    assert_eq!(once.recent_commands(), ("o2y", 0));
    let mut once = resume(&once);
    once.replay(".").unwrap();
    assert_eq!(once.commands(), ".");
    assert_eq!(once.mission.world.thief_mode(), ThiefMode::Ask);
    parked.replay("o2a").unwrap();
    assert_eq!(parked.action_number(), 1);
    assert_eq!(parked.mission.world.vehicle_door(at), Some(true));
    assert_eq!(parked.mission.world.thief_mode(), ThiefMode::Always);
    assert_same(&parked, &resume(&parked), "paid opening");
}

/// A click behind the closed trunk walks through it: the route lists the
/// opening once for both leaves. Why: a second opening step would move the
/// survivor instead.
#[test]
fn auto_walk_opens_a_trunk_and_arrives() {
    let mut game = at_a_walled_trunk();
    let from = game.mission.world.player();
    let south = |n| crt_core::Point {
        x: from.x,
        y: from.y + n,
    };
    let target = south(3);
    let mut walk = crate::client::walk::Walk::plan(&game, target).unwrap();
    let squares: Vec<_> = walk.steps.iter().map(|&(_, p)| p).collect();
    // The first step only opens both leaves.
    assert_eq!(squares, [south(1), south(1), south(2), target]);
    for _ in 0..8 {
        let Some(key) = walk.next(&game) else { break };
        game.key(key).unwrap();
        if !walk.advance(&game) {
            break;
        }
    }
    assert_eq!(game.mission.world.player(), target);
    assert_eq!(game.mission.world.vehicle_door(south(2)), Some(true));
}

/// The map data marks an open door as live (`Cell::Shown`) only while seen.
/// On Wave 18+ (`SENSES_VEHICLES`), a stationary door already seen open stays
/// in `Cell::Memory` (BN `draw_vpart`) without updating while out of sight;
/// older saves emit no `"open":true` after walking away. Why: a hidden vehicle
/// must never leak live state to the player.
#[test]
fn only_a_seen_open_door_is_in_the_snapshot() {
    let snapshot = |game: &Session| {
        let view = crate::view::snapshot::Snapshot::new(
            game,
            crate::client::status::Status::default(),
            Language::En,
        );
        serde_json::to_value(&view).unwrap()
    };
    let open_cells = |snap: &serde_json::Value, seen: &str| -> usize {
        snap["scene"]["cells"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|cell| cell["seen"] == seen && cell.to_string().contains("\"open\":true"))
            .count()
    };
    // Midnight: what is more than a few squares away is dark.
    let mut game = at_a_trunk(CampaignRules::default(), 0);
    game.replay("o2").unwrap();
    let seen = snapshot(&game);
    assert!(open_cells(&seen, "shown") > 0);
    game.replay("888888888888").unwrap();
    let away = snapshot(&game);
    assert_eq!(open_cells(&away, "shown"), 0, "live open door leaked");
    assert!(open_cells(&away, "memory") > 0, "seen open door forgotten");

    let old_rules = CampaignRules::Wave(crt_core::Wave::of_release("0.224.0").unwrap());
    let mut old = at_a_trunk(old_rules, 0);
    old.replay("o2").unwrap();
    assert!(snapshot(&old).to_string().contains("\"open\":true"));
    old.replay("888888888888").unwrap();
    assert!(!snapshot(&old).to_string().contains("\"open\":true"));
}

/// A campaign of 0.209.0 keeps the vehicle shut and says nothing new about
/// it, so its checkpoint holds no warning. Why: released saves must replay
/// unchanged.
#[test]
fn an_older_campaign_gets_no_door_warning() {
    let rules = CampaignRules::Wave(crt_core::Wave::of_release("0.209.0").unwrap());
    let mut game = at_a_trunk(rules, 43200);
    for keys in ["o2", "c2", "2"] {
        game.replay(keys).unwrap();
        assert!(game.report.is_none(), "{keys}");
    }
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// An item behind the wall of a slanted vehicle is not on the list of what is
/// nearby, is not counted and takes no click. Why: BN leaves such a square out
/// of what can be picked up. How: two boards of a vehicle at 45 degrees touch
/// at the corner between the survivor and a stone on the frame to his
/// southwest; with one board the corner is open.
#[test]
fn an_item_behind_a_slanted_wall_is_not_offered() {
    let mount = |id: &str, item: &str, x: i32, y: i32| json!({"id":id,"base":{"typeid":item},"mount_dx":x,"mount_dy":y});
    for (boards, offered) in [(1, true), (2, false)] {
        let mut parts: Vec<Value> = [(0, 0), (1, 0), (1, 1)]
            .map(|(x, y)| mount("xlframe_vertical_2", "xlframe", x, y))
            .into();
        parts.extend(
            [(0, 0), (1, 0)][..boards]
                .iter()
                .map(|&(x, y)| mount("board_vertical", "sheet_metal", x, y)),
        );
        let mut game = parked_vehicles(
            CampaignRules::default(),
            43200,
            json!([{"typeid":"rock"}]),
            json!([{"type":"none","posx":4,"posy":5,"faceDir":45,"parts":parts}]),
        );
        let world = &mut game.mission.world;
        let me = world.player();
        let at = crt_core::Point {
            x: me.x - 1,
            y: me.y + 1,
        };
        let stone = world
            .instances()
            .find(|it| it.position.is_none() && world.item_id(it.kind) == "rock")
            .unwrap()
            .id;
        let dropped = world.apply(crt_core::Action::Drop {
            id: stone,
            count: 1,
            position: at,
        });
        assert_eq!(
            world.instance(stone).unwrap().position,
            Some(at),
            "{dropped:?}"
        );
        let listed = game
            .menu
            .rows(&game.mission.world, crate::controls::Mode::Nearby)
            .iter()
            .any(|it| it.id == stone);
        assert_eq!(listed, offered, "{boards}");
        let frame = View {
            language: Language::En,
            color: false,
        }
        .frame(&game, 80, 24);
        assert_eq!(frame.contains("[,] Nearby 1"), offered, "{frame}");
    }
}

/// A pedal vehicle with a second seat south of the saddle on a 24x12 road.
fn at_a_tandem(rules: CampaignRules) -> Session<'static> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let part = |id: &str, item: &str, dx: i32, dy: i32| json!({"id":id,"mount_dx":dx,"mount_dy":dy,"base":{"typeid":item}});
    let car = json!([{"type":"none","posx":3,"posy":6,"faceDir":0,"parts":[
        part("xlframe_vertical_2","xlframe",0,0), part("saddle_pedal","saddle",0,0),
        part("foot_pedals","foot_crank",0,0), part("xlframe_vertical_2","xlframe",0,1),
        part("seat","seat",0,1), part("xlframe_vertical","xlframe",1,0),
        part("wheel_mount_light_steerable","wheel_mount_light",1,0),
        part("wheel_bicycle","wheel_bicycle",1,0), part("xlframe_vertical","xlframe",-1,0),
        part("wheel_mount_light","wheel_mount_light",-1,0),
        part("wheel_bicycle_rear","wheel_bicycle",-1,0)
    ]}]);
    let (data, maps) = checkout();
    let root = std::env::temp_dir().join(format!(
        "crt-tandem-vehicles-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    fs::create_dir_all(root.join("maps/0.-1.0")).unwrap();
    let character = json!({"turn":43200,"player":{
        "id":1,"name":"Kai","abs_pos":[-9,-7,0],"str_max":8,"dex_max":8,"int_max":8,
        "per_max":8,"stamina":8000,"worn":[{"typeid":"backpack"}],"inv":[]
    }});
    let west = json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",144]],"vehicles":car}]);
    let east = json!([{"version":30,"coordinates":[0,-1,0],"terrain":[["t_pavement",144]]}]);
    let path = root.join("test.sav");
    fs::write(&path, format!("# version 30\n{character}")).unwrap();
    fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), west.to_string()).unwrap();
    fs::write(root.join("maps/0.-1.0/0.-1.0.map"), east.to_string()).unwrap();
    let save = BnSave::load_world(&path, data).unwrap();
    fs::remove_dir_all(root).unwrap();
    let save = imported_by(save, rules);
    let mut game = Start {
        campaign: true,
        seed: Some(42),
        campaign_rules: rules,
        bn_import: Some(&save),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let setup = compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    compat::activate(&mut game, data, setup, &[]).unwrap();
    Session::new(game)
}

/// Let go of a rolling vehicle, walk to the other seat, wait and take the
/// wheel again, all by keys. Why: the rider's keys are those of the map, and
/// recorded games must replay them. How: a checkpoint after each step, a replay
/// of the recorded commands, and the screens in both languages and sizes.
#[test]
fn a_rider_walks_and_takes_the_wheel_by_keys() {
    let mut game = at_a_tandem(CampaignRules::default());
    let start = game.mission.clone();
    game.replay("$b$e$w$w..").unwrap();
    assert_eq!(game.mission.world.vehicle(1).unwrap().speed, 2);
    let before = game.mission.world.elapsed_moves();
    game.replay("$0").unwrap();
    assert!(game.commands().ends_with("$0"));
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.mission.world.rider());
    panel(&game, &[("계속 굴러갑니다", "The vehicle rolls on")]);
    let mut game = resume(&game);
    panel(&game, &[("이동키 걷기", "Arrows walk")]);
    for key in ['~', '[', '|', '>', '_'] {
        assert!(game.key(key).is_err(), "{key}");
    }
    game.replay("2").unwrap();
    assert_eq!(game.mission.world.vehicle(1).unwrap().speed, 2);
    let aboard = game.mission.world.boarded_vehicle().unwrap();
    assert!(aboard.occupies(game.mission.world.player()));
    assert!(!game.mission.world.at_controls());
    let mut game = resume(&game);
    // The road is out of reach while it rolls.
    game.replay("2").unwrap();
    panel(
        &game,
        &[("달리는 차량에서 내릴 수", "cannot leave a moving")],
    );
    game.replay("$").unwrap();
    panel(
        &game,
        &[("B 하차", "B exit"), ("$ / Esc 닫기", "$ / Esc back")],
    );
    assert!(game.key('w').is_err());
    panel(&game, &[("운전대로", "You need controls")]);
    game.replay("$.8").unwrap();
    assert!(game.mission.world.at_controls());
    game.replay("$").unwrap();
    panel(
        &game,
        &[
            ("B 운전대 잡기", "B take the wheel"),
            ("$ / Esc 닫기", "$ / Esc back"),
        ],
    );
    game.replay("b").unwrap();
    assert!(!game.mission.world.passenger_only());
    panel(&game, &[("조종간을 붙잡습니다", "take control")]);
    game.replay("$").unwrap();
    panel(
        &game,
        &[
            ("0 운전대 놓기", "0 let go"),
            ("$ / Esc 닫기", "$ / Esc back"),
        ],
    );
    game.replay("$").unwrap();
    let game = resume(&game);
    let mut again = Session::new(start);
    again.replay(game.commands()).unwrap();
    assert_eq!(crate::report(&again.mission), crate::report(&game.mission));
}

/// A campaign of 0.209.0 has no such key and no such text. Why: released
/// saves must replay unchanged.
#[test]
fn an_older_campaign_cannot_let_go() {
    let rules = CampaignRules::Wave(crt_core::Wave::of_release("0.209.0").unwrap());
    let mut game = at_a_tandem(rules);
    game.replay("$b$e").unwrap();
    game.replay("$").unwrap();
    assert!(game.key('0').is_err());
    let frame = View {
        language: Language::En,
        color: false,
    }
    .frame(&game, 80, 24);
    assert!(!frame.contains("let go"), "{frame}");
}
