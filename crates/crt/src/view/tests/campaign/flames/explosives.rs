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
    screens(&pack, |_, screen| {
        let row = screen.lines().find(|line| line.contains("dynamite (lit)"));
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
    // The log is newest first: the blast is older than the blows it dealt.
    let log: Vec<_> = s
        .history
        .rows()
        .map(|(_, entry)| entry.message.text(Language::En).to_owned())
        .collect();
    let blast = log.iter().position(|line| line.starts_with("Detonation"));
    let blow = log.iter().rposition(|line| line.starts_with("Hit taken"));
    assert!(blast.is_some() && blast > blow && blow.is_some(), "{log:?}");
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

/// Active explosives behind an opaque wall must not appear in `scene.marks`,
/// matching `view/sight.rs` moving-object visibility rules.
#[test]
fn active_explosive_behind_wall_is_hidden_from_scene() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (mut data, maps) = crt_core::Catalog::load_with_maps(&root).unwrap();
    data.enable_implant_rules();
    let data: &'static crt_core::Catalog = Box::leak(Box::new(data));
    let maps: &'static crt_core::MapLibrary = Box::leak(Box::new(maps));
    let temp = std::env::temp_dir().join(format!("crt-blind-charge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(temp.join("maps/0.0.0")).unwrap();
    let stick = json!({"typeid":"dynamite_act","active":true,"charges":9,"turns_active":0});
    let raw = json!({
        "turn": 43200,
        "player": {
            "name": "Explorer",
            "abs_pos": [4, 4, 0],
            "str_max": 8,
            "dex_max": 8,
            "int_max": 8,
            "per_max": 8,
            "stamina": 8000,
            "worn": [{"typeid": "backpack"}],
            "inv": [stick],
            "my_bionics": [
                {"id": "bio_power_storage", "powered": false},
                {"id": "bio_blindfold", "powered": false}
            ],
            "power_level": "90 kJ",
            "max_power_level": "100 kJ"
        }
    });
    std::fs::write(temp.join("test.sav"), format!("# version 30\n{raw}")).unwrap();
    let map = json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]]}]);
    std::fs::write(temp.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&temp.join("test.sav"), data);
    let _ = std::fs::remove_dir_all(&temp);
    let save = save.unwrap();
    let mut mission = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Start::default()
    }
    .prepare(data, Some(maps))
    .unwrap();
    let setup = crate::compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    crate::compat::activate(&mut mission, data, setup, &[]).unwrap();
    mission.activate_start().unwrap();
    let mut s = Session::new(mission);
    let id = s.mission.world.active_explosives()[0].item.unwrap();
    s.replay(&format!(";{id}@66.")).unwrap();
    let bomb = s.mission.world.active_explosives()[0].clone();
    assert_ne!(bomb.position, s.mission.world.player());
    s.mission.world.set_bionic("bio_blindfold", true).unwrap();
    assert!(!s.mission.world.can_see(bomb.position));
    let snapshot = crate::view::snapshot::Snapshot::new(
        &s,
        crate::client::status::Status::default(),
        Language::En,
    );
    assert!(!snapshot.scene.marks.iter().any(|m| m.at == bomb.position));
}
