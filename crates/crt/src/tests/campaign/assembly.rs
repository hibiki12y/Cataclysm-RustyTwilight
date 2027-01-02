//! Reclaim parts in a real campaign and exercise both checkpoint boundaries.
use super::*;
use crt_core::character::CharacterOptions;

/// A mechanic salvages both ends of a bicycle and welds the two reclaimed
/// frames. Reload mid-entry, finish the bike, then reload folded and ride.
#[test]
fn mechanic_can_rebuild_a_foldable_bicycle_and_ride_after_loading() {
    let (data, maps) = checkout();
    let character = CharacterOptions {
        profession: "mechanic".into(),
        skills: [("fabrication".into(), 2)].into(),
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        campaign_rules: crate::mission::CampaignRules::pinned(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        injury_start: Some(crate::mission::InjuryStart::default()),
        character: Some(&character),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    assert_eq!(game.mission.world.vehicle(1).unwrap().prototype, "bicycle");
    assert!(game.mission.world.initial_frames().is_empty());
    // Stop beside the parked bicycle: a further step west would get on it.
    game.replay("aeddvawssssssssssss1a3@cx1a").unwrap();
    game.replay("$x11.$x10.$x9.$x8.$x7.$x6.$x5.$x4.$x2.")
        .unwrap();
    game.replay("+/foldframe..+/foldframe..$n1s.$]h1d/folding_fr")
        .unwrap();
    let mut game = resume(&game);
    assert!(game.vehicle.editing);
    assert_eq!(game.vehicle.part, "folding_fr");
    assert_eq!(game.vehicle.direction, Some('d'));
    game.replay("ame..$]i1/saddle_pedal..$]i1/foot_pedals..")
        .unwrap();
    game.replay("$]i1/wheel_mount_light..$]i1/wheel_bicycle_rear..")
        .unwrap();
    game.replay("$]i2/wheel_mount_light_steerable..$]i2/wheel_bicycle..")
        .unwrap();
    let chassis = game.mission.world.vehicle(2).unwrap().clone();
    assert_eq!(chassis.parts.len(), 8);
    assert!(game.mission.world.initial_frames().is_empty());
    game.replay("$]z.$v").unwrap();
    let mut game = resume(&game);
    let w = &game.mission.world;
    let (v, item) = w.folded_vehicles().next().unwrap();
    assert_eq!(v.id, chassis.id);
    assert_eq!(w.dimensions(item), (14_416_000, 14_250));
    game.replay("s.$]b$ew5$e$b").unwrap();
    let game = resume(&game);
    let w = &game.mission.world;
    assert!(w.boarded_vehicle().is_none());
    assert!(w.instance(item.id).is_none());
    assert_eq!(w.vehicle(2).unwrap().parts, chassis.parts);
    assert_eq!(
        w.vehicle(2).unwrap().origin,
        chassis.origin.neighbor(Direction::East).unwrap()
    );
}

/// Reachable fresh `unfold_vehicle` items dropped on the ground (such as a
/// cyclist's or paperboy's starting `folding_bicycle`) must appear in `$` -> `V`
/// in both EN and KO and unfold cleanly onto an adjacent square without
/// duplicating vehicles that are already folded in-world.
/// Why: GH-581 reported that `folded_vehicles()` omitted fresh deployables,
/// leaving ground folding bicycles with no UI unfold path.
/// How: start `cyclist` and `paperboy` campaigns on seed 42, open `$v`, assert
/// the dropped item is listed and unfolds cleanly, verify reload/replay parity,
/// then refold and confirm no duplicate entry appears.
#[test]
fn cyclist_and_paperboy_can_unfold_ground_folding_bicycle_via_vehicle_menu() {
    let (data, maps) = checkout();
    for profession in ["cyclist", "paperboy"] {
        let character = CharacterOptions {
            profession: profession.into(),
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            campaign_rules: crate::mission::CampaignRules::default(),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            combat: true,
            ranged: true,
            injury_start: Some(crate::mission::InjuryStart::default()),
            character: Some(&character),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        let here = game.mission.world.player();
        let bike_item = game
            .mission
            .world
            .instances()
            .find(|it| game.mission.world.item_id(it.kind) == "folding_bicycle")
            .unwrap_or_else(|| panic!("{profession} missing folding_bicycle"));
        assert_eq!(bike_item.position, Some(here), "{profession}");
        let vehicles_before = game.mission.world.vehicles().count();

        game.replay("$v").unwrap();
        let info = game.vehicle_info();
        let folded = info["folded"].as_array().expect("folded array");
        assert_eq!(folded.len(), 1, "{profession}: {info}");
        assert_eq!(folded[0]["item"].as_u64(), Some(bike_item.id));
        for lang in [crate::view::Language::En, crate::view::Language::Ko] {
            let screen = crate::view::View {
                language: lang,
                color: false,
            }
            .frame(&game, 80, 24);
            let name = lang.item_name_of(&game.mission.world, bike_item.kind);
            assert!(
                screen.contains(name),
                "{profession} {lang:?} missing {name:?}:\n{screen}"
            );
            assert!(
                !screen.contains(lang.text(
                    "주변에 접은 차량이 없습니다.",
                    "No folded vehicle in reach."
                )),
                "{profession} {lang:?}:\n{screen}"
            );
        }

        // Pick an open adjacent square and unfold onto it.
        let (dir_key, at) = [
            ('w', Direction::North),
            ('s', Direction::South),
            ('a', Direction::West),
            ('d', Direction::East),
        ]
        .into_iter()
        .filter_map(|(k, d)| Some((k, here.neighbor(d)?)))
        .find(|&(_, p)| {
            game.mission
                .world
                .clone()
                .unfold_item(bike_item.id, p)
                .is_ok()
        })
        .unwrap_or_else(|| panic!("{profession} has no open adjacent square to unfold"));
        game.replay(&format!("{dir_key}.")).unwrap();
        let w = &game.mission.world;
        assert!(w.instance(bike_item.id).is_none(), "{profession}");
        assert_eq!(w.vehicles().count(), vehicles_before + 1, "{profession}");
        let spawned = w
            .vehicles()
            .find(|v| v.prototype == "bicycle")
            .unwrap_or_else(|| panic!("{profession} missing unfolded bicycle"));
        assert_eq!(spawned.origin, at);
        assert_eq!(w.elapsed_moves(), 500, "{profession}");

        let reloaded = resume(&game);
        assert_eq!(reloaded.mission.world.elapsed_moves(), 500);
        assert_eq!(
            reloaded.mission.world.vehicles().count(),
            vehicles_before + 1
        );

        let mut replayed = Session::new(start.build(data, Some(maps)).unwrap());
        replayed.replay(game.commands()).unwrap();
        assert_eq!(
            replayed.mission.world.vehicles().count(),
            vehicles_before + 1
        );
        assert_eq!(replayed.mission.world.elapsed_moves(), 500);

        // Refolding must list the bike once (via folded_vehicles, not twice).
        if profession == "cyclist" {
            game.replay("$]z.$v").unwrap();
            let info = game.vehicle_info();
            assert_eq!(info["folded"].as_array().unwrap().len(), 1, "{info}");
        }
    }

    // An out-of-reach folding_bicycle must not be offered in `$v`.
    let mut far = Session::new(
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
    let player = far.mission.world.player();
    let far_pos = crt_core::Point {
        x: player.x + 5,
        y: player.y,
    };
    far.mission
        .world
        .place_single_by_id(far_pos, "folding_bicycle")
        .unwrap();
    far.replay("$v").unwrap();
    assert!(
        far.vehicle_info()["folded"].as_array().unwrap().is_empty(),
        "out-of-reach folding_bicycle must not be listed"
    );
}
