mod monitors;
mod notes;
mod overmap;
mod travel;
mod windows;
mod worlds;

use super::*;
use crate::checkpoint;
use crt_core::{overmap::Overmap, FieldKind, Point};
use std::path::Path;

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (mut data, maps) = Catalog::load_with_start_maps(&root).unwrap();
        data.enable_implant_rules();
        (data, maps)
    })
}

fn play(scenario: &str, profession: &str) -> Session<'static> {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("이현".into()),
        scenario: scenario.into(),
        profession: profession.into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    Session::new(start(data, 42, &options).build(data, Some(maps)).unwrap())
}

fn round_trip(game: &mut Session<'_>) {
    let (data, maps) = checkout();
    for advance in [false, true] {
        if advance {
            game.key('.').unwrap();
        }
        let bytes = checkpoint::encode(data, game).unwrap();
        let loaded = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert_eq!(loaded.commands(), game.commands());
        assert!(checkpoint::encode(data, &loaded).unwrap() == bytes);
    }
}

/// What: a new game of every profession opens again and stays the same, also
/// after a turn. Why: opening a save builds the start anew from the seed, which
/// must put every round, part and drink where it was. How: start each one in
/// its first scenario and load it twice. No loose gun may lose its stats to the
/// parts that BN fits to it. Gear without room always has a message.
#[test]
fn a_new_game_of_every_profession_opens_again() {
    let (data, _) = checkout();
    let characters = data.character_catalog().unwrap();
    let jobs: Vec<_> = characters.professions.keys().collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let wrong = std::sync::Mutex::new(Vec::new());
    let check = |job: &str| {
        let mut scenes = characters.scenarios_in_order();
        let scene = scenes.find(|s| s.selectable(data) && characters.permits(&s.id, job));
        let Some(scene) = scene else { return };
        let mut game = play(&scene.id, job);
        assert!(game.initial.packed_start());
        let world = &game.mission.world;
        let left = game.mission.tumbled();
        let told = crate::view::messages::tumbled(&game.mission);
        assert_eq!(told.is_none(), left.is_empty(), "{job}: {left:?}");
        for it in world.instances() {
            let bare = data.gun_stats(it.kind).is_some() && world.fitted_gun_stats(it.id).is_none();
            assert!(!bare, "{} has bad parts", world.item_id(it.kind));
        }
        round_trip(&mut game);
    };
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| loop {
                let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(job) = jobs.get(n) else { break };
                let run = std::panic::AssertUnwindSafe(|| check(job));
                if std::panic::catch_unwind(run).is_err() {
                    wrong.lock().unwrap().push(job.as_str());
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// BN fills the Survivor's default bottle. Drink once through the command
/// log and reload to ensure the same vessel still holds a second serving.
#[test]
fn survivor_keeps_a_second_serving_of_clean_water() {
    let (data, maps) = checkout();
    for seed in [42, 127] {
        let options = CharacterOptions {
            location: Some("sloc_shelter".into()),
            map_start: true,
            ..Default::default()
        };
        let mut game = Session::new(start(data, seed, &options).build(data, Some(maps)).unwrap());
        let world = &game.mission.world;
        let bottle = world
            .instances()
            .find(|item| item.position.is_none() && world.item_id(item.kind) == "bottle_plastic")
            .unwrap();
        let water = world.contents(bottle.id).unwrap();
        assert_eq!(world.item_id(water.kind), "water_clean");
        assert_eq!(water.charges, 2);
        assert_eq!(world.dimensions(bottle).0, 513_000);

        game.replay(&format!(";{}!.", bottle.id)).unwrap();
        let bytes = checkpoint::encode(data, &game).unwrap();
        let loaded = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        for session in [&game, &loaded] {
            let world = &session.mission.world;
            let left = world.contents(bottle.id).unwrap();
            assert_eq!((left.id, left.charges), (water.id, 1));
            assert_eq!(world.food(bottle.id).unwrap().portions, 1);
            assert_eq!(
                world.dimensions(world.instance(bottle.id).unwrap()).0,
                263_000
            );
        }
    }
}

/// Enter a multi-storey resort with a profession team. The HUD, regional
/// map and public lobby should agree with the name chosen in the editor.
#[test]
fn resort_start_uses_the_selected_name_on_every_map() {
    use crate::{client::status::Status, view::snapshot::Snapshot};
    let (data, _) = checkout();
    let creator = Creator::new(data, &mut Languages::new(Path::new(""), None)).unwrap();
    let mut game = play("presort", "frat");
    let survivor = creator.survivor(game.mission.character_options().unwrap());
    let run = creation::RunInfo::new(&game, &survivor, [creator.ko, creator.en]);
    let [x, y, z] = game.mission.world.scenario_origin().unwrap();
    assert_eq!(z, 1);
    assert!(run.place.ko.ends_with(&format!(" ({x},{y}) Z+1")));
    assert!(run.place.en.ends_with(&format!(" ({x},{y}) Z+1")));
    assert_eq!(
        game.mission
            .world
            .npcs()
            .filter(|n| n.faction == "your_followers")
            .count(),
        2
    );
    game.key('m').unwrap();
    for lang in [creator.ko, creator.en] {
        let catalog: serde_json::Value = serde_json::from_str(creator.catalog(lang)).unwrap();
        let scenarios = catalog["scenarios"].as_array().unwrap();
        let scenario = |id: &str| scenarios.iter().find(|s| s["id"] == id).unwrap();
        let locations = scenario("surrounded")["locations"].as_array().unwrap();
        assert_eq!(locations.iter().filter(|s| *s == "sloc_school").count(), 1);
        let slots = scenario("surrounded")["weighted_locations"]
            .as_array()
            .unwrap();
        assert_eq!(slots.iter().filter(|s| *s == "sloc_school").count(), 2);
        let condition = lang.text("추가 생존자 없음", "No extra survivor");
        assert!(scenario("presort")["conditions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == condition));
        let snapshot = Snapshot::new(&game, Status::default(), lang);
        let place = snapshot.hud.place.unwrap();
        let name = place.label.as_str();
        assert_eq!([place.x, place.y], [x, y]);
        assert!(!matches!(name, "미확인" | "Unknown"));
        assert_eq!(
            if lang == creator.ko {
                &run.place.ko
            } else {
                &run.place.en
            },
            &format!("{name} ({x},{y}) Z+1")
        );
        let map = snapshot.overmap_mini.unwrap();
        let here = map.tiles.iter().find(|tile| tile.here).unwrap();
        assert_eq!(here.label.as_deref(), Some(name));
        assert_eq!(map.tiles.iter().filter(|t| t.here).count(), 1);
    }
}

/// Open the live sheet before taking a turn. The HUD supplies wounds,
/// and the sheet supplies timed effects and the same localized profession
/// benefits and addictions that the player saw when choosing a job.
#[test]
fn character_sheet_reports_scenario_wounds_and_profession_effects() {
    use crate::{client::status::Status, view::snapshot::Snapshot};

    let (data, _) = checkout();
    let creator = Creator::new(data, &mut Languages::new(Path::new(""), None)).unwrap();
    let mut starts = [
        play("infected", "tweaker"),
        play("infected", "game_master"),
        play("bad_day", "clown"),
        play("player_feral", "prof_feral_unemployed"),
        play("heli_crash", "assassin"),
    ];
    for game in &mut starts {
        game.key('%').unwrap();
    }
    for lang in [creator.ko, creator.en] {
        let catalog: serde_json::Value = serde_json::from_str(creator.catalog(lang)).unwrap();
        let jobs = catalog["professions"].as_array().unwrap();
        let job = |id: &str| jobs.iter().find(|j| j["id"] == id).unwrap();
        let screen = |game: &Session<'_>| Snapshot::new(game, Status::default(), lang);
        let infected = screen(&starts[0]);
        assert_eq!(infected.hud.limbs.iter().filter(|p| p.infected).count(), 1);
        let sheet = infected.character_sheet.unwrap();
        let drug = lang.text("암페타민", "amphetamine");
        assert_eq!(job("tweaker")["addictions"][0], format!("{drug} 30"));
        assert!(sheet.effects.iter().any(|e| e.name.contains(drug)
            && e.intensity == 30
            && e.duration.as_deref() == Some(lang.text("1시간 동안 금단 억제", "Sated for 1h"))));

        let master = screen(&starts[1]).character_sheet.unwrap();
        assert_eq!(job("game_master")["perks"][0], master.perks[0]);
        assert!(master.perks[0].contains(lang.text("던전마스터", "Dungeon Master")));
        assert!(master.perks[0].contains(lang.text("추가 시간", "no extra time")));
        let bad_day = screen(&starts[2]);
        let drunk = bad_day.hud.needs_status.unwrap().drunk_label.unwrap();
        let sheet = bad_day.character_sheet.unwrap();
        assert!(sheet.effects.iter().any(|e| e.name == drunk));
        assert!(sheet.morale_causes.iter().any(|row| row.points < 0));
        let feral = screen(&starts[3]).character_sheet.unwrap();
        assert!(feral
            .effects
            .iter()
            .any(|e| e.name == lang.text("심신 통제", "Lucidity")
                && e.duration.as_deref() == Some(lang.text("72시간", "72h"))));
        assert!(screen(&starts[4]).hud.limbs.iter().any(|p| p.hp < p.max_hp));
    }
    for game in starts {
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        assert!(game.commands().is_empty());
    }
}

/// Use a purchased power bank and a faulty implant. The same rules
/// price the preview and the saved inventory. No surgery kit is added.
#[test]
fn character_bionics_are_purchased_and_installed_once() {
    let (data, maps) = checkout();
    let c = data.character_catalog().unwrap();
    let mut o = CharacterOptions {
        name: Some("Dana".into()),
        map_start: true,
        height_cm: Some(165),
        bionics: vec!["bio_power_storage".into(), "bio_ankles".into()],
        ..Default::default()
    };
    let preview = c.preview(data, &o, 42).unwrap();
    assert_eq!((preview.advantages, preview.disadvantages), (1, 1));
    assert_eq!(preview.profile.points.skills, 8);
    assert!(!c.available_bionics(data, &o).contains(&"bio_power_storage"));
    let mut game = Session::new(start(data, 42, &o).build(data, Some(maps)).unwrap());
    assert_eq!(game.mission.world.installed_bionics().count(), 2);
    let shown = creation::preview(data, &c, Language::En, &o, &preview);
    assert_eq!(shown["power_j"], 100_000);
    assert_eq!(game.mission.world.bionic_power_j(), 100_000);
    assert_eq!(
        game.mission.world.bionic_capacity_j(),
        u64::from(data.bionic("bio_power_storage").unwrap().capacity_j)
    );
    round_trip(&mut game);
    o.bionics.push("bio_power_storage".into());
    assert!(c.create(data, &o, 42).is_err());
    o.bionics.clear();
    for height in [144, 201] {
        o.height_cm = Some(height);
        assert!(c.create(data, &o, 42).is_err());
    }
    o.height_cm = Some(200);
    o.scenario = "medieval".into();
    o.profession = c.scenarios["medieval"]
        .professions
        .iter()
        .find(|job| c.permits("medieval", job))
        .unwrap()
        .clone();
    o.freeform = true;
    assert!(c.create(data, &o, 42).is_ok());
    assert!(c.available_bionics(data, &o).is_empty());
    o.bionics.push("bio_power_storage".into());
    assert!(c.create(data, &o, 42).is_err());
    c.retain_compatible_bionics(data, &mut o);
    assert!(o.bionics.is_empty());
}

/// Check bundled switches and both directions of a trait conflict.
/// The editor can drop an invalid choice, but a direct launch cannot
/// submit the conflicting purchase for extra points.
#[test]
fn granted_and_purchased_implants_have_their_switches_and_block_traits() {
    let (data, maps) = checkout();
    let c = data.character_catalog().unwrap();
    let mut o = CharacterOptions {
        name: Some("Robin".into()),
        map_start: true,
        freeform: true,
        bionics: vec!["bio_ears".into(), "bio_sunglasses".into()],
        ..Default::default()
    };
    let preview = c.preview(data, &o, 42).unwrap();
    assert_eq!(preview.advantages, 2);
    assert_eq!(
        preview.implants,
        [
            "bio_ears",
            "bio_earplugs",
            "bio_sunglasses",
            "bio_blindfold"
        ]
    );
    assert!(!c.available_traits(data, &o).contains(&"BADHEARING"));
    assert!(!c.available_bionics(data, &o).contains(&"bio_earplugs"));
    let mut game = Session::new(start(data, 42, &o).build(data, Some(maps)).unwrap());
    for id in &preview.implants {
        assert!(game.mission.world.has_bionic(id), "{id}");
    }
    round_trip(&mut game);
    o.traits.push("BADHEARING".into());
    assert!(c.create(data, &o, 42).is_err());
    c.retain_compatible_bionics(data, &mut o);
    assert_eq!(o.bionics, ["bio_sunglasses"]);
    assert!(!c.available_bionics(data, &o).contains(&"bio_ears"));
    o.profession = "bionic_firefighter".into();
    o.traits = vec!["ASTHMA".into()];
    assert!(c.create(data, &o, 42).is_err());
    c.retain_compatible_traits(data, &mut o);
    assert!(o.traits.is_empty());
    assert!(!c.available_traits(data, &o).contains(&"ASTHMA"));
    let mut game = Session::new(start(data, 42, &o).build(data, Some(maps)).unwrap());
    for id in ["bio_purifier", "bio_purifier_active"] {
        assert!(game.mission.world.has_bionic(id), "{id}");
    }
    round_trip(&mut game);
}

/// A loose battery used to overflow the lab outfit. Transfer it downstairs
/// with the old save and keep the same cell in the new chemistry set.
#[test]
fn lab_technician_has_overflow_gear_on_the_starting_floor() {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("이현".into()),
        scenario: "lab_chal".into(),
        profession: "bionic_labtech".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let mut setup = start(data, 42, &options);
    setup.unpacked = true;
    setup.loose_cells = true;
    let mut old = Session::new(setup.build(data, Some(maps)).unwrap());
    let world = &old.mission.world;
    assert!(world.elevation() < 0);
    let battery = world
        .ground_instances_at(world.player())
        .find(|i| world.item_id(i.kind) == "medium_battery_cell")
        .expect("overflow on the starting floor");
    round_trip(&mut old);

    let mut game = play("lab_chal", "bionic_labtech");
    let world = &game.mission.world;
    assert!(world.elevation() < 0);
    let kit = world
        .instances()
        .find(|it| it.position.is_none() && world.item_id(it.kind) == "chemistry_set")
        .unwrap();
    assert_eq!(world.nested(kit.id).next().unwrap().id, battery.id);
    assert!(world.instance(battery.id).is_none());
    assert_eq!(world.battery(battery.id).unwrap().charges, 500);
    round_trip(&mut game);
}

/// The bordered challenge surrounds the whole starting overmap. It
/// still allows travel out of the shelter and keeps the wall on reload.
#[test]
fn bordered_challenge_has_a_distant_rock_wall() {
    use crt_core::overmap::RegionCoord;
    let mut game = play("bordered", "unemployed");
    let [x, y] = game.mission.world.atlas_position();
    let wall = RegionCoord::new(x.div_euclid(180) * 180 + 179, y);
    assert!(game.mission.is_rock_border(wall));
    assert!(!game.mission.is_rock_border(RegionCoord::new(wall.x - 1, y)));
    assert!(game
        .mission
        .region_exit(crt_core::Direction::East)
        .is_some());
    assert!(!play("evacuee", "unemployed").mission.is_rock_border(wall));
    round_trip(&mut game);
}

/// These missions are assigned at character creation without speaking
/// to a resident. Verify the assigned target before and after a turn.
#[test]
fn scenario_hunts_are_offered_without_an_npc_and_survive_reload() {
    let (data, maps) = checkout();
    for (scenario, profession, location, id) in [
        (
            "hunted_start",
            "unemployed",
            "sloc_house",
            "MISSION_KILL_NEMESIS",
        ),
        (
            "hunted_start",
            "unemployed",
            "sloc_apartments_rooftop",
            "MISSION_KILL_NEMESIS",
        ),
        (
            "assassination",
            "assassin",
            "sloc_shelter",
            "MISSION_ASSASSINATION",
        ),
        (
            "irs_auditing",
            "irs",
            "sloc_office_tower",
            "MISSION_ONE_LAST_AUDIT",
        ),
    ] {
        let o = CharacterOptions {
            name: Some("Lee".into()),
            map_start: true,
            freeform: true,
            scenario: scenario.into(),
            profession: profession.into(),
            location: Some(location.into()),
            ..Default::default()
        };
        let mut game = Session::new(
            start(data, 42, &o)
                .build(data, Some(maps))
                .unwrap_or_else(|e| panic!("{scenario}/{location}: {e:#}")),
        );
        let campaign = game.mission.campaign.as_ref().unwrap();
        assert!(campaign.quest_giver.is_none());
        assert_eq!(game.mission.world.scenario_mission().unwrap().id, id);
        assert!(campaign.field_route.is_empty());
        let world = &game.mission.world;
        let at = world
            .scenario_destination(id)
            .expect("actual overmap objective");
        let start = world.scenario_origin().unwrap();
        let distance = start[0].abs_diff(at[0]).max(start[1].abs_diff(at[1]));
        let (target, z) = match scenario {
            "hunted_start" => {
                assert!(distance <= 80);
                assert!(world.scenario_marker(id).is_none());
                ("field", 0)
            }
            "assassination" => {
                assert!((45..=200).contains(&distance));
                ("s_air_term", 0)
            }
            _ => ("loffice_tower_13", 5),
        };
        assert_eq!(at[2], z);
        assert!(world.scenario_terrain(at).unwrap().starts_with(target));
        assert_eq!(
            world.scenario_mission_reveals(at),
            scenario != "hunted_start"
        );
        round_trip(&mut game);
    }
}

/// Visit every distinct implant offered by the web catalog. Buy it,
/// compare the preview with installed hardware, then take a turn and
/// restore the resulting checkpoint under the same rules.
#[test]
#[ignore = "constructs a full world for each supported starting CBM"]
fn each_offered_bionic_can_be_installed_and_reloaded() {
    use std::collections::BTreeSet;
    let (data, maps) = checkout();
    let c = data.character_catalog().unwrap();
    let mut seen = BTreeSet::new();
    for scene in c.scenarios.values() {
        for job in c
            .professions
            .values()
            .filter(|p| c.permits(&scene.id, &p.id))
        {
            let mut o = CharacterOptions {
                name: Some("Sam".into()),
                map_start: true,
                scenario: scene.id.clone(),
                profession: job.id.clone(),
                freeform: true,
                ..Default::default()
            };
            for id in c.available_bionics(data, &o) {
                if !seen.insert(id) {
                    continue;
                }
                o.bionics = vec![id.to_owned()];
                let preview = c.preview(data, &o, 42).unwrap();
                let mut game = Session::new(
                    start(data, 42, &o)
                        .build(data, Some(maps))
                        .unwrap_or_else(|e| panic!("{id} in {}/{}: {e:#}", scene.id, job.id)),
                );
                assert!(game.mission.world.has_bionic(id));
                assert_eq!(
                    preview.implants.len(),
                    game.mission
                        .world
                        .installed_bionics()
                        .map(|(_, count)| usize::from(count))
                        .sum::<usize>()
                );
                round_trip(&mut game);
            }
        }
    }
    assert!(seen.contains("bio_power_storage") && seen.contains("bio_ground_sonar"));
    eprintln!("{} distinct starting bionics", seen.len());
}

/// Build each dangerous house start through the real web path. Verify
/// immediate conditions and restore them both before and after a turn.
#[test]
fn scenario_infection_fire_and_bad_day_are_part_of_the_save() {
    for (scene, job) in [
        ("infected", "unemployed"),
        ("fire", "unemployed"),
        ("bad_day", "clown"),
    ] {
        let mut game = play(scene, job);
        let world = &game.mission.world;
        let wounds = world
            .injuries()
            .unwrap()
            .parts()
            .filter(|(_, part)| part.infected)
            .count();
        assert_eq!(wounds, usize::from(scene != "fire"), "{scene}");
        let p = world.player();
        let mut burning = 0;
        for y in p.y - 12..=p.y + 12 {
            for x in p.x - 12..=p.x + 12 {
                if world.field_at(Point { x, y }, FieldKind::Fire) == 3 {
                    assert!(x.abs_diff(p.x).max(y.abs_diff(p.y)) > 3);
                    burning += 1;
                }
            }
        }
        assert_eq!(burning, if scene == "infected" { 0 } else { 3 }, "{scene}");
        assert_eq!(world.native_modifier_active("drunk"), scene == "bad_day");
        if scene == "infected" {
            assert_eq!(
                world.scenario_mission().unwrap().id,
                "MISSION_INFECTED_START_FIND_ANTIBIOTICS"
            );
        }
        if scene == "bad_day" {
            assert!(world
                .training()
                .unwrap()
                .morale_sources()
                .iter()
                .any(|s| s.kind == "morale_feeling_bad" && s.points == -100));
        }
        round_trip(&mut game);
    }
}

/// BN gives a feral survivor three days of lucidity. Reloading must
/// preserve the countdown rather than granting it again on each load.
#[test]
fn feral_start_has_three_days_of_lucidity() {
    let mut game = play("player_feral", "prof_feral_unemployed");
    let time = |session: &Session<'_>| {
        session
            .mission
            .world
            .native_modifiers()
            .find(|effect| effect.id == "feral_killed_recently")
            .map(|effect| effect.remaining_moves)
    };
    let duration = 3 * 86_400 * u64::from(crt_core::MOVES_PER_TURN);
    assert_eq!(time(&game), Some(duration));
    round_trip(&mut game);
    assert_eq!(
        time(&game),
        Some(duration - game.mission.world.elapsed_moves())
    );
    assert_eq!(time(&play("evacuee", "unemployed")), None);
}

/// What: a survivor of a BN scenario has no lamp but the one they carry. The
/// light key switches the smartphone of the unemployed.
/// Why: `Character::active_light` counts carried lights only, but every
/// survivor had a hidden flashlight.
/// How: press the key twice in a new game, save in between, and compare with a
/// game under the rules of 0.213.0.
#[test]
fn a_scenario_survivor_has_no_hidden_flashlight() {
    let mut game = play("evacuee", "unemployed");
    let carries = |game: &Session, id: &str| {
        let world = &game.mission.world;
        let mut carried = world.instances().filter(|it| it.position.is_none());
        carried.any(|it| world.item_id(it.kind) == id)
    };
    assert!(carries(&game, "smart_phone"));
    game.key('^').unwrap();
    assert!(!game.mission.world.light_on());
    assert!(carries(&game, "smart_phone_flashlight"));
    round_trip(&mut game);
    game.key('^').unwrap();
    assert!(carries(&game, "smart_phone"));

    let (data, maps) = checkout();
    let options = CharacterOptions {
        scenario: "evacuee".into(),
        profession: "unemployed".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let mut old = start(data, 42, &options);
    old.campaign_rules =
        crate::mission::CampaignRules::Wave(crt_core::Wave::of_release("0.213.0").unwrap());
    let mut old = Session::new(old.build(data, Some(maps)).unwrap());
    old.key('^').unwrap();
    assert!(old.mission.world.light_on());
}

/// A BN start uses its own loot and residents. Open the map with the
/// normal key to check that the old relay mission has no UI or cache.
#[test]
fn scenario_survivors_use_their_own_map_and_supplies() {
    let mut game = play("evacuee", "unemployed");
    assert!(game.mission.scenario_world());
    assert!(game.mission.valley.is_none());
    assert!(game.mission.target().is_none());
    let world = &game.mission.world;
    let [x, y, z] = world.scenario_origin().unwrap();
    assert_eq!([x, y], world.atlas_position());
    assert_eq!(z, 0);
    assert_eq!(world.active_zone(), "bn/start");
    assert_eq!(Overmap::sector_of(world.player()), Point { x: 2, y: 2 });
    let name = world.drawn_terrain(world.player()).unwrap();
    let catalog = world.map().catalog().character_catalog().unwrap();
    let shelter = catalog.start_location("sloc_shelter").unwrap();
    assert!(
        shelter.targets.iter().any(|target| target.matches(name)),
        "{name}"
    );
    assert!(world
        .scenario_terrain([x, y, -1])
        .unwrap()
        .starts_with("shelter_under"));
    assert!(world
        .scenario_terrain([x, y, 1])
        .unwrap()
        .starts_with("shelter_roof"));
    assert!(world.instances().any(|i| i.position.is_none()));
    assert!(world.sheltered(world.player()));
    game.key('m').unwrap();
    for language in [Language::Ko, Language::En] {
        let view = crate::view::View {
            language,
            color: false,
        };
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = view.frame(&game, cols, rows);
            assert!(
                frame.contains(language.text("지역 지도", "OVERMAP")),
                "{frame}"
            );
            assert!(
                !frame.contains(language.text("캠페인", "CAMPAIGN")),
                "{frame}"
            );
            assert!(
                !frame.contains(language.text("황혼 계곡", "Dusk Valley")),
                "{frame}"
            );
        }
    }
    game.key('m').unwrap();
    round_trip(&mut game);
}

/// At intelligence 6 the shelter resident prices the knife and sneakers
/// together at exactly one jerky. Clear the shoes, let autobalance restore
/// the even offer, then confirm from both tabs and replay the paid action.
#[test]
fn shelter_exchange_at_zero_credit_needs_no_surplus() {
    use crate::{
        client::{
            tests::{assert_same, Table},
            Input,
        },
        controls::panels::tests::replayed,
    };
    use crt_core::character::Attributes;

    let (data, maps) = checkout();
    let options = CharacterOptions {
        map_start: true,
        location: Some("sloc_shelter".into()),
        stats: Attributes {
            intelligence: 6,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut game = Session::new(start(data, 42, &options).build(data, Some(maps)).unwrap());
    let world = &game.mission.world;
    let shoes = world
        .instances()
        .find(|i| i.equipped && world.item_id(i.kind) == "sneakers")
        .unwrap();
    game.replay(&format!(";{}e\"bj1s1j1", shoes.id)).unwrap();
    let original = game.community.draft();
    let mut table = Table::new(&game);
    table.press(Input::Left, &mut game);
    assert_ne!(game.community.draft(), original);
    table.type_keys(";=;", &mut game);
    assert_eq!(game.community.draft(), original);
    let world = &game.mission.world;
    let npc = game.community.selected(world).unwrap();
    let quote = game.community.quote(world, npc).unwrap();
    assert_eq!((quote.given, quote.taken, quote.balance), (350, 350, 0));
    assert_eq!(
        (quote.credit_limit, quote.willing, npc.balance()),
        (0, 0, 0)
    );
    assert_eq!(quote.refusal, None);
    let draft = checkpoint::encode(data, &game).unwrap();
    for switch in [false, true] {
        let mut run = checkpoint::decode_with_maps(&draft, data, maps).unwrap();
        if switch {
            table.press(Input::Char(']'), &mut run);
        }
        table.press(Input::Enter, &mut run);
        let after = &run.mission.world;
        assert_eq!(after.elapsed_moves(), world.elapsed_moves() + 100);
        let trader = after.npc(npc.id).unwrap();
        assert_eq!((trader.credit, trader.debt), (0, 0));
        for name in ["jerky", "sneakers", "pockknife"] {
            assert_eq!(trader.stock[name], 1);
        }
        for id in game.community.draft().give {
            assert!(after.instance(id).is_none());
        }
        let received: Vec<_> = after
            .instances()
            .filter(|item| world.instance(item.id).is_none() && after.item_id(item.kind) == "jerky")
            .map(|item| item.count)
            .collect();
        assert_eq!(received, [1]);
        let bytes = checkpoint::encode(data, &run).unwrap();
        let loaded = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert_same(&run, &loaded, "restore even trade");
        assert_same(&run, &replayed(&run), "replay even trade");
    }
}

/// Select the surgeon's rechargeable battery through the inventory. A
/// scenario never gets the relay campaign's charging station for free.
#[test]
fn scenario_inventory_uses_local_power_instead_of_a_shelter_charger() {
    let mut game = play("infected", "bio_medic");
    assert!(!game.mission.world.near_charger());
    game.key(';').unwrap();
    game.key('j').unwrap();
    for language in [Language::Ko, Language::En] {
        let view = crate::view::View {
            language,
            color: false,
        };
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = view.frame(&game, cols, rows);
            assert!(
                frame.contains(language.text("전원이 연결된 충전기", "powered charger")),
                "{frame}"
            );
            assert!(
                !frame
                    .lines()
                    .skip(2)
                    .any(|line| line.contains(language.text("대피소", "shelter"))),
                "{frame}"
            );
        }
    }
}

/// A school can have static zombies in the corridors. A regular start
/// clears the approach to the survivor without counting kills. The same
/// site under siege must retain its surrounding population.
#[test]
fn school_start_protects_the_survivor_unless_surrounded() {
    let (data, maps) = checkout();
    for scenario in ["infected", "surrounded"] {
        let options = CharacterOptions {
            scenario: scenario.into(),
            location: Some("sloc_school".into()),
            map_start: true,
            freeform: true,
            name: Some("Robin".into()),
            ..Default::default()
        };
        let mut session = Session::new(start(data, 42, &options).build(data, Some(maps)).unwrap());
        let w = &session.mission.world;
        let here = w.player();
        let near = w
            .monsters()
            .iter()
            .filter(|m| {
                let dx = f64::from(here.x.abs_diff(m.position.x));
                let dy = f64::from(here.y.abs_diff(m.position.y));
                let distance = dx.hypot(dy).round();
                distance <= 5.0
                    || distance <= 40.0
                        && m.position
                            .line_to(here)
                            .take_while(|&p| p != here)
                            .all(|p| {
                                w.map()
                                    .at(p)
                                    .and_then(|c| c.move_cost())
                                    .is_some_and(|c| (1..=100).contains(&c))
                            })
            })
            .count();
        if scenario == "surrounded" {
            // The siege encircles the school. Inside a closed classroom
            // the player need not see a monster on the first turn.
            let center = Overmap::sector_of(here);
            let around = w
                .monsters()
                .iter()
                .map(|m| Overmap::sector_of(m.position))
                .filter(|p| p.x.abs_diff(center.x).max(p.y.abs_diff(center.y)) == 1)
                .count();
            assert!(around >= 8, "{around} monsters around the school");
        } else {
            assert_eq!(near, 0);
        }
        assert_eq!(w.kills(), 0);
        assert_eq!(w.elapsed_moves(), 0);
        assert!(w.weapon_instance().is_none());
        round_trip(&mut session);
    }
}

/// Check a 160 cm horse rider's actual weight, including the carried
/// equipment, so entering a height also affects the loaded world.
#[test]
fn selected_height_determines_the_rider_weight() {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("이현".into()),
        profession: "gunslinger".into(),
        map_start: true,
        freeform: true,
        height_cm: Some(160),
        ..Default::default()
    };
    let session = Session::new(start(data, 42, &options).build(data, Some(maps)).unwrap());
    let bytes = checkpoint::encode(data, &session).unwrap();
    let loaded = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    for game in [&session, &loaded] {
        let world = &game.mission.world;
        let horse = world
            .monsters()
            .iter()
            .find(|m| m.is_animal_mount())
            .unwrap();
        let info = world.animal_care(horse).unwrap();
        assert_eq!(info.weight_mg, 64_000_000 + world.load().weight_mg);
    }
}

/// A crash wounds limbs, a lone start omits the shelter NPC, and a
/// surrounded start adds enemies around the player's own sector.
#[test]
fn starting_neighbors_and_crash_injuries_follow_the_selected_scenario() {
    let ordinary = play("evacuee", "unemployed");
    let world = &ordinary.mission.world;
    let p = world.player();
    assert!(world.npcs().any(|n| n.template == "scenario_starting_npc"
        && p.x.abs_diff(n.position.x).max(p.y.abs_diff(n.position.y)) == 1));
    let mut crash = play("heli_crash", "assassin");
    let world = &crash.mission.world;
    let hurt: Vec<_> = world
        .injuries()
        .unwrap()
        .parts()
        .filter(|(_, h)| h.hp < h.max_hp)
        .collect();
    assert!(!hurt.is_empty());
    assert!(hurt.iter().all(|(p, h)| !p.is_vital()
        && h.max_hp - h.hp >= h.max_hp / 3
        && h.max_hp - h.hp <= h.max_hp * 2 / 3));
    assert!(!world.npcs().any(|n| n.template == "scenario_starting_npc"));
    round_trip(&mut crash);
    let mut surrounded = play("surrounded", "unemployed");
    let world = &surrounded.mission.world;
    let center = Overmap::sector_of(world.player());
    let near = world
        .monsters()
        .iter()
        .map(|m| Overmap::sector_of(m.position))
        .filter(|p| p.x.abs_diff(center.x).max(p.y.abs_diff(center.y)) == 1)
        .count();
    assert!(near >= 8);
    round_trip(&mut surrounded);
}

/// Check that the assignment is active in the playable world and the
/// profession's vehicle or the scenario's vehicle survives a restart.
#[test]
fn starting_goals_and_vehicles_belong_to_the_chosen_character() {
    for (scene, job, mission, vehicle) in [
        (
            "last_flight",
            "medic_pilot",
            "MISSION_HELICOPTER_REFUEL",
            "Medevac2",
        ),
        (
            "last_delivery",
            "unemployed",
            "MISSION_LAST_DELIVERY",
            "food_truck_delivery_mission",
        ),
        (
            "evacuee",
            "exterminator",
            "MISSION_ONE_BIG_NEST",
            "cube_van_cheap",
        ),
        (
            "tankmod_armored_warfare",
            "tankmod_driver",
            "MISSION_TANK_SUPPLY_RUN",
            "tank_m1_abrams",
        ),
    ] {
        let mut game = play(scene, job);
        let world = &game.mission.world;
        assert_eq!(
            world.scenario_mission().map(|q| q.id.as_str()),
            Some(mission),
            "{scene}"
        );
        assert!(
            world.vehicles().any(|v| v.prototype == vehicle),
            "{vehicle}"
        );
        round_trip(&mut game);
    }
}

/// The helicopter crash uses the selected surface terrain. Check the
/// real mapgen wreck, then restore its state before and after a turn.
#[test]
fn helicopter_start_installs_the_wreck_on_each_terrain() {
    let (data, maps) = checkout();
    let vehicles = data.vehicle_catalog().unwrap();
    let models = &vehicles.groups()["crashed_helicopters"];
    for location in ["sloc_field", "sloc_forest", "sloc_swamp"] {
        let options = CharacterOptions {
            name: Some("이현".into()),
            scenario: "heli_crash".into(),
            profession: "assassin".into(),
            location: Some(location.into()),
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        let mission = start(data, 42, &options).build(data, Some(maps)).unwrap();
        let world = &mission.world;
        assert!(
            world
                .vehicles()
                .any(|vehicle| models.iter().any(|(id, _)| id == &vehicle.prototype)),
            "{location}"
        );
        let mut game = Session::new(mission);
        round_trip(&mut game);
    }
}

/// A pet is an actor in the world, including after a reload. Use a
/// pack, a mount and a robot so no profession-specific path is needed.
#[test]
fn professional_companions_are_friendly_at_start_and_after_moving() {
    for (scene, job, species, count) in [
        ("alone", "rancher", "mon_cow", 3),
        ("evacuee", "dog_lover", "mon_dog", 2),
        ("evacuee", "crazy_cat_lady", "mon_cat", 30),
        ("evacuee", "gunslinger", "mon_horse", 1),
        ("heli_crash", "lifter_mech_pilot", "mon_mech_lifter", 1),
    ] {
        let mut game = play(scene, job);
        let check = |game: &Session<'_>| {
            let world = &game.mission.world;
            if scene == "alone" {
                assert_eq!(world.elevation(), -1);
            }
            let pets = world
                .monsters()
                .iter()
                .filter(|m| m.kind.id() == species && m.bn_pet_effect())
                .collect::<Vec<_>>();
            assert_eq!(pets.len(), count, "{job}");
            assert!(pets.iter().all(|m| m.bn_friendly()
                && m.position != world.player()
                && m.attitude(world.player()) == crt_core::MonsterAttitude::Friend));
            if species == "mon_horse" {
                assert!(pets[0].is_animal_mount());
            }
        };
        check(&game);
        round_trip(&mut game);
        let (data, maps) = checkout();
        let saved = checkpoint::encode(data, &game).unwrap();
        let restored = checkpoint::decode_with_maps(&saved, data, maps).unwrap();
        check(&restored);
    }
}

/// Leave the crew guarding the start, then follow the local stairs.
/// Orders should identify the original map and floor after changing levels.
#[test]
fn companion_orders_name_the_region_and_floor_after_leaving() {
    use crate::{client::status::Status, view::snapshot::Snapshot};
    use crt_core::overmap::Vertical;
    for (scenario, job, count) in [
        ("evacuee", "graffiti_crew", 2),
        ("lab_chal", "mutant_escape_team_lab", 3),
    ] {
        let mut game = play(scenario, job);
        let starts = [Language::Ko, Language::En].map(|language| {
            let place = Snapshot::new(&game, Status::default(), language)
                .hud
                .place
                .unwrap();
            (
                language,
                format!("{} ({},{}) Z{:+}", place.label, place.x, place.y, place.z),
            )
        });
        game.open_panel("orders").unwrap();
        game.pick("orders", 1, 'g').unwrap();
        game.key('\u{1b}').unwrap();
        // A laboratory can start in sight of a hostile creature. Take the
        // same explicit decision to keep walking that a player makes with !.
        assert!(game.safe_mode.enabled);
        game.scenario_action("safemode").unwrap();
        let world = &game.mission.world;
        let stair = (48..72)
            .flat_map(|y| (48..72).map(move |x| Point { x, y }))
            .filter(|&p| Vertical::Down.available(world.map().at(p).unwrap()))
            .find(|&p| world.walking_route(p).is_some())
            .expect("reachable stairs down");
        travel::walk_to(&mut game, stair);
        game.key('>').unwrap();
        assert_ne!(game.mission.world.active_zone(), "bn/start");
        game.open_panel("orders").unwrap();
        for (language, start) in starts {
            let list = Snapshot::new(&game, Status::default(), language)
                .list
                .unwrap();
            assert_eq!(list.rows.len(), count + 1);
            for row in &list.rows[1..] {
                assert_eq!(row.cells[2], start, "{scenario}");
            }
        }
    }
}

/// Repeated NPC classes are distinct teammates. Check all BN crews,
/// including a lone underground start with both a dog and human allies.
#[test]
fn profession_teams_join_on_the_starting_floor_and_survive_a_reload() {
    use crt_core::{community::Duty, overmap::Vertical};
    use std::collections::BTreeSet;

    let (data, maps) = checkout();
    for (scene, job, count) in [
        ("evacuee", "frat", 2),
        ("prisonbreak", "convict_escape_team", 3),
        ("lab_chal", "mutant_escape_team_lab", 3),
        ("migo_prisoner", "escape_team_migo", 3),
        ("evacuee", "graffiti_crew", 2),
        ("evacuee", "heist_crew", 2),
        ("alone", "neighborhood_watch", 4),
        ("alone", "gang_scrapper", 4),
    ] {
        let mut game = play(scene, job);
        let check = |game: &Session<'_>| {
            let world = &game.mission.world;
            let team = world
                .npcs()
                .filter(|n| n.faction == "your_followers")
                .collect::<Vec<_>>();
            assert_eq!(team.len(), count, "{job}");
            assert_eq!(
                team.iter().map(|n| &n.name).collect::<BTreeSet<_>>().len(),
                count
            );
            assert!(world.companion_orders_active(), "{job}");
            for n in team {
                assert_eq!(n.zone, world.active_zone(), "{job}");
                assert_eq!(n.duty, Duty::Follow);
                assert!(!n.hostile && n.quest.is_none());
                if world.elapsed_moves() == 0 {
                    let p = world.player();
                    assert!(p.x.abs_diff(n.position.x).max(p.y.abs_diff(n.position.y)) <= 10);
                    assert_eq!(world.npc_at(n.position).unwrap().id, n.id);
                    let cell = world.map().at(n.position).unwrap();
                    assert!(!Vertical::Up.available(cell) && !Vertical::Down.available(cell));
                }
            }
            if job == "neighborhood_watch" {
                assert_eq!(world.elevation(), -1);
                assert!(world
                    .monsters()
                    .iter()
                    .any(|m| m.kind.id() == "mon_dog_bcollie" && m.bn_friendly()));
                let target = world.scenario_vehicle_target().expect("pickup parking");
                assert_eq!(target[2], 0);
                let site = world.scenario_terrain(target).unwrap();
                assert!(site == "field" || site == "road" || site.starts_with("road_"));
                assert!(world.vehicles().all(|v| v.prototype != "pickup"));
            }
        };
        check(&game);
        round_trip(&mut game);
        let save = checkpoint::encode(data, &game).unwrap();
        check(&checkpoint::decode_with_maps(&save, data, maps).unwrap());
    }
}

/// Start underground with the neighborhood watch. Use the actual stairs to
/// reach the assigned truck, then reload and make sure it was drawn once.
#[test]
fn the_neighborhood_watch_parks_above_the_shelter() {
    use crt_core::overmap::Vertical;
    let (data, maps) = checkout();
    let mut game = play("alone", "neighborhood_watch");
    let world = &game.mission.world;
    let target = world.scenario_vehicle_target().unwrap();
    let stair = (48..72)
        .flat_map(|y| (48..72).map(move |x| Point { x, y }))
        .filter(|&p| Vertical::Up.available(world.map().at(p).unwrap()))
        .find(|&p| world.walking_route(p).is_some())
        .expect("accessible stairs to the surface");
    travel::walk_to(&mut game, stair);
    game.key('<').unwrap();
    let check = |game: &Session<'_>| {
        let world = &game.mission.world;
        assert_eq!(world.elevation(), 0);
        let mut vehicles = world.vehicles().filter(|v| v.prototype == "pickup");
        let pickup = vehicles.next().expect("pickup on the surface");
        assert_eq!(pickup.zone, world.active_zone());
        assert_eq!(world.atlas_tile(pickup.origin), [target[0], target[1]]);
        assert!(vehicles.next().is_none());
    };
    check(&game);
    round_trip(&mut game);
    let bytes = checkpoint::encode(data, &game).unwrap();
    check(&checkpoint::decode_with_maps(&bytes, data, maps).unwrap());
}

/// A charged headset is a battery inside earmuffs. The profession
/// flags the whole group as carried, so it must not overlap the helmet
/// when the game checks sensory equipment on reload.
#[test]
fn military_pilots_carry_their_charged_headsets_past_a_reload() {
    for (scene, job) in [
        ("aircraft_carrier_start", "fighter_pilot"),
        ("aircraft_carrier_start", "mili_pilot"),
        ("last_flight", "fighter_pilot_f35"),
        ("last_flight", "mili_pilot_blackhawk"),
    ] {
        let mut game = play(scene, job);
        let world = &game.mission.world;
        let headset = world
            .instances()
            .find(|it| it.position.is_none() && world.item_id(it.kind) == "army_powered_earmuffs")
            .expect("charged headset");
        let cell = world.nested(headset.id).next().expect("headset battery");
        assert_eq!(world.item_id(cell.kind), "light_disposable_cell");
        assert_eq!(world.battery(cell.id).unwrap().charges, 300);
        assert!(!world.worn_armor_ids().any(|id| id == headset.id));
        assert!(world
            .worn_armor_ids()
            .any(|id| { world.item_id(world.instance(id).unwrap().kind) == "helmet_army" }));
        round_trip(&mut game);
    }
}

/// A profession's destination and a scenario's item or hunt objective must
/// both survive the first save. Include starting inside the target bank.
#[test]
fn overlapping_opening_missions_are_both_playable() {
    let (data, maps) = checkout();
    let catalog = data.character_catalog().unwrap();
    let mut checked = 0;
    for (scene, primary) in [
        ("infected", "MISSION_INFECTED_START_FIND_ANTIBIOTICS"),
        ("hunted_start", "MISSION_KILL_NEMESIS"),
    ] {
        for (job, visit, place) in [
            ("dog_lover", "MISSION_DOG_LOVER", "s_petstore"),
            ("heist_crew", "MISSION_HEIST_DRIVER", "bank"),
            (
                "neighborhood_watch",
                "MISSION_HEIST_NEIGHBORHOOD_WATCH",
                "home_improvement",
            ),
            ("exterminator", "MISSION_ONE_BIG_NEST", "anthill"),
        ] {
            if !catalog.permits(scene, job) {
                continue;
            }
            let mut options = CharacterOptions {
                name: Some("Sam".into()),
                scenario: scene.into(),
                profession: job.into(),
                freeform: true,
                map_start: true,
                ..Default::default()
            };
            if job == "heist_crew"
                && catalog.scenarios[scene]
                    .allowed_locs
                    .iter()
                    .any(|v| v == "sloc_bank")
            {
                options.location = Some("sloc_bank".into());
            }
            let mut game = Session::new(
                start(data, 42, &options)
                    .build(data, Some(maps))
                    .unwrap_or_else(|e| panic!("{scene}/{job}: {e:#}")),
            );
            let world = &game.mission.world;
            assert_eq!(
                world
                    .opening_missions()
                    .map(|q| q.id.as_str())
                    .collect::<Vec<_>>(),
                [primary, visit]
            );
            assert!(game
                .mission
                .campaign
                .as_ref()
                .unwrap()
                .field_route
                .is_empty());
            let at = world.scenario_marker(visit).expect("profession marker");
            assert!(
                world.scenario_terrain(at).unwrap().starts_with(place),
                "{scene}/{job}"
            );
            assert!(world.scenario_mission_reveals(at));
            if job == "heist_crew" {
                let from = world.scenario_origin().unwrap();
                assert!((15..=200).contains(&from[0].abs_diff(at[0]).max(from[1].abs_diff(at[1]))));
            }
            if scene == "hunted_start" {
                let hunt = world.scenario_destination(primary).unwrap();
                assert_eq!(world.scenario_terrain(hunt), Some("field"));
            }
            round_trip(&mut game);
            checked += 1;
        }
    }
    assert_eq!(checked, 7);
}

/// Only a trait or a profession can grant a style. Check what the player
/// learns and uses and reject a style smuggled in from a different trait.
#[test]
fn starting_styles_follow_their_grants_and_the_selected_school() {
    let (data, maps) = checkout();
    let c = data.character_catalog().unwrap();
    let mut o = CharacterOptions {
        name: Some("Kim".into()),
        map_start: true,
        traits: vec!["MARTIAL_ARTS".into()],
        styles: [("MARTIAL_ARTS".into(), "style_judo".into())].into(),
        ..Default::default()
    };
    let preview = c.preview(data, &o, 42).unwrap();
    assert_eq!(preview.style_choices["MARTIAL_ARTS"].len(), 7);
    let creator = Creator::new(data, &mut Languages::new(Path::new(""), None)).unwrap();
    for lang in [creator.ko, creator.en] {
        let draft = creation::preview(data, &c, lang, &o, &preview);
        let style = &draft["styles"][0];
        assert!(style["description"]
            .as_str()
            .unwrap()
            .starts_with(lang.text("유도는", "Judo is")));
        let techniques = style["techniques"].as_array().unwrap();
        assert_eq!(techniques.len(), 5);
        assert_eq!(techniques[0], lang.text("업어치기", "Back Throw"));
    }
    let mut game = Session::new(start(data, 42, &o).build(data, Some(maps)).unwrap());
    assert_eq!(game.mission.world.martial_style().unwrap().id, "style_judo");
    round_trip(&mut game);
    o.styles
        .insert("MARTIAL_ARTS".into(), "style_boxing".into());
    assert!(c.create(data, &o, 42).is_err());
    o.traits.clear();
    assert!(c.create(data, &o, 42).is_err());
    c.retain_compatible_traits(data, &mut o);
    assert!(o.styles.is_empty());
    o.profession = "boxer".into();
    o.traits.push("MARTIAL_ARTS2".into());
    o.freeform = true;
    let preview = c.preview(data, &o, 42).unwrap();
    assert_eq!(preview.styles["PROF_BOXER"], "style_boxing");
    assert!(!preview.style_choices["MARTIAL_ARTS2"]
        .iter()
        .any(|s| s == "style_boxing"));
    o.styles
        .insert("MARTIAL_ARTS2".into(), "style_boxing".into());
    assert!(c.create(data, &o, 42).is_err());
    o.styles
        .insert("MARTIAL_ARTS2".into(), "style_capoeira".into());
    let mut game = Session::new(start(data, 42, &o).build(data, Some(maps)).unwrap());
    for style in ["style_boxing", "style_capoeira"] {
        assert!(game.mission.world.known_styles().any(|s| s.id == style));
    }
    round_trip(&mut game);
}

/// Every available scenario/profession pair must enter a world and resume
/// after a turn. Exercise both outfits and every listed starting location.
#[test]
#[ignore = "generates several thousand complete worlds from the BN checkout"]
fn every_web_start_and_profession_can_play_and_reload() {
    use crt_core::parallel::{par_map_indexed, Options, PoolKind};
    use std::collections::BTreeSet;

    let (data, maps) = checkout();
    let characters = data.character_catalog().unwrap();
    let mut seen = BTreeSet::new();
    let mut cases = BTreeSet::new();
    let mut pairs = 0;
    for scene in characters.scenarios_in_order() {
        let allowed = characters
            .professions_in_order()
            .filter(|job| characters.permits(&scene.id, &job.id))
            .collect::<Vec<_>>();
        let default = allowed
            .iter()
            .min_by_key(|job| (job.id != "unemployed", job.points))
            .unwrap();
        for location in &scene.allowed_locs {
            cases.insert((&scene.id, &default.id, location, false));
        }
        for job in allowed {
            seen.insert(&job.id);
            pairs += 1;
            for female in [false, true] {
                cases.insert((&scene.id, &job.id, &scene.allowed_locs[0], female));
            }
        }
    }
    let cases = cases.into_iter().collect::<Vec<_>>();
    let results = par_map_indexed(
        &cases,
        Options::new(PoolKind::Batch),
        |_, &(scenario, profession, location, female)| -> Result<()> {
            let _turn = crt_core::parallel::scoped_turn_threads(1);
            let options = CharacterOptions {
                name: Some("Morgan".into()),
                scenario: scenario.clone(),
                profession: profession.clone(),
                location: Some(location.clone()),
                female,
                freeform: true,
                map_start: true,
                ..Default::default()
            };
            let mission = start(data, 42, &options).build(data, Some(maps))?;
            ensure!(
                !mission
                    .campaign
                    .as_ref()
                    .and_then(|c| c.start_site.as_ref())
                    .is_some_and(|s| s.site.fallback),
                "alternate projection"
            );
            let mut session = Session::new(mission);
            session.key('.')?;
            let checkpoint = checkpoint::encode(data, &session)?;
            let reload = checkpoint::decode_with_maps(&checkpoint, data, maps)?;
            ensure!(
                reload.mission.character() == session.mission.character(),
                "changed character"
            );
            Ok(())
        },
    );
    let errors = cases
        .iter()
        .zip(results)
        .filter_map(|((scene, job, location, female), result)| {
            result
                .err()
                .map(|e| format!("{scene}/{job}/{location} female={female}: {e:#}"))
        })
        .collect::<Vec<_>>();
    eprintln!(
        "{} starts, {pairs} pairs, {} professions, {} failures",
        cases.len(),
        seen.len(),
        errors.len()
    );
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// Exercise the player's note operations on two floors of one overmap tile.
/// Only the owning browser should see the text, including after a reload.
#[test]
fn scenario_overmap_notes_are_private_and_survive_floor_changes() {
    use crate::{
        client::{status::Status, tests::Table, Command, Input, Refused},
        map_notes::NoteAction,
        view::{snapshot::Snapshot, Language},
        web::delta::SceneEncoder,
    };
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    let at = game.overmap_center();
    let start = game.mission.world.elapsed_moves();
    let command = |at, action| Command::MapNote { at, action };
    let mark = |at, text: &str| {
        command(
            at,
            NoteAction::Set {
                previous: None,
                text: text.into(),
            },
        )
    };
    table.refused(mark(at, "not on map"), &mut game, Refused::NotNow);
    table.press(Input::Char('m'), &mut game);
    table.done(mark(at, "!: 비밀표식"), &mut game);
    table.refused(mark(at, "stale"), &mut game, Refused::NotNow);
    table.press(Input::Char('>'), &mut game);
    let below = game.overmap_center();
    assert_eq!(below, [at[0], at[1], -1]);
    table.done(mark(below, "지하창고"), &mut game);
    table.refused(
        command(
            at,
            NoteAction::Remove {
                previous: "!: 비밀표식".into(),
                previous_radius: None,
            },
        ),
        &mut game,
        Refused::NotNow,
    );
    table.press(Input::Char('m'), &mut game);
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, &game).unwrap();
    let mut game = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(game.map_notes.at(at).unwrap().symbol, '!');
    assert_eq!(game.map_notes.at(below).unwrap().text, "지하창고");
    table.press(Input::Char('m'), &mut game);
    table.done(command(below, NoteAction::Locate {}), &mut game);
    assert_eq!(game.overmap_center(), below);
    let snap = Snapshot::for_web(&game, Status::default(), Language::Ko);
    let mut encoder = SceneEncoder::new();
    let player = serde_json::to_value(encoder.encode_for_role(&snap, false)).unwrap();
    assert_eq!(player["map_notes"]["entries"].as_array().unwrap().len(), 2);
    let watch = serde_json::to_value(encoder.encode_for_role(&snap, true)).unwrap();
    assert!(watch.get("map_notes").is_none());
    assert!(!watch.to_string().contains("비밀표식"));
    assert!(!watch.to_string().contains("지하창고"));
    table.done(
        command(
            below,
            NoteAction::Remove {
                previous: "지하창고".into(),
                previous_radius: None,
            },
        ),
        &mut game,
    );
    table.refused(
        command(below, NoteAction::Locate {}),
        &mut game,
        Refused::NotNow,
    );
    assert_eq!(game.map_notes.at(at).unwrap().text, "!: 비밀표식");
    assert_eq!(game.mission.world.elapsed_moves(), start);
}

/// Send the browser's note commands through the client, then load the mark
/// from a checkpoint. Editing must keep its radius private and reject stale
/// deletion or clearing requests, even if the text itself has not changed.
#[test]
fn scenario_overmap_note_danger_is_private_and_persistent() {
    use crate::{
        client::{status::Status, tests::Table, Command, Input, Refused},
        view::{snapshot::Snapshot, Language},
        web::delta::SceneEncoder,
    };
    use serde_json::json;
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    let start = game.mission.world.elapsed_moves();
    let player = game.overmap_center();
    table.type_keys("ml>", &mut game);
    let at = game.overmap_center();
    assert_eq!(at, [player[0] + 1, player[1], player[2] - 1]);
    let send = |action| {
        serde_json::from_value::<Command>(json!({"cmd":"map_note", "at":at, "action":action}))
            .unwrap()
    };
    let danger = |text: &str, previous: Option<u8>, radius: Option<u8>| {
        send(json!({"op":"danger","previous":text,"previous_radius":previous,"radius":radius}))
    };
    let raw = "r;!:SPRITE:toolbox;비밀 표식 LABEL:지하 보급소";
    let edit = "G;$:SPRITE:toolbox;비밀 표식 LABEL:지하 창고";
    table.done(
        send(json!({"op":"set","previous":null,"text":raw})),
        &mut game,
    );
    table.refused(danger(raw, None, Some(21)), &mut game, Refused::NotNow);
    table.done(danger(raw, None, Some(0)), &mut game);
    table.refused(danger(raw, None, Some(3)), &mut game, Refused::NotNow);
    table.done(danger(raw, Some(0), Some(20)), &mut game);
    table.done(
        send(json!({"op":"set","previous":raw,"text":edit})),
        &mut game,
    );
    table.refused(danger(raw, Some(20), None), &mut game, Refused::NotNow);
    table.refused(
        send(json!({"op":"remove","previous":edit})),
        &mut game,
        Refused::NotNow,
    );
    table.press(Input::Char('m'), &mut game);
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, &game).unwrap();
    let mut loaded = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(loaded.map_notes, game.map_notes);
    // Serialize an invalid session through the normal encoder so the checksum
    // passes and restoration actually reaches the note validator.
    let mut bad = serde_json::to_value(&game.map_notes).unwrap();
    bad["entries"][0]["danger_radius"] = json!(21);
    game.map_notes = serde_json::from_value(bad).unwrap();
    let err = checkpoint::decode_with_maps(&checkpoint::encode(data, &game).unwrap(), data, maps)
        .err()
        .expect("a radius over 20 must fail restoration");
    assert!(format!("{err:#}").contains("invalid map note"), "{err:#}");
    table.press(Input::Char('m'), &mut loaded);
    table.done(send(json!({"op":"locate"})), &mut loaded);
    let snap = Snapshot::for_web(&loaded, Status::default(), Language::Ko);
    let mut encoder = SceneEncoder::new();
    let owner = serde_json::to_value(encoder.encode_for_role(&snap, false)).unwrap();
    let sheet = &owner["map_notes"];
    assert_eq!(sheet["player"], json!(player));
    assert_eq!(sheet["center"], json!(at));
    assert_eq!(sheet["dangerous"], true);
    let note = &sheet["entries"][0];
    assert_eq!(note["text"], edit);
    assert_eq!(note["symbol"], "$");
    assert_eq!(note["color"], "green");
    assert_eq!(note["danger_radius"], 20);
    assert_eq!(note["sprite"], "toolbox");
    assert_eq!(note["label"], "지하 창고");
    let watch = serde_json::to_value(encoder.encode_for_role(&snap, true)).unwrap();
    assert!(watch.get("map_notes").is_none());
    let public = watch.to_string();
    for private in ["비밀 표식", "지하 창고", "danger_radius", "SPRITE:toolbox"] {
        assert!(!public.contains(private), "leaked {private}");
    }
    table.press(Input::Char('l'), &mut loaded);
    table.refused(danger(edit, Some(20), None), &mut loaded, Refused::NotNow);
    assert!(loaded.map_notes.is_dangerous(loaded.overmap_center()));
    table.done(send(json!({"op":"locate"})), &mut loaded);
    table.done(danger(edit, Some(20), None), &mut loaded);
    assert!(!loaded.map_notes.is_dangerous(at));
    table.done(danger(edit, None, Some(0)), &mut loaded);
    table.done(
        send(json!({"op":"remove","previous":edit,"previous_radius":0})),
        &mut loaded,
    );
    assert!(loaded.map_notes.is_empty());
    assert_eq!(loaded.mission.world.elapsed_moves(), start);
}

/// The overmap period toggles between ground level and the survivor's floor
/// without changing their horizontal inspection position or taking a turn.
#[test]
fn scenario_overmap_surface_key_preserves_the_inspection_column() {
    let mut game = play("lab_chal", "bionic_labtech");
    let [x, y, z] = game.overmap_center();
    assert_ne!(z, 0);
    game.key('m').unwrap();
    game.key('l').unwrap();
    game.key('.').unwrap();
    assert_eq!(game.overmap_center(), [x + 1, y, 0]);
    game.key('m').unwrap();
    game.key('m').unwrap();
    assert_eq!(game.overmap_center(), [x, y, 0]);
    game.key('.').unwrap();
    assert_eq!(game.overmap_center(), [x, y, z]);
    assert!(game.commands().is_empty());
}

/// Cycle BN's five map scales in both directions around a panned cursor.
/// The same terrain, player marker and cursor must line up after each wrap.
#[test]
fn scenario_overmap_zoom_preserves_cursor_memory_and_turn() {
    use crate::{
        client::{status::Status, tests::Table, Command, Input},
        map_notes::NoteAction,
        view::{screen::plain, snapshot::Snapshot, Language},
    };
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    let before = game.mission.world.elapsed_moves();
    let start = game.overmap_center();
    table.press(Input::Char('m'), &mut game);
    table.press(Input::Right, &mut game);
    let center = game.overmap_center();
    let snapshot = |game: &Session| Snapshot::for_web(game, Status::default(), Language::En);
    let initial = snapshot(&game);
    let baseline = plain(&initial.screen.body[15].line);
    let terrain = baseline.chars().skip(24).take(15).collect::<String>();
    for (key, scale, width, height) in [
        ('Z', 8, 127, 59),
        ('Z', 4, 255, 119),
        ('Z', 64, 15, 7),
        ('Z', 32, 31, 15),
        ('Z', 16, 63, 29),
        ('z', 32, 31, 15),
        ('z', 64, 15, 7),
        ('z', 4, 255, 119),
        ('z', 8, 127, 59),
        ('z', 16, 63, 29),
    ] {
        table.press(Input::Char(key), &mut game);
        let frame = snapshot(&game);
        assert_eq!(game.overmap_zoom, scale);
        assert_eq!(frame.screen.body.len(), height + 2, "{key}");
        let middle = &frame.screen.body[1 + height / 2].line;
        let row = plain(middle);
        let local = row.chars().skip(width / 2 - 7).take(15).collect::<String>();
        assert_eq!(local, terrain);
        assert_eq!(row.chars().nth(width / 2 - 1), Some('@'));
        let cursor = middle
            .iter()
            .flat_map(|span| span.text.chars().map(move |_| span.bg))
            .nth(width / 2);
        assert_eq!(cursor, Some(Some(4)));
        if width > 15 {
            assert_eq!(row.chars().nth(width - 1), Some('#'));
        }
        assert_eq!(game.overmap_center(), center);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert_eq!(initial.overmap_mini, frame.overmap_mini);
    }

    table.press(Input::Char('>'), &mut game);
    let at = game.overmap_center();
    table.done(
        Command::MapNote {
            at,
            action: NoteAction::Set {
                previous: None,
                text: "Below the entrance".into(),
            },
        },
        &mut game,
    );
    let note = snapshot(&game).map_notes.unwrap();
    table.press(Input::Char('z'), &mut game);
    assert_eq!(snapshot(&game).map_notes.unwrap(), note);
    table.press(Input::Char('f'), &mut game);
    table.press(Input::Left, &mut game);
    assert_eq!(game.overmap_center(), [at[0] - 5, at[1], at[2]]);
    table.press(Input::Esc, &mut game);
    table.press(Input::Char('m'), &mut game);
    assert_eq!(game.overmap_center(), start);
    assert_eq!(game.overmap_step(), 1);
    assert_eq!(game.overmap_zoom, 32);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
}

/// The Stats tab had no numbers, so a player could not see what a point buys.
/// BN prints the values of `set_stats`, which traits change. Compare the lines
/// of a preview with the numbers of BN, and the traits with the started game.
#[test]
fn the_preview_tells_what_each_ability_gives() {
    let (data, maps) = checkout();
    let c = data.character_catalog().unwrap();
    let mut o = CharacterOptions {
        name: Some("Dana".into()),
        map_start: true,
        freeform: true,
        location: Some("sloc_shelter".into()),
        ..Default::default()
    };
    let shown = |o: &CharacterOptions, lang, stat: &str| {
        let preview = c.preview(data, o, 42).unwrap();
        let all = creation::preview(data, &c, lang, o, &preview);
        let lines = all["stat_effects"][stat].as_array().unwrap().clone();
        let texts = lines
            .iter()
            .map(|line| line[0].as_str().unwrap().to_owned());
        texts.collect::<Vec<_>>()
    };
    for (strength, hp, carry, hurt) in [(8, 84, "45.0", "6.0"), (9, 87, "49.0", "6.8")] {
        o.stats.strength = strength;
        let en = shown(&o, Language::En, "strength");
        assert_eq!(en[0], format!("Base HP: {hp}"));
        assert_eq!(en[1], format!("Carry weight: {carry} kg"));
        assert_eq!(en[2], format!("Melee damage bonus: +{hurt}"));
        assert_eq!(
            shown(&o, Language::Ko, "strength")[0],
            format!("기본 HP: {hp}")
        );
    }
    let en = |stat| shown(&o, Language::En, stat).join("|");
    assert!(en("dexterity").starts_with(
        "Melee to-hit bonus: +2.00|Throwing penalty per target's dodge: +25|Ranged penalty: -6|"
    ));
    assert!(en("intelligence").starts_with("Read times: 100%|Skill rust: 0%|Crafting bonus: +8%|"));
    assert!(en("perception").starts_with("Aiming penalty: -14|Night vision bonus: +1.7|"));

    o.traits = ["TOUGH", "BADBACK"].map(String::from).into();
    let game = Session::new(start(data, 42, &o).build(data, Some(maps)).unwrap());
    let world = &game.mission.world;
    let mut parts = world.injuries().unwrap().parts();
    let head = parts
        .find(|(part, _)| *part == crt_core::BodyPart::Head)
        .unwrap();
    let en = shown(&o, Language::En, "strength");
    assert_eq!(en[0], format!("Base HP: {}", head.1.max_hp));
    let carry = world.load().capacity_mg as f64 / 1e6;
    assert_eq!(en[1], format!("Carry weight: {carry:.1} kg"));
    assert_eq!(en[1], "Carry weight: 31.9 kg");
    // Strength 9: (60 + 27) * 1.2.
    assert_eq!(en[0], "Base HP: 104");
    // The game starts with its reader traits as well.
    o.traits = ["FASTREADER"].map(String::from).into();
    o.stats.intelligence = 10;
    let game = Session::new(start(data, 42, &o).build(data, Some(maps)).unwrap());
    let ko = shown(&o, Language::Ko, "intelligence");
    assert_eq!(ko[0], "독서 시간: 72%");
    assert_eq!(game.mission.world.reading_minute(0), 72 * 60);
}

/// Checks: browser campaigns with `MagicalNights` or `Arcana` enable mana and
/// grant playable profession/trait starting spells without requiring
/// `--magical-nights` or giving a free `wizard_beginner`, survive checkpoint
/// save/reload, and leave vanilla `bn` magic disabled. Why: `#213` and `#214`.
/// How: load shipped mod plans through `PowerOptions::prepare_mod_magic`,
/// build via `web::creation::start`, and inspect `magic_enabled`, `max_mana`,
/// `known_spells`, and checkpoint round-trip.
#[test]
fn web_magic_mods_enable_mana_and_grant_starting_spells() {
    let mods_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
    let index = crt_core::mods::ModIndex::discover(&mods_root).unwrap();

    // Vanilla bn stays non-magical.
    let (vanilla_data, vanilla_maps) = checkout();
    let vanilla_opts = CharacterOptions {
        name: Some("Kim".into()),
        scenario: "evacuee".into(),
        profession: "unemployed".into(),
        location: Some("sloc_shelter".into()),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let vanilla = Session::new(
        start(vanilla_data, 42, &vanilla_opts)
            .build(vanilla_data, Some(vanilla_maps))
            .unwrap(),
    );
    assert!(!vanilla.mission.world.magic_enabled());

    // MagicalNights enables magic, grants STORMSHAPER +500 mana and starting spells,
    // does not hand out a free wizard_beginner, and round-trips through checkpoint.
    let mn_plan = index.resolve_existing(&["MagicalNights"]).unwrap();
    let (mut mn_data, mn_maps) = mn_plan.load_with_start_maps().unwrap();
    mn_data.enable_implant_rules();
    crate::mission::PowerOptions::prepare_mod_magic(&mut mn_data, Some(&mn_plan)).unwrap();
    let mn_opts = CharacterOptions {
        name: Some("Storm".into()),
        scenario: "magic_basement".into(),
        profession: "novice_stormshaper".into(),
        location: Some("sloc_magic_basement".into()),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let mut mn_mission = start(&mn_data, 42, &mn_opts)
        .build(&mn_data, Some(&mn_maps))
        .unwrap();
    let mn_compat = crate::compat::Options::default()
        .setup(&mn_data, Some(&mn_plan), None)
        .unwrap();
    crate::compat::activate_with_maps(&mut mn_mission, &mn_data, mn_compat, &[], Some(&mn_maps))
        .unwrap();
    let mn_game = Session::new(mn_mission);
    let world = &mn_game.mission.world;
    assert!(world.magic_enabled());
    assert!(world.max_mana() >= 1500, "got {}", world.max_mana());
    let known: Vec<&str> = world
        .known_spells()
        .map(|(spell, _)| spell.id.as_str())
        .collect();
    assert!(
        !known.is_empty(),
        "expected novice_stormshaper starting spells"
    );
    assert!(
        world
            .instances()
            .all(|it| world.item_id(it.kind) != "wizard_beginner"),
        "web start must not grant a free wizard_beginner"
    );
    let bytes = crate::checkpoint::encode(&mn_data, &mn_game).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["game"]["powers"]["mod_magic"], serde_json::json!(true));
    assert_eq!(
        json["game"]["powers"]["magical_nights"],
        serde_json::json!(false)
    );
    let restored = crate::checkpoint::decode_with_maps(&bytes, &mn_data, &mn_maps).unwrap();
    assert!(restored.mission.world.magic_enabled());

    // Arcana alone enables magic without MagicalNights or wizard_beginner.
    let arc_plan = index.resolve_existing(&["Arcana"]).unwrap();
    let (mut arc_data, arc_maps) = arc_plan.load_with_start_maps().unwrap();
    arc_data.enable_implant_rules();
    crate::mission::PowerOptions::prepare_mod_magic(&mut arc_data, Some(&arc_plan)).unwrap();
    let arc_opts = CharacterOptions {
        name: Some("Arc".into()),
        scenario: "arcane_seeker".into(),
        profession: "arcanist_apprentice".into(),
        location: Some("sloc_shelter".into()),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let arc_chars = arc_data.character_catalog().unwrap();
    let loc = arc_chars.scenarios["arcane_seeker"].allowed_locs[0].clone();
    let arc_opts = CharacterOptions {
        location: Some(loc),
        ..arc_opts
    };
    let mut arc_mission = start(&arc_data, 42, &arc_opts)
        .build(&arc_data, Some(&arc_maps))
        .unwrap();
    let arc_compat = crate::compat::Options::default()
        .setup(&arc_data, Some(&arc_plan), None)
        .unwrap();
    crate::compat::activate_with_maps(
        &mut arc_mission,
        &arc_data,
        arc_compat,
        &[],
        Some(&arc_maps),
    )
    .unwrap();
    let arc_game = Session::new(arc_mission);
    assert!(arc_game.mission.world.magic_enabled());
    let arc_bytes = crate::checkpoint::encode(&arc_data, &arc_game).unwrap();
    let arc_json: serde_json::Value = serde_json::from_slice(&arc_bytes).unwrap();
    assert_eq!(
        arc_json["game"]["powers"]["mod_magic"],
        serde_json::json!(true)
    );
    assert_eq!(
        arc_json["game"]["powers"]["spell_progression"],
        serde_json::Value::Null
    );
    let arc_restored =
        crate::checkpoint::decode_with_maps(&arc_bytes, &arc_data, &arc_maps).unwrap();
    assert!(arc_restored.mission.world.magic_enabled());
}
