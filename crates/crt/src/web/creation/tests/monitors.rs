use super::*;
use crate::{
    client::status::Status,
    controls::step_key,
    view::{
        marks::{Mark, Shape, Tone},
        snapshot::Snapshot,
        View,
    },
};
use crt_core::{Direction, SignKind};

fn equipped(scenario: &str, profession: &str, implants: &[&str]) -> Session<'static> {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Robin".into()),
        scenario: scenario.into(),
        profession: profession.into(),
        map_start: true,
        freeform: true,
        bionics: implants.iter().map(|id| (*id).into()).collect(),
        ..Default::default()
    };
    Session::new(start(data, 42, &options).build(data, Some(maps)).unwrap())
}

fn select(game: &mut Session<'_>, id: &str) {
    let index = game
        .mission
        .world
        .installed_bionics()
        .position(|(b, _)| b.id == id)
        .unwrap()
        + 1;
    for key in format!("0b{index}").chars() {
        game.key(key).unwrap();
    }
}

fn reload(game: &Session<'_>) -> Session<'static> {
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, game).unwrap();
    let loaded = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(game.commands(), loaded.commands());
    assert!(bytes == checkpoint::encode(data, &loaded).unwrap());
    loaded
}

fn results(game: &Session<'_>, ko: &str, en: &str) {
    assert_eq!(game.panel().unwrap().id, "blood-analysis");
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = View {
                language,
                color: false,
            }
            .frame(game, cols, rows);
            assert!(frame.contains(language.text(ko, en)), "{frame}");
        }
    }
}

/// Use the charged analyzer on a real infected start. The scan takes no
/// time, leaves the infection alone and survives saving with its list open.
#[test]
fn infection_is_detected_and_the_paid_scan_is_replayable() {
    let new_game = || {
        equipped(
            "infected",
            "unemployed",
            &["bio_power_storage", "bio_blood_anal"],
        )
    };
    let mut game = new_game();
    select(&mut game, "bio_blood_anal");
    game.key('.').unwrap();
    assert_eq!(game.mission.world.bionic_power_j(), 99_900);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game
        .mission
        .world
        .injuries()
        .unwrap()
        .parts()
        .any(|(_, p)| p.infected));
    assert!(game
        .mission
        .world
        .blood_analysis_results()
        .contains(&("Bacterial Infection", false)));
    let mut resumed = reload(&game);
    results(&resumed, "세균 감염", "Bacterial Infection");
    resumed.key('.').unwrap();
    assert!(resumed.panel().is_none());
    assert_eq!(resumed.commands(), game.commands());
    resumed.key('.').unwrap();
    let moves = resumed.mission.world.elapsed_moves();
    assert!(moves > 0);
    select(&mut resumed, "bio_blood_anal");
    resumed.key('.').unwrap();
    assert_eq!(resumed.mission.world.bionic_power_j(), 99_800);
    assert_eq!(resumed.mission.world.elapsed_moves(), moves);
    let mut replay = new_game();
    replay.replay(resumed.commands()).unwrap();
    assert_eq!(replay.mission.world.bionic_power_j(), 99_800);
    assert_eq!(replay.mission.world.elapsed_moves(), moves);
    results(&reload(&replay), "세균 감염", "Bacterial Infection");
}

/// A healthy survivor still pays for a negative result. An unpowered
/// device cannot issue a result, advance the clock or record a command.
#[test]
fn negative_scan_and_unpowered_devices() {
    let mut game = equipped(
        "evacuee",
        "unemployed",
        &["bio_power_storage", "bio_blood_anal"],
    );
    select(&mut game, "bio_blood_anal");
    game.key('.').unwrap();
    results(&game, "효과 없음.", "No effects.");
    assert_eq!(game.mission.world.bionic_power_j(), 99_900);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    for id in ["bio_blood_anal", "bio_alarm"] {
        let mut game = equipped("evacuee", "unemployed", &[id]);
        select(&mut game, id);
        assert!(game.key('.').is_err());
        assert!(game.commands().is_empty());
        assert!(game.panel().is_none());
        assert!(!game.mission.world.bionic_active(id));
        assert_eq!(game.mission.world.bionic_power_j(), 0);
        assert_eq!(game.mission.world.elapsed_moves(), 0);
    }
}

