//! BN mapbuffer::add_item_or_charges under the native robot item rules:
//! where a deactivated robot's item and ammo land, and where unloaded
//! rounds spill, on the squares that BN's own crowded and lava cases use.
//! Also the state monster::to_item writes on that item.
use super::*;
use crt_core::{
    character::RobotItemState,
    Action,
    Direction::{self, East, South, SouthEast},
};

/// A light turret with 90 rounds east of the survivor, on one submap
/// with the given terrain runs, furniture and floor items. The survivor
/// stands at local (5, 5) and the turret at (6, 5).
fn crowd(terrain: Value, furniture: Value, items: Value) -> BnSave {
    let raw = deployed("mon_turret_light", json!({"9mmfmj":90}));
    crowd_save(raw, terrain, furniture, items)
}

fn crowd_save(raw: Value, terrain: Value, furniture: Value, items: Value) -> BnSave {
    let files = Files::new();
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    let mut row = json!({"version":30,"coordinates":[-1,-1,0],"terrain":terrain});
    if furniture != json!([]) {
        row["furniture"] = furniture;
    }
    if items != json!([]) {
        row["items"] = items;
    }
    files.map(&json!([row]));
    files.write("test.sav", raw);
    files.load().unwrap()
}

fn floor() -> Value {
    json!([["t_floor", 144]])
}

/// Deactivate the turret and return the square it stood on.
fn shut_down(w: &mut World<'static>) -> Point {
    let robot = w.monsters()[0].position;
    w.deactivate_robot(East).unwrap();
    robot
}

fn next(p: Point, dir: Direction) -> Point {
    p.neighbor(dir).unwrap()
}

/// BN's crowded case. The turret stands on an indoor plant (10 L) that
/// already holds 10 rounds; east is NOITEM and south-east is rubble. The
/// 30 L item cannot stay, east refuses it, and the route to the rubble
/// costs 1 + 8 > 8, so it lands south. The 90 rounds fit on the plant
/// and merge into the 10 there, which leaves one stack of 100. A v0.200.0
/// campaign keeps the old drop: both items on the plant, two stacks.
#[test]
fn a_crowded_turret_overflows_south_and_merges_its_rounds() {
    let s = crowd(
        floor(),
        json!([
            [6, 5, "f_indoor_plant"],
            [7, 5, "f_no_item"],
            [7, 6, "f_rubble"]
        ]),
        json!([6,5,[{"typeid":"9mmfmj","charges":10}]]),
    );
    let mut w = reloading(&s);
    let robot = shut_down(&mut w);
    assert!(on(&w, robot, "bot_turret_light").is_empty());
    assert_eq!(on(&w, next(robot, South), "bot_turret_light").len(), 1);
    for dir in [East, SouthEast] {
        assert!(on(&w, next(robot, dir), "bot_turret_light").is_empty());
    }
    assert_eq!(on(&w, robot, "9mmfmj").len(), 1);
    assert_eq!(units(&w, robot, "9mmfmj"), 100);
    assert_eq!(
        w.instances()
            .filter(|it| it.position == Some(robot))
            .count(),
        1
    );
    reloaded(&s, &w);

    let mut old = current(&s);
    let robot = shut_down(&mut old);
    assert_eq!(on(&old, robot, "bot_turret_light").len(), 1);
    assert_eq!(on(&old, robot, "9mmfmj").len(), 2);
    assert_eq!(units(&old, robot, "9mmfmj"), 100);
}

