use super::*;
use serde_json::json;
use std::fs;

fn border(name: &str, riding: bool) -> Session<'static> {
    border_with_passenger(name, riding, false)
}

fn border_with_passenger(name: &str, riding: bool, passenger: bool) -> Session<'static> {
    border_carrying(name, riding, passenger, json!([]))
}

fn border_carrying(
    name: &str,
    riding: bool,
    passenger: bool,
    items: serde_json::Value,
) -> Session<'static> {
    border_with(name, riding, passenger, false, items, Start::default())
}

fn border_with(
    name: &str,
    riding: bool,
    passenger: bool,
    locked: bool,
    items: serde_json::Value,
    start: Start,
) -> Session<'static> {
    let mut survivor = json!({"turn":43200,"player":{
        "id":1,"name":"Explorer","abs_pos":[-61,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000
    }});
    if items != json!([]) {
        survivor["player"]["worn"] = json!([{"typeid":"backpack"}]);
        survivor["player"]["inv"] = items;
    }
    if passenger {
        survivor["player"]["in_vehicle"] = json!(true);
        survivor["player"]["controlling_vehicle"] = json!(false);
    }
    if riding {
        survivor["player"]["skills"] = json!({"survival":4});
        survivor["active_monsters"] =
            json!([{"typeid":"mon_horse","pos_abs":[-60,-7,0],"hp":42,"friendly":-1}]);
    }
    imported_border(name, survivor, passenger.then_some(locked), start)
}

/// Two saved areas side by side, with a border at x 0. The bicycle under a
/// passenger may be locked.
fn imported_border(
    name: &str,
    survivor: serde_json::Value,
    bicycle: Option<bool>,
    start: Start,
) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-crossing-{name}-{}", std::process::id()));
    let path = dir.join("traveler.sav");
    fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    fs::create_dir_all(dir.join("maps/0.-1.0")).unwrap();
    fs::write(&path, format!("# version 30\n{survivor}")).unwrap();
    for x in -3i32..=0 {
        let mut cells = json!([{"version":30,"coordinates":[x*2,-1,0],"terrain":[["t_floor",144]]},
            {"version":30,"coordinates":[x*2+1,-1,0],"terrain":[["t_floor",144]]}]);
        if let Some(locked) = bicycle.filter(|_| x == -3) {
            cells[0]["vehicles"] = json!([{"type":"bicycle_electric","posx":11,"posy":5,"faceDir":0,
                "is_locked":locked,
                "parts":[{"id":"saddle_pedal","base":{"typeid":"saddle"},"mount_dx":0,"mount_dy":0,
                    "flags":1,"passenger_id":1}]}]);
        }
        fs::write(
            dir.join(format!("maps/{}.-1.0/{x}.-1.0.map", x.div_euclid(32))),
            cells.to_string(),
        )
        .unwrap();
    }
    for (x, label) in [(-1, "field"), (0, "house_01")] {
        let om = json!({"layers":vec![json!([[label,32400]]);21]});
        fs::write(dir.join(format!("o.{x}.-1")), format!("# version 30\n{om}")).unwrap();
    }
    let save = crt_core::BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    let save = imported_by(save.unwrap(), start.campaign_rules);
    imported_campaign(save, start)
}

/// A crossing is a single step between adjacent BN squares. The normal
/// guide must stop short of it, and the chart must follow both directions.
#[test]
fn bn_world_border_guide_and_signed_map_follow_the_active_area() {
    let mut s = border("walk", false);
    s.replay("g>").unwrap();
    assert_eq!(s.mission.world.player(), Point { x: 119, y: 65 });
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("[D] → BN 저장 구역", "[D] → Saved BN area")),
            "{screen}"
        );
    });
    s.replay("dm").unwrap();
    // The saved terrain id stays exact. Its label is inherited from the
    // common house definition and is what the character sees.
    let world = &s.mission.world;
    assert_eq!(
        s.mission
            .bn_world()
            .unwrap()
            .terrain_on_map(world.player(), world.map()),
        Some("house_01")
    );
    screens(&s, |_, screen| {
        assert!(screen.contains("house  (0,-7) Z+0"), "{screen}");
        assert!(screen.contains("A ← (0,65)  →  BN (-1,-7) Z+0"), "{screen}");
    });
    s.replay("ma").unwrap();
    screens(&s, |_, screen| {
        assert!(screen.contains("field  (-1,-7) Z+0"), "{screen}")
    });
}

