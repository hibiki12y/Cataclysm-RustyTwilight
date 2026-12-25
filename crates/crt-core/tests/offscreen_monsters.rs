//! Monsters on floors that the survivor has left walk and fight, within a
//! fixed budget of seconds, and a long wait gives the same result as short
//! ones.
use crt_core::{
    character::CharacterProfile, Action, Calendar, Catalog, Direction, MapSpec, Point, Survivor,
    Wave, World, OFFSCREEN_MONSTERS, OFFSCREEN_TURNS, OFFSCREEN_ZONES,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let beast = |id: &str, faction: &str, extra: Value| {
            let mut row = json!({
                "type":"MONSTER","id":id,"default_faction":faction,"hp":40,"speed":100,
                "attack_cost":100,"aggression":100,"morale":100,"vision_day":40,
                "vision_night":40,"melee_skill":50,"melee_dice":5,"melee_dice_sides":1,
                "volume":"62500 ml","flags":["SEES"]
            });
            for (key, value) in extra.as_object().unwrap() {
                row[key] = value.clone();
            }
            row
        };
        let things = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,
                "flags":["TRANSPARENT"]},
            {"type":"MONSTER_FACTION","name":"","by_mood":""},
            {"type":"MONSTER_FACTION","name":"haters","hate":"prey"},
            {"type":"MONSTER_FACTION","name":"herbivore"},
            {"type":"skill","id":"survival","name":"survival","description":"survival"},
            {"type":"COMESTIBLE","id":"cattlefodder","name":"fodder","weight":"100 g",
                "volume":"100 ml","use_action":["PETFOOD"],"petfood":["CATTLEFOOD"],
                "comestible_type":"FOOD","calories":100,"fun":0,"quench":0,"charges":1},
            beast("hunter", "haters", json!({})),
            beast("walker", "haters", json!({})),
            beast("prey", "prey", json!({"melee_dice":0,"flags":["SEES","IMMOBILE"]})),
            beast("horse", "herbivore", json!({
                "weight":"750 kg","volume":"550 L","aggro_character":false,"melee_dice":0,
                "flags":["SEES","PET_MOUNTABLE"],
                "petfood":{"food":["CATTLEFOOD"]}
            })),
        ]);
        Catalog::from_json(&things.to_string()).unwrap()
    })
}

const WIDTH: usize = 40;

fn plain() -> MapSpec {
    let rows = vec![".".repeat(WIDTH); 5];
    serde_json::from_value(json!({"rows":rows,"fill_ter":"t_floor","terrain":{}})).unwrap()
}

fn room(monsters: &[(&str, u16, u16)]) -> World<'static> {
    let mut w = World::new(plain().build(data()).unwrap(), at(0, 0)).unwrap();
    for &(id, x, y) in monsters {
        w.spawn_monster(at(x, y), id).unwrap();
    }
    w
}

fn campaign(wave: Option<Wave>, monsters: &[(&str, u16, u16)]) -> World<'static> {
    let mut w = World::new(plain().build(data()).unwrap(), at(0, 0)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(data())).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_lifecycle(42).unwrap();
    for &(id, x, y) in monsters {
        w.spawn_monster(at(x, y), id).unwrap();
    }
    w
}

const FIGHT: &[(&str, u16, u16)] = &[("hunter", 10, 2), ("prey", 20, 2), ("walker", 30, 2)];

fn floor(z: i8) -> String {
    format!("level/0/0/-{z}")
}

fn go(w: &mut World<'static>, to: &str, monsters: &[(&str, u16, u16)]) {
    w.enter_zone_at(to, Some(room(monsters)), at(0, 0)).unwrap();
}

/// The survivor leaves the fight on the ground floor for the basement.
fn left_behind(wave: Option<Wave>) -> World<'static> {
    let mut w = campaign(wave, FIGHT);
    go(&mut w, &floor(1), &[]);
    w
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(w: &World<'_>) -> World<'static> {
    let mut start = campaign(Some(Wave::CURRENT), FIGHT);
    start
        .restore_snapshot(&serde_json::from_value(save(w)).unwrap(), |_| Ok(room(&[])))
        .unwrap();
    assert_eq!(save(&start), save(w));
    start
}

/// The parked monsters of a zone as (x, y, hp) rows of the save.
fn parked(w: &World<'_>, id: &str) -> Vec<(u64, u64, u64)> {
    let areas = save(w)["zones"].clone();
    let area = areas
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id)
        .unwrap();
    area["monsters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["position"]["x"].as_u64().unwrap(),
                m["position"]["y"].as_u64().unwrap(),
                m["hp"].as_u64().unwrap(),
            )
        })
        .collect()
}

fn wait(w: &mut World<'_>, seconds: u32) {
    w.advance_time(seconds * 100).unwrap();
}

/// The hunters that were left walk to the prey and kill it while the survivor
/// waits below. The result is there on the return: a corpse, and no kill for
/// the survivor.
#[test]
fn enemies_on_a_left_floor_walk_and_fight() {
    let mut w = left_behind(Some(Wave::CURRENT));
    let before = parked(&w, "valley");
    wait(&mut w, 60);
    let after = parked(&w, "valley");
    assert_eq!(after.len(), 2, "{after:?}");
    assert_ne!(before, after);
    assert_eq!(w.kills(), 0);
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.monsters().len(), 2);
    assert_eq!(w.corpses().count(), 1);
}