/// BN's lava case. Lava is DESTROY_ITEM, so add_item_or_charges skips the
/// origin and the item overflows east, while spawn_an_item destroys the
/// rounds before they are placed. A v0.200.0 campaign leaves both on the
/// lava, as before.
#[test]
fn a_turret_on_lava_drops_its_item_east_and_loses_its_rounds() {
    let s = crowd(
        json!([["t_floor", 66], "t_lava", ["t_floor", 77]]),
        json!([]),
        json!([]),
    );
    let mut w = reloading(&s);
    let robot = shut_down(&mut w);
    assert_eq!(
        w.instances()
            .filter(|it| it.position == Some(robot))
            .count(),
        0
    );
    assert_eq!(on(&w, next(robot, East), "bot_turret_light").len(), 1);
    assert!(ids(&w, "9mmfmj").is_empty());
    reloaded(&s, &w);

    let mut old = current(&s);
    let robot = shut_down(&mut old);
    assert_eq!(on(&old, robot, "bot_turret_light").len(), 1);
    assert_eq!(units(&old, robot, "9mmfmj"), 90);
}

/// The overflow route allows at most 8 cost. A piano costs 8 to enter, so
/// east of the plant it is reachable (0 + 8) and takes the item, while
/// south-east it is not (1 + 8), and the item lands south. Neither the
/// piano nor the floor is NOITEM or SEALED, so only the route decides.
#[test]
fn the_overflow_route_stops_past_eight() {
    for (furniture, lands) in [
        (json!([[6, 5, "f_indoor_plant"], [7, 5, "f_piano"]]), East),
        (
            json!([
                [6, 5, "f_indoor_plant"],
                [7, 5, "f_no_item"],
                [7, 6, "f_piano"]
            ]),
            South,
        ),
    ] {
        let s = crowd(floor(), furniture, json!([]));
        let mut w = reloading(&s);
        let robot = shut_down(&mut w);
        assert_eq!(
            on(&w, next(robot, lands), "bot_turret_light").len(),
            1,
            "{lands:?}"
        );
        assert_eq!(units(&w, robot, "9mmfmj"), 90);
    }
}

/// A floor without furniture uses BN's DEFAULT_MAX_VOLUME_IN_SQUARE of
/// 1000 L. Five 175 L hauler frames leave room for the 30 L turret, so it
/// stays. Six hold 1050 L, more than the square takes, so it moves east.
#[test]
fn a_bare_floor_holds_one_thousand_liters() {
    for (frames, lands) in [(5, None), (6, Some(East))] {
        let pile: Vec<_> = (0..frames)
            .map(|_| json!({"typeid":"bot_haulerbot"}))
            .collect();
        let s = crowd(floor(), json!([]), json!([6, 5, pile]));
        let mut w = reloading(&s);
        let robot = shut_down(&mut w);
        let at = lands.map_or(robot, |dir| next(robot, dir));
        assert_eq!(on(&w, at, "bot_turret_light").len(), 1, "{frames}");
        assert_eq!(on(&w, robot, "bot_haulerbot").len(), frames);
    }
}

/// BN's valid_limits refuses a square with MAX_ITEM_IN_SQUARE (4096)
/// items, and checks it before a merge. The item comes first, so with
/// 4094 single rounds both stay and the 90 rounds join the first round;
/// with 4095 the item makes the square full and the rounds move east;
/// with 4096 both move east.
#[test]
fn a_square_holds_fewer_than_4096_items() {
    for (pile, item, ammo) in [
        (4094, None, None),
        (4095, None, Some(East)),
        (4096, Some(East), Some(East)),
    ] {
        let rounds: Vec<_> = (0..pile)
            .map(|_| json!({"typeid":"9mmfmj","charges":1}))
            .collect();
        let s = crowd(floor(), json!([]), json!([6, 5, rounds]));
        let mut w = reloading(&s);
        let robot = shut_down(&mut w);
        let at = |dir: Option<Direction>| dir.map_or(robot, |d| next(robot, d));
        assert_eq!(on(&w, at(item), "bot_turret_light").len(), 1, "{pile}");
        assert_eq!(
            units(&w, robot, "9mmfmj"),
            pile + if ammo.is_none() { 90 } else { 0 }
        );
        if ammo.is_some() {
            assert_eq!(units(&w, at(ammo), "9mmfmj"), 90, "{pile}");
        }
    }
}

