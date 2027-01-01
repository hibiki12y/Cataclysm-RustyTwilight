//! The names of vehicles from a world of BN, which saves `vehicle::name`.
use serde_json::json;

use super::open_vessel::{holding_beside, press, reloaded, replays};
use super::*;
use crate::translate::Tongue;

/// Vehicles on four sides of a survivor: the name of the model, a name from
/// a player, one with codes and too long, and none.
fn parked() -> Session<'static> {
    let long = format!("<color_red>V</color>an\u{202e} {}", "x".repeat(150));
    let car = |kind: &str, name: Option<&str>, x: u8, y: u8| {
        json!({"type":kind,"name":name,"posx":x,"posy":y,"faceDir":0,"parts":[
            {"id":"frame_vertical","mount_dx":0,"mount_dy":0,"base":{"typeid":"frame"}},
            {"id":"fridgetank","mount_dx":0,"mount_dy":0,"base":{"typeid":"fridgetank"}}]})
    };
    let cars = json!([
        car("bicycle", Some("Bicycle"), 6, 5),
        car("bicycle", Some("Old Nag"), 4, 5),
        car("none", Some(&long), 5, 4),
        car("none", None, 5, 6),
    ]);
    holding_beside("glass", "wine_noir", 10, cars)
}

/// BN shows the saved name everywhere. Name each vehicle in every language,
/// also in a Korean terminal without files, and read the text of a fight.
/// A name with codes loses them and ends where a typed name would end.
#[test]
fn a_vehicle_from_a_save_keeps_its_name() {
    let game = parked();
    let world = &game.mission.world;
    let van = format!("Van {}", "x".repeat(95));
    let names = |lang: Language| -> Vec<String> {
        let all = world.vehicles();
        all.map(|v| lang.vehicle_name(world, v).into_owned())
            .collect()
    };
    assert_eq!(
        names(Language::En),
        ["Bicycle", "Old Nag", &van, "Custom vehicle"]
    );
    for lang in [Language::Ko, Tongue::bundled_korean()] {
        assert_eq!(names(lang), ["자전거", "Old Nag", &van, "조립 차량"]);
        let part = lang.vehicle_part_name(world, "fridgetank");
        assert_eq!(part, "냉장 탱크 (60L)");
    }
    let (language, color) = (Language::En, false);
    let view = View { language, color };
    let who = crt_core::Combatant::Vehicle(2);
    assert_eq!(view.actor(&game.mission, &who), "Old Nag");
}

/// The list of things on a square shows the name, and the filter finds it. Older
/// saves can hold a filter with the name of the model, which was shown before,
/// so that must still find the row. Load the save with each filter in use.
#[test]
fn the_list_finds_a_vehicle_by_both_names() {
    for (wanted, found) in [
        ("old nag", true),
        ("bicycle", true),
        ("자전거", true),
        ("tractor", false),
    ] {
        let mut game = parked();
        press(&mut game, "`h\n");
        press(&mut game, &format!("/{wanted}\n"));
        let game = reloaded(&game);
        for lang in [Language::Ko, Language::En] {
            let screen = sized_frame(&game, lang, 80, 24);
            assert_eq!(screen.contains("Old Nag"), found, "{wanted}: {screen}");
        }
        replays(&game, parked());
    }
}

/// A mod can omit a model's name or leave only whitespace. Inspect both
/// carts and a named one to catch raw prototype ids without renaming models.
#[test]
fn inspecting_an_unnamed_vehicle_keeps_its_prototype_private() {
    let mounts = json!([{"x":0,"y":0,"part":"frame"}]);
    let cars = crt_core::vehicles::VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"frame","item":"frame","durability":40},
            {"type":"vehicle","id":"cart_missing","parts":mounts},
            {"type":"vehicle","id":"cart_blank","name":"   ","parts":mounts},
            {"type":"vehicle","id":"cart_named","name":"Field cart","parts":mounts}
        ])
        .to_string(),
    )
    .unwrap();
    let mut mission = campaign(None).mission;
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":vec![".".repeat(16);16], "fill_ter":"t_pavement"
    }))
    .unwrap();
    let map = spec.build(&populated_catalog().0).unwrap();
    let mut world = World::new(map, Point { x: 8, y: 8 }).unwrap();
    world
        .enable_vehicles(&cars, mission.calendar().unwrap())
        .unwrap();
    let carts = [("cart_missing", 7), ("cart_blank", 8), ("cart_named", 9)];
    for (model, x) in carts {
        world
            .spawn_vehicle(model, Point { x, y: 7 }, Direction::East, 0)
            .unwrap();
    }
    mission.world = world;
    for language in [Language::En, Language::Ko, Tongue::bundled_korean()] {
        let view = View {
            language,
            color: false,
        };
        for (model, x) in carts {
            let label = view.inspect(&mission, Point { x, y: 7 });
            let expected = if model == "cart_named" {
                "Field cart"
            } else {
                language.text("이름 없는 차량", "Unnamed vehicle")
            };
            assert!(
                label.contains(expected) && !label.contains(model),
                "{label}"
            );
        }
    }
}