/// A step into an ally that cannot make room does nothing, which looks like
/// a dead key unless the game says why. Put a turret beside the survivor,
/// then a turret and a chained body behind the border of the next area, and
/// walk into each. No time may pass, and the line must be BN's in both
/// languages.
#[test]
fn an_ally_that_stays_is_named_here_and_over_the_border() {
    let cannot = ["(을)를 옮길 수 없습니다.", "You can't displace your "];
    let no_room = ["(을)를 밀어낼 수 없습니다.", "You cannot move the "];
    for (name, over, ally, line) in [
        ("near", false, "mon_turret_light", cannot),
        ("over", true, "mon_turret_light", cannot),
        ("room", true, "mon_blood_sacrifice", no_room),
    ] {
        let at = if over { 0 } else { -60 };
        let survivor = json!({"turn":43200,"player":{
            "id":1,"name":"Explorer","abs_pos":[-61,-7,0],"str_max":8,"dex_max":8,"int_max":8,
            "per_max":8,"stamina":8000
        },"active_monsters":[{"typeid":ally,"pos_abs":[at,-7,0],"hp":5,"friendly":-1}]});
        let mut s = imported_border(name, survivor, None, Start::default());
        if over {
            // The guide would take the free row beside this one.
            s.replay(&"d".repeat(60)).unwrap();
            assert_eq!(s.mission.world.player(), Point { x: 119, y: 65 });
        }
        let before = (s.mission.world.player(), s.mission.world.elapsed_moves());
        s.key('d').unwrap();
        let after = (s.mission.world.player(), s.mission.world.elapsed_moves());
        assert_eq!(after, before, "{name}");
        screens(&s, |lang, screen| {
            assert!(
                screen.contains(lang.text(line[0], line[1])),
                "{name}: {screen}"
            );
        });
    }
}

/// Boarding cancels the old walking guide. The drive keys cross the same
/// saved border without implying that steering right moves east on foot.
#[test]
fn native_transport_vehicle_uses_the_current_lane_and_clears_the_walking_guide() {
    let mut s = border("drive", false);
    s.mission
        .world
        .spawn_vehicle(
            "bicycle_electric",
            Point { x: 59, y: 66 },
            Direction::East,
            100,
        )
        .unwrap();
    s.replay("g").unwrap();
    assert_eq!(s.guide_exit, Some(Direction::East));
    s.replay("$b$ew.").unwrap();
    assert!(!s.guide && s.guide_exit.is_none() && s.guide_stair.is_none());
    // A driver cannot start sleeping from the map.
    assert!(s.open_panel("sleep").is_err());
    s.replay(&".".repeat(59)).unwrap();
    assert_eq!(s.mission.world.active_zone(), "bn/0/-72/0");
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("직진 또는 후진", "Forward or reverse")),
            "{screen}"
        );
        assert!(screen.contains(lang.text("5 제동", "5 brake")), "{screen}");
    });
    s.replay("m").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("동서남북으로 직진 또는 후진", "Drive across saved borders")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("도보 A ←", "On foot A ←")),
            "{screen}"
        );
    });
}

/// Use the normal riding menu, walking guide and direction keys to verify
/// signed BN coordinates and the return road with both language settings.
#[test]
fn native_transport_rider_keeps_the_mount_and_correct_return_hint() {
    let mut s = border("ride", true);
    s.replay("_6mg>").unwrap();
    assert_eq!(s.mission.world.player(), Point { x: 119, y: 65 });
    s.replay("d").unwrap();
    assert!(s.mission.world.is_riding());
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("[A] ← BN 저장 구역", "[A] ← Saved BN area")),
            "{screen}"
        );
        assert!(screen.contains("house  (0,-7) Z+0"), "{screen}");
    });
    s.replay("a").unwrap();
    assert!(s.mission.world.is_riding());
    assert_eq!(s.mission.world.active_zone(), "valley");
    assert!(s.open_panel("sleep").is_err());
}

/// A native passenger must see how to get out at both terminal widths,
/// even on a seat which normally exposes the driving keys.
#[test]
fn native_boarding_passenger_has_exit_instead_of_driving_prompts() {
    let mut s = border_with(
        "passenger",
        false,
        true,
        false,
        json!([]),
        Start {
            campaign_rules: CampaignRules::pinned(),
            ..Default::default()
        },
    );
    assert!(s.mission.world.passenger_only());
    assert!(s.lists().any(|list| list.id == "sleep"));
    screens(&s, |lang, screen| {
        assert!(screen.contains(lang.text("동승", "Passenger")), "{screen}");
        assert!(screen.contains(lang.text("$B 하차", "$B exit")), "{screen}");
        assert!(!screen.contains(lang.text("5 제동", "5 brake")), "{screen}");
    });
    s.replay("$").unwrap();
    screens(&s, |lang, screen| {
        assert!(screen.contains(lang.text("B 하차", "B exit")), "{screen}");
        assert!(!screen.contains("W/S"), "{screen}");
    });
    s.replay("b").unwrap();
    assert!(s.mission.world.boarded_vehicle().is_none());
    assert!(!s.mission.world.passenger_only());
}