/// i_add_or_drop spills rounds the survivor cannot carry with
/// add_item_or_charges. On a NOITEM square they overflow to the first
/// square that takes them, east, where the turret stands. When the other
/// squares within two are SEALED rubble, or pianos diagonally adjacent
/// that the route cannot reach (1 + 8), nothing takes them, so BN refuses
/// the unload and nothing changes. The plain floor is the control, where
/// the rounds stay at the feet.
#[test]
fn unloaded_rounds_overflow_from_a_noitem_square() {
    let boxed: Vec<_> = (3..=7)
        .flat_map(|x| (3..=7).map(move |y| (x, y)))
        .map(|(x, y)| {
            let kind = match (x, y) {
                (5, 5) => "f_no_item",
                (4 | 6, 4 | 6) => "f_piano",
                _ => "f_rubble",
            };
            json!([x, y, kind])
        })
        .collect();
    for (furniture, lands) in [
        (json!([]), Some(None)),
        (json!([[5, 5, "f_no_item"]]), Some(Some(East))),
        (Value::Array(boxed), None),
    ] {
        let mut raw = deployed("mon_turret_light", json!({"9mmfmj":90}));
        raw["player"]["worn"] = json!([]);
        raw["player"]["weapon"] = json!({"typeid":"hammer"});
        let s = crowd_save(raw, floor(), furniture, json!([]));
        let mut w = reloading(&s);
        w.set_manual_pickup(true);
        let player = w.player();
        let original = state(&w);
        let result = w.unload_robot(East, "9mmfmj", "9mmfmj");
        match lands {
            Some(dir) => {
                assert_eq!(result.unwrap().moves, 100);
                let at = dir.map_or(player, |d| next(player, d));
                assert_eq!(units(&w, at, "9mmfmj"), 90, "{dir:?}");
                assert!(turret_ammo(&w).is_empty());
                let mut copy = reloading(&s);
                copy.set_manual_pickup(true);
                resume_from(copy, &w);
            }
            None => {
                let error = format!("{:#}", result.unwrap_err());
                assert!(error.contains("can't unload"), "{error}");
                assert_eq!(state(&w), original);
            }
        }
    }
}

/// BN's deactivate_pet drops the battery, the bag contents, the bag and
/// the armor with add_item_or_charges too, before the revert item. Here
/// the survivor stands on a NOITEM square. A carded lifter's battery then
/// overflows to the first ring square, east, which is the mech's own
/// square, with its charge. A v0.200.0 campaign leaves it at the feet.
#[test]
fn a_mech_battery_overflows_from_a_noitem_square() {
    let mut items = json!([{"typeid":"id_industrial"}]);
    items
        .as_array_mut()
        .unwrap()
        .push(json!({"typeid":CELL,"charges":500}));
    let raw = idle("mon_mech_lifter", items);
    let s = crowd_save(raw, floor(), json!([[5, 5, "f_no_item"]]), json!([]));
    for rules in [true, false] {
        let mut w = if rules { reloading(&s) } else { current(&s) };
        w.swipe_robot_card(East).unwrap();
        let cell = ids(&w, CELL)[0];
        w.change_mech_battery(East, MechAction::Insert(cell))
            .unwrap();
        let (player, robot) = (w.player(), w.monsters()[0].position);
        assert_eq!(next(player, East), robot);
        assert!(w.deactivate_robot(East).unwrap().battery);
        let lands = if rules { robot } else { player };
        assert_eq!(on(&w, lands, CELL), [cell], "{rules}");
        assert_eq!(w.battery(cell).unwrap().charges, 500);
        assert_eq!(on(&w, robot, "bot_mech_lifter").len(), 1);
        if rules {
            reloaded(&s, &w);
        }
    }
}