/// BN's motion alarm detects friendly dogs as well as attackers. Restore
/// an active alarm before the dogs move and a triggered one afterwards.
#[test]
fn motion_alarm_charges_for_each_nearby_pet_and_resumes() {
    let mut game = equipped("evacuee", "dog_lover", &["bio_power_storage", "bio_alarm"]);
    select(&mut game, "bio_alarm");
    game.key('.').unwrap();
    assert!(game.mission.world.bionic_active("bio_alarm"));
    assert_eq!(game.mission.world.bionic_power_j(), 99_999);
    let mut game = reload(&game);
    game.key('.').unwrap();
    let world = &game.mission.world;
    let sign = world.implant_sign().unwrap();
    assert_eq!(sign.kind, SignKind::MotionAlarm);
    assert_eq!(sign.second, 1);
    assert_eq!(world.bionic_power_j(), 49_999);
    let mut game = reload(&game);
    assert_eq!(game.mission.world.implant_sign(), Some(sign));
    select(&mut game, "bio_alarm");
    game.key('.').unwrap();
    assert!(!game.mission.world.bionic_active("bio_alarm"));
    game.key('.').unwrap();
    assert_eq!(reload(&game).mission.world.bionic_power_j(), 49_999);
}

/// Open the east grid connection with the lab technician's scanner off.
/// Both clients must quote the built-in meter's price without charging it.
#[test]
fn grid_wiring_previews_the_profession_voltmeter() {
    let mut game = equipped("evacuee", "bionic_labtech", &[]);
    let power = game.mission.world.bionic_power_j();
    game.replay("|w*2").unwrap();
    for language in [Language::Ko, Language::En] {
        let check = |frame: &str| {
            let meter = language.text("내장 전압계", "Built-in voltmeter");
            assert!(
                frame.contains(language.text("전력망 배선", "Grid wiring")),
                "{frame}"
            );
            assert!(frame.contains(&format!("{meter}  10 J")), "{frame}");
            assert!(
                !frame.contains(language.text("전압계를 소지하세요.", "Carry a voltmeter.")),
                "{frame}"
            );
        };
        let web = Snapshot::new(&game, Status::default(), language);
        check(&web.screen.render(false));
        let view = View {
            language,
            color: false,
        };
        for (cols, rows) in [(56, 21), (80, 24)] {
            check(&view.frame(&game, cols, rows));
        }
    }
    assert!(!game.mission.world.bionic_active("bio_electrosense"));
    assert_eq!(game.mission.world.bionic_power_j(), power);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Hide a robot behind thick smoke and switch on the scanner. The red
/// contact is neither a visible enemy nor a target, even under the cursor.
#[test]
fn electrosense_marks_a_contact_without_identifying_or_targeting_it() {
    let mut game = equipped("evacuee", "bionic_labtech", &[]);
    let world = &mut game.mission.world;
    let here = world.player();
    let (direction, at) = Direction::ALL
        .into_iter()
        .find_map(|dir| {
            let at = here.neighbor(dir)?.neighbor(dir)?.neighbor(dir)?;
            world.spawn_monster(at, "mon_copbot").ok()?;
            Some((dir, at))
        })
        .expect("a free square three steps from the shelter spawn");
    world
        .add_field(here.neighbor(direction).unwrap(), FieldKind::Smoke, 3)
        .unwrap();
    assert!(!world.can_see(at));
    let contact = Mark {
        at,
        shape: Shape::Frame,
        tone: Tone::Danger,
        glyph: Some('?'),
    };
    let before = Snapshot::new(&game, Status::default(), Language::En);
    assert!(!before.scene.marks.contains(&contact));
    select(&mut game, "bio_electrosense");
    game.key('.').unwrap();
    for language in [Language::Ko, Language::En] {
        let web = Snapshot::new(&game, Status::default(), language);
        assert!(web.scene.marks.contains(&contact));
        assert_eq!(web.scene.cell(at), before.scene.cell(at));
        assert!(web.nearby.iter().all(|m| {
            i32::from(here.x) + m.dx != i32::from(at.x)
                || i32::from(here.y) + m.dy != i32::from(at.y)
        }));
        assert!(web.scene.monsters.iter().all(|m| m.at != at));
        assert!(!web.scene.ids.iter().any(|id| id == "mon_copbot"));
        let view = View {
            language,
            color: true,
        };
        assert_eq!(
            view.inspect(&game.mission, at),
            language.text(
                "전자기 개체가 있는게 느껴집니다.",
                "You sense an electric critter."
            )
        );
        for (cols, rows) in [(56, 21), (80, 24)] {
            let screen = view.screen(&game, cols, rows);
            assert!(
                screen
                    .body
                    .iter()
                    .flat_map(|row| &row.line)
                    .any(|span| span.fg == Some(Tone::Danger.ink()) && span.text.contains('?')),
                "{}",
                screen.render(false)
            );
        }
    }

    // The survivor has no gun, so the fire key would not open the sight.
    game.begin_aim(None).unwrap();
    for _ in 0..=game.mission.world.monsters().len() {
        assert_ne!(game.aim.unwrap().target, at);
        game.key(']').unwrap();
    }
    let mut cursor = game.aim.unwrap().target;
    for next in cursor.line_to(at) {
        let dir = Direction::ALL
            .into_iter()
            .find(|&d| cursor.neighbor(d) == Some(next))
            .unwrap();
        game.key(step_key(dir)).unwrap();
        cursor = next;
    }
    assert_eq!(game.aim.unwrap().target, at);
    for language in [Language::Ko, Language::En] {
        let web = Snapshot::new(&game, Status::default(), language);
        let aim = web.aim.unwrap();
        let hidden = language.text("보이지 않음", "Out of sight");
        assert_eq!(aim.target_name.as_deref(), Some(hidden));
        assert_eq!(aim.target_hp, None);
        let view = View {
            language,
            color: false,
        };
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = view.frame(&game, cols, rows);
            assert!(frame.contains(hidden), "{frame}");
        }
    }
}

