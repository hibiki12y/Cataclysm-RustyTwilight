//! Import a stick of dynamite that BN had already lit. Every screen that
//! mentions the charge must show the time that is really left.
use super::*;

fn pen(name: &str, items: Value) -> Session<'static> {
    pen_with(name, Start::default(), |raw| {
        raw["player"]["inv"] = items;
        raw["active_monsters"] = json!([]);
    })
}

/// Look at the stick in the pack, aim a throw, cancel it and walk. The
/// warning, the pack and the aim screen follow one clock in both languages
/// and at both sizes, also after a reload. The blast ends all of them.
#[test]
fn an_imported_fuse_counts_down_on_every_screen() {
    let stick = json!({"typeid":"dynamite_act","active":true,"charges":3,"turns_active":0});
    let mut s = pen("lit", json!([stick]));
    let id = s.mission.world.active_explosives()[0].item.unwrap();
    let place = |s: &Session| {
        let p = s.mission.world.player();
        format!("({},{})", p.x, p.y)
    };
    let report = crate::report(&s.mission);
    assert_eq!(report["active_explosives"][0]["detonate_at"], 400);
    assert_eq!(report["active_explosives"][0]["item"], id);
    let here = place(&s);
    shows(&s, &[("폭발까지 4.00s", "Blast in 4.00s"), (&here, &here)]);
    // A burning charge counts seconds in the list, not uses left.
    let mut pack = reload(&s);
    pack.replay(";").unwrap();
    screens(&pack, |lang, screen| {
        let name = lang.text("다이너마이트 (점화됨)", "dynamite (lit)");
        let row = screen.lines().find(|line| line.contains(name));
        let row = row.unwrap_or_else(|| panic!("{screen}"));
        assert!(row.contains("4s") && !row.contains("0/"), "{screen}");
    });
    s.replay(".").unwrap();
    s = reload(&s);
    s.replay(&format!(";{id}")).unwrap();
    shows(&s, &[("신관 3s", "Fuse 3s"), ("반경 6", "radius 6")]);
    // The line under the list names the charge as the row does.
    screens(&s, |_, screen| {
        assert!(!screen.contains("dynamite_act"), "{screen}");
    });
    s.replay("@").unwrap();
    shows(&s, &[("신관 3s", "Fuse 3s"), ("반경 6", "Radius 6")]);
    s.replay("*").unwrap();
    // The charge moves with the survivor.
    s.replay("6").unwrap();
    let left = seconds(400 - s.mission.world.elapsed_moves());
    let there = place(&s);
    assert_ne!(here, there);
    let (ko, en) = (format!("폭발까지 {left}s"), format!("Blast in {left}s"));
    shows(&s, &[(&ko, &en), (&there, &there)]);
    s.replay("...").unwrap();
    assert!(s.mission.world.active_explosives().is_empty());
    let log: Vec<_> = s
        .history
        .rows()
        .map(|(_, entry)| entry.message.text(Language::En).to_owned())
        .collect();
    let blast = log.iter().position(|line| line.starts_with("Detonation"));
    let blow = log
        .iter()
        .rposition(|line| line.starts_with("You are hit by the explosion"));
    assert!(blast.is_some() && blow.is_some(), "{log:?}");
    // One line stands for all parts of the body, as in BN.
    let hits = log.iter().filter(|line| line.contains("Hit taken"));
    assert_eq!(hits.count(), 0, "{log:?}");
    screens(&s, |lang, screen| {
        // The blast line names the charge, not its id.
        assert!(!screen.contains("dynamite_act"), "{screen}");
        assert!(
            !screen.contains(lang.text("폭발까지", "Blast in")),
            "{screen}"
        );
    });
}

/// Throw the stick two squares away and walk on. The sign on the map marks
/// the square where it lies, and the saved replay leads to the same blast.
#[test]
fn a_thrown_imported_charge_is_marked_where_it_lies() {
    let mut s = pen(
        "thrown",
        json!([{"typeid":"dynamite_act","active":true,"charges":9}]),
    );
    let id = s.mission.world.active_explosives()[0].item.unwrap();
    s.replay(&format!(";{id}@66.")).unwrap();
    let bomb = s.mission.world.active_explosives()[0].clone();
    assert_eq!((bomb.detonate_at, bomb.item), (1_000, Some(id)));
    assert_ne!(bomb.position, s.mission.world.player());
    let mut copy = reload(&s);
    for s in [&mut s, &mut copy] {
        screens(s, |_, screen| {
            let map = screen.lines().skip(1).filter(|line| line.contains('^'));
            assert!(map.count() >= 2, "warning and map sign\n{screen}");
        });
        while s.mission.world.elapsed_moves() < bomb.detonate_at {
            assert_eq!(s.mission.world.active_explosives().len(), 1);
            s.replay(".").unwrap();
        }
        assert!(s.mission.world.active_explosives().is_empty());
        assert_eq!(
            s.mission.world.ranged_report().unwrap().impact,
            bomb.position
        );
    }
    assert_eq!(crate::report(&s.mission), crate::report(&copy.mission));
}