/// The bag contents and the bag also overflow from the survivor's NOITEM
/// square to the hauler's square east, where the armor and the revert
/// item land as before. A v0.200.0 campaign leaves the bag and its
/// contents at the survivor's feet.
#[test]
fn bag_contents_and_the_bag_overflow_from_a_noitem_square() {
    let mut raw = pen("mon_haulerbot", json!([]));
    let m = &mut raw["active_monsters"][0];
    m["storage_item"] = json!({"typeid":"backpack"});
    m["inv"] = json!([{"typeid":"hammer"},{"typeid":"rock"}]);
    m["armor_item"] = json!({"typeid":"jacket_leather"});
    let s = crowd_save(raw, floor(), json!([[5, 5, "f_no_item"]]), json!([]));
    for rules in [true, false] {
        let mut w = if rules { reloading(&s) } else { current(&s) };
        let (player, robot) = (w.player(), w.monsters()[0].position);
        let report = w.deactivate_robot(East).unwrap();
        assert!(report.bag_contents && report.bag && report.armor);
        let lands = if rules { robot } else { player };
        for kind in ["hammer", "rock", "backpack"] {
            assert_eq!(on(&w, lands, kind).len(), 1, "{kind} {rules}");
        }
        for kind in ["jacket_leather", "bot_haulerbot"] {
            assert_eq!(on(&w, robot, kind).len(), 1, "{kind} {rules}");
        }
        if rules {
            reloaded(&s, &w);
        }
    }
}

/// The one inactive light turret item in the world.
fn bot(w: &World) -> u64 {
    let found = ids(w, "bot_turret_light");
    assert_eq!(found.len(), 1);
    found[0]
}

/// A pet light turret at 15 of its HP, named Bolt before shutdown.
fn wounded_pet() -> BnSave {
    let mut raw = deployed("mon_turret_light", json!({"9mmfmj":90}));
    let m = &mut raw["active_monsters"][0];
    m["hp"] = json!(15);
    m["effects"] = json!({"pet":effect("pet",1)});
    native(raw).unwrap()
}

/// monster::to_item gives the item damage 4001 - max(1, 4001 * hp / max),
/// the unique name as `item_label`, and SPAWN_FRIENDLY for a pet. The new
/// rules keep all three on the dropped item through a restore, a pickup
/// and a drop. A v0.200.0 campaign still drops a plain item.
#[test]
fn deactivation_keeps_damage_label_and_pet_mark_on_the_item() {
    let s = wounded_pet();
    let mut w = reloading(&s);
    w.rename_pet(East, "Bolt").unwrap();
    let (hp, max) = (w.monsters()[0].hp, w.monsters()[0].max_hp());
    let damage = 4001 - (4001 * u32::from(hp) / u32::from(max)).max(1);
    assert!(damage > 0);
    let expected = RobotItemState {
        damage,
        label: Some("Bolt".into()),
        friendly: true,
    };
    let report = w.deactivate_robot(East).unwrap();
    assert_eq!(
        (
            report.damage,
            report.label.as_deref(),
            report.friendly_spawn
        ),
        (damage, Some("Bolt"), true)
    );
    assert_eq!(w.robot_item(bot(&w)), Some(&expected));
    let mut w = reloaded(&s, &w);
    let id = bot(&w);
    assert_eq!(w.robot_item(id), Some(&expected));
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    let player = w.player();
    w.apply(Action::Drop {
        id,
        count: 1,
        position: player,
    });
    assert_eq!(on(&w, player, "bot_turret_light"), [id]);
    assert_eq!(w.robot_item(id), Some(&expected));
    reloaded(&s, &w);

    let mut old = current(&s);
    old.rename_pet(East, "Bolt").unwrap();
    old.deactivate_robot(East).unwrap();
    assert_eq!(old.robot_item(bot(&old)), None);
}

/// A full-health robot without a name that is not a pet leaves an item
/// with no state, as BN writes none.
#[test]
fn a_plain_turret_item_has_no_state() {
    let mut raw = deployed("mon_turret_light", json!({"9mmfmj":90}));
    raw["active_monsters"][0]["hp"] = json!(30);
    let s = native(raw).unwrap();
    let mut w = reloading(&s);
    assert_eq!(w.monsters()[0].hp, w.monsters()[0].max_hp());
    let report = w.deactivate_robot(East).unwrap();
    assert_eq!(
        (report.damage, report.label, report.friendly_spawn),
        (0, None, false)
    );
    assert_eq!(w.robot_item(bot(&w)), None);
}