/// A Gangster receives the arm and a box of shells. Extend it with the
/// bionics menu and use the ordinary reload and aim keys in both clients.
#[test]
fn shotgun_arm_uses_the_professions_real_shells_and_fire_modes() {
    let (data, _) = checkout();
    let creator = Creator::new(data, &mut Languages::new(Path::new(""), None)).unwrap();
    let mut game = equipped("evacuee", "bio_gangster", &[]);
    let shots = |game: &Session<'_>| {
        let w = &game.mission.world;
        w.instances()
            .filter(|it| it.position.is_none() && w.item_id(it.kind) == "shot_00")
            .filter_map(|it| w.loose_rounds(it.id))
            .sum::<u16>()
    };
    let supplied = shots(&game);
    assert_eq!(supplied, 20);
    // The profession's pistol belongs in its holster. Wield a carried
    // item ourselves to exercise the occupied-hand warning.
    assert!(game.mission.world.weapon_instance().is_none());
    let world = &game.mission.world;
    let held = world
        .instances()
        .find(|it| {
            it.position.is_none()
                && matches!(world.gear_change(it.id), crt_core::Outcome::Wielded(_))
        })
        .expect("a carried item that can be wielded")
        .id;
    game.replay(&format!(";{held}e")).unwrap();
    assert_eq!(game.mission.world.weapon_instance(), Some(held));
    select(&mut game, "bio_shotgun");
    assert!(game.key('.').is_err());
    for language in [creator.ko, creator.en] {
        let draft = Draft {
            seed: "42".into(),
            character: game.mission.character_options().unwrap().clone(),
        };
        let preview: serde_json::Value = serde_json::from_str(
            &creator
                .preview(draft, Default::default(), language)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(preview["valid"], true);
        assert!(preview["installed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == "bio_shotgun"));
        assert_eq!(preview["power_j"], game.mission.world.bionic_power_j());
        let view = View {
            language,
            color: false,
        };
        let frame = view.frame(&game, 56, 21);
        assert!(
            frame.contains(language.text("팔 산탄총", "Shotgun Arm")),
            "{frame}"
        );
        assert!(
            frame.contains(language.text("무기 넣기", "stow weapon")),
            "{frame}"
        );
    }
    game.cancel();
    if matches!(
        game.mission.world.gear_change(held),
        crt_core::Outcome::Stowed(_)
    ) {
        game.key('=').unwrap();
        assert!(game
            .mission
            .world
            .instance(held)
            .unwrap()
            .position
            .is_none());
    } else {
        game.replay(&format!(";{held}.")).unwrap();
        assert_eq!(
            game.mission.world.instance(held).unwrap().position,
            Some(game.mission.world.player())
        );
    }
    assert!(game.mission.world.weapon().is_none());
    let reserve = game.mission.world.bionic_power_j();
    select(&mut game, "bio_shotgun");
    game.key('.').unwrap();
    assert!(game.mission.world.bionic_active("bio_shotgun"));
    assert_eq!(game.mission.world.bionic_power_j(), reserve - 50);
    assert!(game.mission.world.weapon_instance().is_none());
    game.key(':').unwrap();
    assert_eq!(shots(&game), supplied - 8);
    let mut game = reload(&game);
    game.key('*').unwrap();
    game.key('m').unwrap();
    for language in [creator.ko, creator.en] {
        let name = language.text("바이오닉 산탄총", "bionic shotgun");
        let web = Snapshot::new(&game, Status::default(), language);
        let equipped = web.hud.wielded.unwrap();
        assert_eq!(equipped.name, name);
        assert_eq!(equipped.ammo.as_deref(), Some("8/8"));
        let mode = language.text("연사", "AUTO");
        assert_eq!(equipped.fire_mode.as_deref(), Some(mode));
        assert_eq!(web.aim.unwrap().fire_mode.as_deref(), Some(mode));
        let view = View {
            language,
            color: false,
        };
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = view.frame(&game, cols, rows);
            assert!(frame.contains(name), "{frame}");
            assert!(
                frame.contains("8/8") && frame.contains(&format!("{mode} ×4")),
                "{frame}"
            );
        }
    }
    game.key('*').unwrap();
    let mut game = reload(&game);
    assert_eq!(game.mission.world.wielded_fire_mode(), Some("AUTO"));
    select(&mut game, "bio_shotgun");
    game.key('.').unwrap();
    let mut game = reload(&game);
    assert!(game.mission.world.wielded_ranged().is_none());
    select(&mut game, "bio_shotgun");
    game.key('.').unwrap();
    assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, 8);
    assert_eq!(shots(&game), supplied - 8);
}