/// One wait of five minutes, three hundred waits of one second and a game
/// that is saved and resumed on the way all end in the same save.
#[test]
fn a_long_wait_equals_short_ones_and_resumes() {
    let new = || left_behind(Some(Wave::CURRENT));
    let (mut long, mut short, mut cut) = (new(), new(), new());
    wait(&mut long, 300);
    for _ in 0..300 {
        short.apply(Action::Wait);
    }
    for part in [7, 13, 1, 79, 200] {
        wait(&mut cut, part);
        cut = resume(&cut);
    }
    assert_eq!(parked(&long, "valley"), parked(&short, "valley"));
    assert_eq!(parked(&long, "valley"), parked(&cut, "valley"));
    for key in ["zones", "lifecycle"] {
        assert_eq!(save(&long)[key], save(&cut)[key], "{key}");
        assert_eq!(save(&long)[key], save(&short)[key], "{key}");
    }
}

/// A place runs for its budget of seconds only. A day of waiting does no more
/// than two minutes, and the clock is gone from the save then.
#[test]
fn a_long_wait_runs_no_more_than_the_budget() {
    assert_eq!(
        (OFFSCREEN_ZONES, OFFSCREEN_MONSTERS, OFFSCREEN_TURNS),
        (4, 16, 120)
    );
    let lone: &[_] = &[("walker", 20, 2)];
    let mut short = campaign(Some(Wave::CURRENT), lone);
    go(&mut short, &floor(1), &[]);
    let mut long = short.clone();
    wait(&mut short, OFFSCREEN_TURNS - 1);
    assert_eq!(short.offscreen_turns_left("valley"), Some(1));
    wait(&mut short, 1);
    assert_eq!(short.offscreen_turns_left("valley"), None);
    wait(&mut long, 86_400);
    assert_eq!(parked(&long, "valley"), parked(&short, "valley"));
    assert!(save(&long)["lifecycle"]["offscreen"].is_null());
}

/// Six floors are left one after another. Only the four nearest to the last
/// one get seconds.
#[test]
fn only_the_nearest_places_run() {
    let mut w = campaign(Some(Wave::CURRENT), &[("walker", 20, 2)]);
    for z in 1..=6 {
        go(&mut w, &floor(z), &[("walker", 20, 2)]);
    }
    let ids = |z| if z == 0 { "valley".into() } else { floor(z) };
    let left = |w: &World<'_>| {
        (0..6)
            .map(|z| w.offscreen_turns_left(&ids(z)))
            .collect::<Vec<_>>()
    };
    let full = Some(OFFSCREEN_TURNS);
    assert_eq!(left(&w), vec![full; 6]);
    wait(&mut w, 10);
    let run = Some(OFFSCREEN_TURNS - 10);
    assert_eq!(left(&w), [full, full, run, run, run, run]);
}

/// Of twenty monsters in a place the sixteen oldest walk. With one turn in ten
/// for a stumble, two minutes move every one of them, and none of the others.
#[test]
fn only_sixteen_monsters_of_a_place_act() {
    let crowd: Vec<_> = (0..20)
        .map(|i| ("walker", 2 + 2 * (i % 10), 1 + 2 * (i / 10)))
        .collect();
    let mut w = campaign(Some(Wave::CURRENT), &crowd);
    go(&mut w, &floor(1), &[]);
    let before = parked(&w, "valley");
    wait(&mut w, OFFSCREEN_TURNS);
    let after = parked(&w, "valley");
    let moved: Vec<bool> = before.iter().zip(&after).map(|(a, b)| a != b).collect();
    assert_eq!(moved[OFFSCREEN_MONSTERS..], [false; 4], "{after:?}");
    assert!(moved[..OFFSCREEN_MONSTERS].iter().filter(|&&m| m).count() >= 14);
}

/// A campaign from before this rule keeps its left floors still, and its save
/// has nothing new.
#[test]
fn an_old_campaign_leaves_the_floor_still() {
    let mut w = left_behind(None);
    let before = parked(&w, "valley");
    wait(&mut w, 300);
    assert_eq!(parked(&w, "valley"), before);
    assert!(save(&w)["lifecycle"]["offscreen"].is_null());
    assert_eq!(w.offscreen_turns_left("valley"), None);
}

fn riding_below(valley: &[(&str, u16, u16)]) -> World<'static> {
    let mut w = room(valley);
    w.enable_wave(Wave::CURRENT).unwrap();
    let survivor = Survivor::new(data());
    w.set_survivor(survivor).unwrap();
    let mut profile = CharacterProfile::valley(survivor, 0);
    profile.skills.insert("survival".into(), 4);
    w.enable_training(&profile).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_lifecycle(42).unwrap();
    let calendar = Calendar::new(0, 12, 30).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_environment(calendar, 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.enable_animal_mounts(175).unwrap();
    w.enable_animal_care().unwrap();
    let fodder = data().item_kind("cattlefodder").unwrap();
    w.give_starting_item(fodder).unwrap();
    go(&mut w, &floor(1), &[("horse", 1, 0)]);
    w.feed_animal(Direction::East).unwrap();
    w.mount_animal(Direction::East).unwrap();
    assert!(w.is_riding());
    w
}

/// While the survivor rides mount slot 0 on the active floor, parked-floor
/// monsters in slot 0 must neither freeze nor dismount the survivor when slain.
#[test]
fn riding_slot_zero_does_not_freeze_or_dismount_from_a_parked_slot_zero() {
    // Parked slot 0 is the hunter: it must still walk and kill the prey.
    let mut hunting = riding_below(&[("hunter", 10, 2), ("prey", 13, 2)]);
    wait(&mut hunting, 60);
    assert_eq!(parked(&hunting, "valley").len(), 1);
    assert!(hunting.is_riding());

    // Parked slot 0 is the prey: when slain, it must not dismount the survivor.
    let mut dying = riding_below(&[("prey", 12, 2), ("hunter", 10, 2)]);
    wait(&mut dying, 60);
    assert_eq!(parked(&dying, "valley").len(), 1);
    assert!(dying.is_riding());
}