/// The BN fields of a pet turret item at 2001 damage, named Bolt.
fn tagged_bot() -> Value {
    json!({"typeid":"bot_turret_light","damaged":2001,"item_tags":["SPAWN_FRIENDLY"],
        "item_vars":{"item_label":"Bolt"}})
}

/// A native import maps `damaged`, SPAWN_FRIENDLY and `item_label` of a
/// loose robot item into its state, which a restore keeps. A robot item
/// inside a bag, or one that holds something, keeps the old import: the
/// wear is left out with a warning and the rest is dropped. A world without the robot item rules cannot
/// save that state, and a v0.200.0 save revision cannot hold it.
#[test]
fn a_loose_bn_robot_item_imports_its_state() {
    let raw = deployed("mon_turret_light", json!({"9mmfmj":90}));
    let items = json!([
        4, 5, [tagged_bot()],
        4, 6, [{"typeid":"backpack","contents":{"items":[tagged_bot()]}}],
        4, 7, [{"typeid":"bot_turret_light","damaged":2001,"item_vars":{"item_label":"Full"},
            "contents":{"items":[{"typeid":"rock"}]}}]
    ]);
    let s = crowd_save(raw.clone(), floor(), json!([]), items);
    assert!(s
        .warnings()
        .iter()
        .any(|w| w == "Unsupported item wear or reinforcement was omitted."));
    let w = reloading(&s);
    let states: Vec<_> = ids(&w, "bot_turret_light")
        .into_iter()
        .map(|id| w.robot_item(id).cloned())
        .collect();
    let expected = RobotItemState {
        damage: 2001,
        label: Some("Bolt".into()),
        friendly: true,
    };
    assert_eq!(states, [Some(expected.clone()), None, None]);
    let w = reloaded(&s, &w);
    assert_eq!(
        w.robot_item(ids(&w, "bot_turret_light")[0]),
        Some(&expected)
    );

    let error = current(&s).snapshot().unwrap_err();
    assert!(
        format!("{error:#}").contains("robot item rules"),
        "{error:#}"
    );
    let plain = crowd_save(raw, floor(), json!([]), json!([]));
    current(&plain).snapshot().unwrap();

    for (save, accepted) in [(&s, false), (&plain, true)] {
        let mut old = serde_json::to_value(save).unwrap();
        old.as_object_mut()
            .unwrap()
            .remove("native_robot_items")
            .unwrap();
        let old: BnSave = serde_json::from_value(old).unwrap();
        let result = old.build_nearby(data());
        assert_eq!(result.is_ok(), accepted);
        if let Err(error) = result {
            assert!(
                format!("{error:#}").contains("invalid imported BN equipment"),
                "{error:#}"
            );
        }
    }
}

/// Restore a snapshot of `w` with `edit` applied to every saved item of
/// `kind`, in a world with the robot item rules. Return the error, if any.
fn restore_items(
    s: &BnSave,
    w: &World,
    kind: &str,
    edit: impl Fn(&mut serde_json::Map<String, Value>),
) -> Option<String> {
    let mut edited = state(w);
    let mut found = 0;
    visit(&mut edited, "kind", &mut |m| {
        if m["kind"] == kind && m.contains_key("count") {
            edit(m);
            found += 1;
        }
    });
    assert!(found > 0, "{kind}");
    let mut copy = reloading(s);
    let before = state(&copy);
    match copy.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!()) {
        Ok(()) => None,
        Err(error) => {
            assert_eq!(state(&copy), before);
            Some(format!("{error:#}"))
        }
    }
}