fn remote_menu(game: &Session<'_>, creator: &Creator<'_>, drone: Option<u32>) {
    let world = &game.mission.world;
    assert_eq!(world.remote_vehicle(), drone);
    assert_eq!(world.bionic_active("bio_remote"), drone.is_some());
    for language in [creator.ko, creator.en] {
        let state = if drone.is_some() {
            language.text("켬", "On")
        } else {
            language.text("끔", "Off")
        };
        let name = language.text("원격조종", "Remote Controller");
        let target = if drone.is_some() {
            language.text("배달 드론", "Delivery Drone")
        } else {
            language.text("연결 가능한 차량 없음", "No vehicle in range")
        };
        let cost = language.text("연결 1 kJ · 24초마다 1 kJ", "Link 1 kJ · 1 kJ every 24 s");
        let check = |frame: &str| {
            assert!(
                frame.lines().any(|line| line.trim_start().starts_with('>')
                    && line.contains(state)
                    && line.contains(name)),
                "{frame}"
            );
            assert!(frame.contains(cost) && frame.contains(target), "{frame}");
        };
        check(
            &Snapshot::new(game, Status::default(), language)
                .screen
                .render(false),
        );
        let view = View {
            language,
            color: false,
        };
        for (cols, rows) in [(56, 21), (80, 24)] {
            check(&view.frame(game, cols, rows));
        }
    }
}