/// A burning stick cannot go into a vehicle. Try to load one into a cart and
/// check that the vehicle screen says why.
#[test]
fn a_vehicle_refuses_a_burning_charge_with_the_reason() {
    let stick = json!({"typeid":"dynamite_act","active":true,"charges":9});
    let mut s = pen("stow", json!([stick]));
    let at = s.mission.world.player();
    let beside = crt_core::Direction::ALL
        .into_iter()
        .filter_map(|dir| at.neighbor(dir))
        .find(|&p| {
            let world = &mut s.mission.world;
            let east = crt_core::Direction::East;
            world.spawn_vehicle("shopping_cart", p, east, 0).is_ok()
        });
    assert!(beside.is_some());
    s.replay("$o").unwrap();
    assert!(s.replay(".").is_err());
    shows(
        &s,
        &[(
            "불붙은 폭발물은 실을 수 없습니다.",
            "A burning fuse cannot be stowed.",
        )],
    );
}

/// The first of two sticks kills. No warning for the other one may stay on
/// the screen of a finished game.
#[test]
fn a_death_by_a_blast_ends_the_warning_for_the_next_one() {
    let stick = |charges| json!({"typeid":"dynamite_act","active":true,"charges":charges});
    let mut s = pen("fatal", json!([stick(1), stick(9), stick(1), stick(1)]));
    s.replay("...").unwrap();
    assert!(s.mission.phase.finished());
    assert!(!s.mission.world.active_explosives().is_empty());
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("폭발까지", "Blast in")),
            "{screen}"
        );
    });
}

/// Active explosives behind an opaque wall must not appear in `scene.marks`
/// even when senses are disabled (where `known()` is true for every tile),
/// matching `view/sight.rs` moving-object visibility rules.
#[test]
fn active_explosive_behind_wall_is_hidden_from_scene() {
    let (data, _) = populated_catalog();
    let spec: crt_core::MapSpec = serde_json::from_value(json!({
        "rows": [
            "#######",
            "#..#..#",
            "#.+...#",
            "#..#..#",
            "#######"
        ],
        "fill_ter": "t_floor",
        "terrain": {"#": "t_wall", "+": "t_door_c"}
    }))
    .unwrap();
    let player = Point { x: 1, y: 2 };
    let mut world = World::new(spec.build(data).unwrap(), player).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    let grenade = world
        .give_starting_item(data.item_kind("grenade").unwrap())
        .unwrap();
    let mut s = Session::new(campaign(None).mission);
    s.mission.world = world;
    let status = crate::client::status::Status::default();
    assert!(!s.mission.world.senses_enabled());
    // Arm the grenade, open the door, throw it through, then close the door.
    arm(&mut s, "grenade");
    s.replay(&format!("od;{grenade}@dd.cd")).unwrap();
    let bomb = s.mission.world.active_explosives()[0].clone();
    assert!(!s.mission.world.senses_enabled());
    assert!(!s.mission.world.can_see(bomb.position));
    let closed = crate::view::snapshot::Snapshot::new(&s, status.clone(), Language::En);
    assert!(
        !closed.scene.marks.iter().any(|m| m.at == bomb.position),
        "marks leaked hidden explosive at {:?}: {:?}",
        bomb.position,
        closed.scene.marks
    );
    // Reopening the door makes the active explosive visible again.
    s.replay("od").unwrap();
    assert!(s.mission.world.can_see(bomb.position));
    let opened = crate::view::snapshot::Snapshot::new(&s, status, Language::En);
    assert!(opened.scene.marks.iter().any(|m| m.at == bomb.position));
}

/// What: the log of a lit stick has its ticks, then the blast and who was
/// hit, in both languages. Why: BN describes the sounds of a bomb and prints
/// "You're caught in the explosion!". How: hold a stick for its last turns
/// next to a zombie and read the history.
#[test]
fn a_bomb_is_heard_and_names_its_victims() {
    let stick = json!({"typeid":"dynamite_act","active":true,"charges":2,"turns_active":0});
    let mut s = pen("heard", json!([stick]));
    let world = &mut s.mission.world;
    let beside = world.player().neighbor(crt_core::Direction::East).unwrap();
    world.spawn_monster(beside, "mon_zombie_hulk").unwrap();
    s.replay("...").unwrap();
    let log = |language| -> Vec<String> {
        let rows = s.history.rows();
        rows.map(|(_, entry)| entry.message.text(language).to_owned())
            .collect()
    };
    let has = |language, text: &str| {
        let log = log(language);
        assert!(
            log.iter().any(|line| line.contains(text)),
            "{text}: {log:#?}"
        );
    };
    has(Language::En, "From your position you hear ssss...");
    has(Language::Ko, "치이익이 주변에서 들렸습니다.");
    has(Language::En, "You're caught in the explosion!");
    has(Language::Ko, "폭발에 휘말렸습니다!");
    has(Language::En, "is hit by the explosion, taking");
    has(Language::Ko, "이(가) 폭발에 맞아, ");
    // A blast is no gunshot, although both leave a report.
    let cues = crate::client::sounds::heard_for(&s).sounds;
    assert!(cues.iter().any(|cue| cue.id == "explosion"), "{cues:?}");
    assert!(cues.iter().all(|cue| cue.id != "fire_gun"), "{cues:?}");
}