/// A restore checks the saved state: damage up to BN's 4000, a label
/// that is not blank, and an item that some robot reverts to. Each bad
/// value is refused without changes, and the matching good value on the
/// same item is accepted.
#[test]
fn a_restore_refuses_bad_robot_item_state() {
    let s = wounded_pet();
    let mut w = reloading(&s);
    w.deactivate_robot(East).unwrap();
    let robot = |state: Value| {
        move |m: &mut serde_json::Map<String, Value>| {
            m.insert("robot".into(), state.clone());
        }
    };
    for (kind, state, accepted) in [
        ("bot_turret_light", json!({"damage":4000}), true),
        ("bot_turret_light", json!({"damage":4001}), false),
        ("bot_turret_light", json!({"label":"Bolt"}), true),
        ("bot_turret_light", json!({"label":" "}), false),
        ("bot_turret_light", json!({}), false),
        ("9mmfmj", json!({"friendly":true}), false),
    ] {
        let error = restore_items(&s, &w, kind, robot(state.clone()));
        assert_eq!(error.is_none(), accepted, "{kind} {state}: {error:?}");
        if let Some(error) = error {
            assert!(error.contains("invalid robot item state"), "{error}");
        }
    }
}

/// BN unloads tools such as a science bot's manhacks one item at a time
/// and stops at the first that fits nowhere. The survivor cannot carry
/// them, the feet are NOITEM, and only the robot's 10 L plant, which
/// already holds eleven 750 ml manhacks, has room: two more fit. The
/// robot keeps the other three, and BN charges no moves for a partial
/// unload. The world then resumes with that state.
#[test]
fn a_partial_tool_unload_keeps_the_rest_and_takes_no_time() {
    let boxed: Vec<_> = (3..=7)
        .flat_map(|x| (3..=7).map(move |y| (x, y)))
        .map(|(x, y)| {
            let kind = match (x, y) {
                (5, 5) => "f_no_item",
                (6, 5) => "f_indoor_plant",
                (4 | 6, 4 | 6) => "f_piano",
                _ => "f_rubble",
            };
            json!([x, y, kind])
        })
        .collect();
    let pile: Vec<_> = (0..11).map(|_| json!({"typeid":"bot_manhack"})).collect();
    let mut raw = deployed("mon_science_bot", json!({"bot_manhack":5}));
    raw["player"]["worn"] = json!([]);
    raw["player"]["weapon"] = json!({"typeid":"hammer"});
    let s = crowd_save(raw, floor(), Value::Array(boxed), json!([6, 5, pile]));
    let mut w = reloading(&s);
    w.set_manual_pickup(true);
    let robot = w.monsters()[0].position;
    let before = w.elapsed_moves();
    let change = w.unload_robot(East, "bot_manhack", "bot_manhack").unwrap();
    assert_eq!((change.count, change.moves), (2, 0));
    assert_eq!(w.elapsed_moves(), before);
    assert_eq!(on(&w, robot, "bot_manhack").len(), 13);
    assert_eq!(
        w.robot_ammo(&w.monsters()[0])
            .into_iter()
            .collect::<Vec<_>>(),
        [("bot_manhack".to_owned(), 3)]
    );
    let mut copy = reloading(&s);
    copy.set_manual_pickup(true);
    let mut w = resume_from(copy, &w);
    let error = format!(
        "{:#}",
        w.unload_robot(East, "bot_manhack", "bot_manhack")
            .unwrap_err()
    );
    assert!(error.contains("can't unload"), "{error}");
}

/// The shipped data with the `extra` records, in a copy named `name`.
/// Each copy is leaked, as a world borrows its catalog for good.
fn extended_catalog(name: &str, extra: Value) -> &'static Catalog {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = tmp.join(format!("bn-robots-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    super::robot_items::link_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        &root,
    );
    fs::write(root.join("test_extra.json"), extra.to_string()).unwrap();
    Box::leak(Box::new(Catalog::load(&root).unwrap()))
}