/// The web editor gives the robot technician a folded drone and a single
/// controller. Without a vehicle the menu must refuse the link for free.
#[test]
fn drone_operator_previews_and_resumes_an_idle_remote() {
    let (data, maps) = checkout();
    let creator = Creator::new(data, &mut Languages::new(Path::new(""), None)).unwrap();
    let draft = || Draft {
        seed: "42".into(),
        character: CharacterOptions {
            name: Some("Robin".into()),
            scenario: "evacuee".into(),
            profession: "drone_op".into(),
            ..Default::default()
        },
    };
    for language in [creator.ko, creator.en] {
        let catalog: serde_json::Value = serde_json::from_str(creator.catalog(language)).unwrap();
        let remote = catalog["bionics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == "bio_remote")
            .unwrap();
        assert_eq!(
            remote["name"],
            language.text("원격조종", "Remote Controller")
        );
        let preview: serde_json::Value = serde_json::from_str(
            &creator
                .preview(draft(), Default::default(), language)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(preview["valid"], true);
        assert_eq!(preview["power_j"], 100_000);
        assert_eq!(
            preview["installed"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|id| *id == "bio_remote")
                .count(),
            1
        );
        assert!(preview["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["name"] == language.text("배달 드론", "delivery drone")));
    }
    let (seed, character) = creator.validate(draft()).unwrap();
    let mut game = creator
        .session(maps, seed, &character, creator.ko, None)
        .unwrap();
    select(&mut game, "bio_remote");
    let mut game = reload(&game);
    remote_menu(&game, &creator, None);
    assert!(game.key('.').is_err());
    assert_eq!(game.mission.world.bionic_power_j(), 100_000);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
    remote_menu(&game, &creator, None);
}

/// Unfold the profession's real drone via the item panel. Connecting,
/// restoring both endpoints and disconnecting must consume just one charge.
#[test]
fn drone_operator_links_the_unfolded_drone_and_restores_both_ends() {
    let (data, _) = checkout();
    let creator = Creator::new(data, &mut Languages::new(Path::new(""), None)).unwrap();
    let mut game = equipped("evacuee", "drone_op", &[]);
    let world = &game.mission.world;
    assert!(world.remote_controller_item().is_none());
    let drone = world
        .item_uses()
        .into_iter()
        .find(|it| {
            world.item_id(it.kind) == "delivery_drone_item" && it.action.action == "unfold_vehicle"
        })
        .expect("the carried delivery drone");
    let row = crate::controls::uses::row(&drone).unwrap();
    // BN `unfold_vehicle_iuse` asks nothing, puts the vehicle under the
    // survivor and returns to the map.
    let pad = world.player();
    game.open_panel("use-item").unwrap();
    game.pick("use-item", row, '.').unwrap();
    assert_eq!(game.mode, crate::controls::Mode::Move);
    let mut game = reload(&game);
    let world = &game.mission.world;
    assert!(world.instance(drone.item).is_none());
    let vehicle = world.vehicle_at(pad).unwrap();
    assert_eq!(vehicle.prototype, "delivery_drone");
    let id = vehicle.id;
    assert_eq!(world.bionic_remote_target(), Some(id));
    let reserve = world.bionic_power_j();
    select(&mut game, "bio_remote");
    game.key('.').unwrap();
    assert_eq!(game.mission.world.remote_vehicle(), Some(id));
    let mut game = reload(&game);
    assert_eq!(game.mission.world.bionic_power_j(), reserve - 1_000);
    assert!(game.mission.world.vehicle(id).unwrap().engine_on);
    select(&mut game, "bio_remote");
    remote_menu(&game, &creator, Some(id));
    game.key('.').unwrap();
    let game = reload(&game);
    assert!(!game.mission.world.bionic_active("bio_remote"));
    assert!(game.mission.world.remote_vehicle().is_none());
    assert!(!game.mission.world.vehicle(id).unwrap().engine_on);
    assert_eq!(game.mission.world.bionic_power_j(), reserve - 1_000);
}

/// What: a use that asks for a direction returns to the map when it is done,
/// and Esc on the question leaves the item alone. Why: BN closes every menu
/// before it acts; the use list stayed open. How: place a brazier in a new
/// world with the direction key only, then load the save.
#[test]
fn a_use_with_a_direction_ends_on_the_map() {
    let mut game = equipped("evacuee", "drone_op", &[]);
    let world = &mut game.mission.world;
    let kind = world.map().catalog().item_kind("brazier").unwrap();
    let brazier = world.give_starting_item(kind).unwrap();
    let (key, at) = "hjklyubn"
        .chars()
        .find_map(|key| {
            let way = crate::controls::direction_for_key(key)?;
            let at = world.player().neighbor(way)?;
            let free = world.clone().deploy_furniture(brazier, at).is_ok();
            free.then_some((key, at))
        })
        .expect("a free square");
    let uses = game.mission.world.item_uses();
    let used = uses.iter().find(|it| it.item == brazier).unwrap();
    let row = crate::controls::uses::row(used).unwrap();
    for (key, placed) in [('\u{1b}', false), (key, true)] {
        game.open_panel("use-item").unwrap();
        game.pick("use-item", row, '.').unwrap();
        assert!(game.choosing_use_square());
        game.key(key).unwrap();
        assert!(!game.choosing_use_square());
        assert_eq!(game.mission.world.instance(brazier).is_none(), placed);
        if placed {
            assert_eq!(game.mode, crate::controls::Mode::Move);
        } else {
            game.cancel();
        }
    }
    let cell = game.mission.world.map().at(at).unwrap();
    assert!(cell.furniture.is_some());
    reload(&game);
}