fn portal_pack(held: u16, packed: &[u16]) -> Session<'static> {
    let armed = |time: u16| json!({"typeid":"mininuke_act","active":true,"charges":time-1});
    let pack = if packed.len() > 1 {
        "backpack_hiking"
    } else {
        "rucksack"
    };
    let mut game = super::super::open_vessel::survivor(
        json!({"str_max":20, "worn":[{"typeid":pack}], "weapon":armed(held),
            "inv":packed.iter().copied().map(armed).collect::<Vec<_>>()}),
        json!([]),
    );
    let world = &mut game.mission.world;
    let zone = world.active_zone().to_owned();
    let at = world.player().neighbor(crt_core::Direction::East).unwrap();
    world
        .place_test_terrain(&zone, at, "t_dimensional_portal")
        .unwrap();
    game
}

fn portal_preview(game: &Session, used: u16, next: u64, left: u16) {
    let translated = |id, name| {
        crate::translate::Tongue::from_po(
            id,
            &format!(
                r#"msgid ""
msgstr ""
"Content-Type: text/plain; charset=UTF-8\n"
"Content-Transfer-Encoding: 8bit\n"
"Plural-Forms: nplurals=1; plural=0;\n"

msgid "mininuke (armed)"
msgid_plural "mininukes (armed)"
msgstr[0] "{name}"
"#
            ),
        )
    };
    for (lang, name) in [
        (Language::En, "mininuke (armed)"),
        (Language::Ko, "소형 핵폭탄 (작동 중)"),
        (translated("ko_KR", "작동하는 소형핵"), "작동하는 소형핵"),
        (
            translated("ja_JP", "小型核爆弾（作動中）"),
            "小型核爆弾（作動中）",
        ),
    ] {
        let list = crate::view::panels::current(game, lang).unwrap();
        let row = list.rows.iter().find(|r| r.selected).unwrap();
        let used = format!("{} #2 ({used}s)", lang.text("사용", "Use"));
        let left = format!("{} #{next} ({left}s)", lang.text("다음 폭발", "Next blast"));
        assert!(
            row.detail.contains(&used) && row.detail.contains(&left),
            "{row:?}"
        );
        assert!(row.cells[0].contains(name), "{row:?}");
        assert_eq!(
            list.rows
                .iter()
                .filter(|r| r.cells[0] == row.cells[0])
                .count(),
            1
        );
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = sized_frame(game, lang, cols, rows);
            assert!(frame.contains(&used) && frame.contains(&left), "{frame}");
        }
    }
}

/// A portal consumes the first physical charge, even if its spare goes off
/// sooner. Swap the two timers, cancel, then confirm from a saved work menu.
#[test]
fn portal_previews_the_consumed_and_remaining_fuses() {
    use super::super::open_vessel::{press, reloaded};
    for (held, packed) in [(16, 3), (3, 16)] {
        let mut game = portal_pack(held, &[packed]);
        let state =
            |game: &Session| serde_json::to_vec(&game.mission.world.snapshot().unwrap()).unwrap();
        let before = state(&game);
        assert_eq!(game.mission.world.weapon_instance(), Some(2));
        press(&mut game, "'");
        portal_preview(&game, held, 3, packed);
        let mut resumed = reloaded(&game);
        portal_preview(&resumed, held, 3, packed);
        press(&mut game, "\u{1b}");
        assert_eq!(state(&game), before);
        assert!(game.commands().is_empty());
        press(&mut resumed, "\n");
        let resumed = reloaded(&resumed);
        let world = &resumed.mission.world;
        assert!(world.victory().is_some());
        assert!(world.instance(2).is_none());
        assert_eq!(world.active_explosives().len(), 1);
        assert_eq!(world.active_explosives()[0].item, Some(3));
        assert_eq!(world.charge_stats(3).unwrap().fuse, packed);
        assert_eq!(world.elapsed_moves(), 0);
    }
}

/// Receiving a third armed copy cannot hide a shorter timer behind the
/// second. Wait one turn before comparing the work preview with the save.
#[test]
fn portal_previews_the_earliest_of_two_spares() {
    use super::super::open_vessel::press;
    let mut game = portal_pack(16, &[10, 3]);
    press(&mut game, ".'");
    portal_preview(&game, 15, 4, 2);
    let mut resumed = reload(&game);
    press(&mut game, "\u{1b}");
    assert_eq!(game.mission.world.active_explosives().len(), 3);
    press(&mut resumed, "\n");
    let world = &resumed.mission.world;
    assert!(world.victory().is_some());
    assert_eq!(world.charge_stats(3).unwrap().fuse, 9);
    assert_eq!(world.charge_stats(4).unwrap().fuse, 2);
}