/// The shipped data with one more furniture, a plant pot of `volume`.
fn shelf_catalog(name: &str, volume: Value) -> &'static Catalog {
    let shelf = json!([{"type":"furniture","id":"f_test_shelf","copy-from":"f_indoor_plant",
        "max_volume":volume}]);
    extended_catalog(&format!("shelf-{name}"), shelf)
}

/// Run `f` with `catalog` as the thread's data.
fn with_catalog<R>(catalog: &'static Catalog, f: impl FnOnce() -> R) -> R {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            CATALOG.with(|c| c.set(None));
        }
    }
    CATALOG.with(|c| c.set(Some(catalog)));
    let _reset = Reset;
    f()
}

/// Build a world with the robot item rules from the turret save under
/// `catalog`, and restore `snapshot` into it, if given.
fn on_catalog(catalog: &'static Catalog, snapshot: Option<&Value>) -> anyhow::Result<Value> {
    with_catalog(catalog, || {
        let s = native(deployed("mon_turret_light", json!({"9mmfmj":90}))).unwrap();
        let mut w = reloading(&s);
        if let Some(snap) = snapshot {
            w.restore_snapshot(&serde_json::from_value(snap.clone())?, |_| unreachable!())?;
        }
        Ok(state(&w))
    })
}

/// The overflow reads furniture `max_volume`, which the legacy terrain
/// checksum leaves out, so the robot item rules bind it. Two catalogs that
/// differ only in one pot's volume refuse each other's snapshot, while the
/// same catalog accepts it.
#[test]
fn the_robot_item_rules_bind_tile_volumes() {
    let small = shelf_catalog("small", json!("10 L"));
    let large = shelf_catalog("large", json!("20 L"));
    assert_eq!(
        small.furniture("f_test_shelf").unwrap().max_volume_ml,
        Some(10_000)
    );
    assert_eq!(
        large.furniture("f_test_shelf").unwrap().max_volume_ml,
        Some(20_000)
    );
    let snapshot = on_catalog(small, None).unwrap();
    on_catalog(small, Some(&snapshot)).unwrap();
    let error = on_catalog(large, Some(&snapshot)).unwrap_err();
    assert!(
        format!("{error:#}").contains("changed animal mount rules"),
        "{error:#}"
    );
}

/// BN reads furniture `max_volume` with volume_reader, which sums signed
/// terms, so "1 L 500 ml", "2L -500ml" and the legacy 6 (250 ml units)
/// are all 1500 ml. A value CRT cannot read, or a negative one, leaves the
/// volume unknown instead of failing the catalog: a v0.200.0 campaign
/// still starts, and only the robot item rules, which read the volume,
/// refuse it. The readable catalog is the control.
#[test]
fn furniture_volumes_sum_their_terms_and_only_the_rules_refuse_a_bad_one() {
    let catalogs: Vec<_> = [
        ("sum", json!("1 L 500 ml"), Some(1500)),
        ("signed", json!("2L -500ml"), Some(1500)),
        ("legacy", json!(6), Some(1500)),
        ("bad", json!("1.5 L"), None),
        ("negative", json!("-1 L"), None),
    ]
    .into_iter()
    .map(|(name, volume, ml)| {
        let data = shelf_catalog(name, volume);
        let shelf = data.furniture("f_test_shelf").unwrap();
        assert_eq!(shelf.max_volume_ml, ml, "{name}");
        data
    })
    .collect();
    for (data, accepted) in [
        (catalogs[0], true),
        (catalogs[3], false),
        (catalogs[4], false),
    ] {
        with_catalog(data, || {
            let s = native(deployed("mon_turret_light", json!({"9mmfmj":90}))).unwrap();
            let mut w = current(&s);
            w.snapshot().unwrap();
            let result = w.enable_native_robot_items();
            assert_eq!(result.is_ok(), accepted);
            assert_eq!(w.native_robot_items_enabled(), accepted);
            if let Err(error) = result {
                assert!(
                    format!("{error:#}").contains("f_test_shelf: invalid max_volume"),
                    "{error:#}"
                );
            }
        });
    }
}