/// What: a locked native passenger at controls in the latest wave.
/// Why: `B` must exit instead of offering or attempting locked controls.
/// How: import a locked bicycle with the player on `saddle_pedal`, check both
/// languages/sizes show `B 하차`/`B exit`, then press `b` to leave.
#[test]
fn locked_native_passenger_has_exit_instead_of_take_wheel() {
    let mut s = border_with(
        "locked-passenger",
        false,
        true,
        true,
        json!([]),
        Start::default(),
    );
    assert!(s.mission.world.rider());
    assert!(s.mission.world.at_controls());
    assert!(!s.mission.world.can_take_wheel());
    s.replay("$").unwrap();
    screens(&s, |lang, screen| {
        assert!(screen.contains(lang.text("B 하차", "B exit")), "{screen}");
        assert!(
            !screen.contains(lang.text("운전대 잡기", "take the wheel")),
            "{screen}"
        );
    });
    s.replay("b").unwrap();
    assert!(s.mission.world.boarded_vehicle().is_none());
    assert!(!s.mission.world.passenger_only());
}

/// A burning fuse keeps the survivor in this area too. Walk to the border
/// with a lit stick: the step over it is refused and the row says why.
#[test]
fn a_border_step_says_that_a_fuse_holds_the_survivor() {
    let lit = json!([{"typeid":"dynamite_act","active":true,"charges":600}]);
    let mut s = border_carrying("fuse", false, false, lit);
    s.replay("g>").unwrap();
    let edge = s.mission.world.player();
    assert!(s.key('d').is_err());
    assert_eq!(s.mission.world.player(), edge);
    shows(&s, &[("폭발 전에는", "until the blast")]);
}

/// The imported world's pickup option is separate from each rule's t key.
/// Check the compact menu, save it open and replay a walk over a matching item.
#[test]
fn imported_pickup_switch_keeps_the_rules_and_the_original_start() {
    use crate::client::tests::assert_same;
    use crate::controls::{
        gear_testing::{check_frames, reload},
        panels::tests::replayed,
    };
    use crate::mission::PickupMode;

    for pickup in [PickupMode::Manual, PickupMode::Automatic] {
        let mut game = border_with(
            "pickup",
            false,
            false,
            false,
            json!([{"typeid":"rag"}]),
            Start {
                pickup,
                ..Default::default()
            },
        );
        let world = &game.mission.world;
        let at = world.player();
        let rag = world
            .instances()
            .find(|it| world.item_id(it.kind) == "rag")
            .unwrap()
            .id;
        game.replay(&format!(";{rag}.")).unwrap();
        assert_eq!(game.mission.world.instance(rag).unwrap().position, Some(at));
        game.open_panel("pickup-rules").unwrap();
        let check = |game: &Session, ko, en| {
            check_frames(game, |lang| vec![lang.text(ko, en).into()]);
        };
        if pickup == PickupMode::Automatic {
            check(
                &game,
                "자동 줍기 켜짐 · 모든 물품",
                "Auto pickup ON · all items",
            );
            game.key('o').unwrap();
        }
        check(&game, "자동 줍기 꺼짐", "Auto pickup OFF");
        game.key('a').unwrap();
        game.type_text("rag").unwrap();
        game.key('\n').unwrap();
        check(&game, "자동 줍기 꺼짐", "Auto pickup OFF");
        game.key('o').unwrap();
        check(&game, "포함 규칙 적용", "included items");
        game.key('t').unwrap();
        assert!(game.mission.world.auto_pickup_enabled());
        assert!(!game.mission.world.pickup_rules()[0].enabled);
        if pickup == PickupMode::Manual {
            check(&game, "포함 규칙 없음", "no include rules");
        } else {
            check(&game, "모든 물품", "all items");
        }
        game.key('t').unwrap();
        game.key('m').unwrap();
        check(&game, "포함 규칙 없음", "no include rules");
        game.key('m').unwrap();
        let mut restored = reload(&game);
        assert_same(&game, &restored, "imported pickup manager");
        assert_eq!(PickupMode::of(&restored.mission.world), pickup);
        check(&restored, "포함 규칙 적용", "included items");
        restored.key('\u{1b}').unwrap();
        restored.key('a').unwrap();
        restored.key('d').unwrap();
        assert_eq!(restored.mission.world.player(), at);
        assert_eq!(restored.mission.world.instance(rag).unwrap().position, None);
        assert_same(&replayed(&restored), &restored, "pickup after import");
    }
}
