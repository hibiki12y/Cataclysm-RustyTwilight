use super::*;
use crate::TrapBlock;

fn prepare(mut world: World<'static>, seed: u64) -> World<'static> {
    world
        .enable_vehicles(catalog().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    world.enable_traps(seed).unwrap();
    world.enable_vehicle_hazards(seed).unwrap();
    world
        .enable_trap_deployment(catalog().recipe_catalog().unwrap())
        .unwrap();
    world
}
fn ready(ground: &str, trap: &'static str) -> World<'static> {
    prepare(initial(ground, trap), 8)
}
fn give(w: &mut World<'_>, item: &str) -> u64 {
    w.give_starting_item(catalog().item_kind(item).unwrap())
        .unwrap()
}
fn reload(w: &World<'_>, mut initial: World<'static>) -> World<'static> {
    initial
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(w), saved(&initial));
    initial
}
fn custom(tiles: &[(usize, &str)]) -> World<'static> {
    let data = catalog();
    let mut cells = vec![
        Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None
        };
        21
    ];
    for &(idx, name) in tiles {
        cells[idx].terrain = data.terrain(name).unwrap();
    }
    prepare(
        armed(World::new(Map::from_cells(data, 7, 3, cells), START).unwrap()),
        8,
    )
}

/// Resolve real BN actions, including two glass tools with one result. A
/// device whose trigger CRT cannot simulate must never consume the tool.
#[test]
fn deployment_catalog_and_unimplemented_triggers() {
    let data = catalog();
    let tools = data
        .item_ids()
        .filter_map(|id| Some((id, data.item_definition(id)?.trap_tool.as_ref()?)))
        .collect::<Vec<_>>();
    assert_eq!(tools.len(), 34);
    assert_eq!(tools.iter().filter(|(_, t)| t.bury.is_some()).count(), 3);
    assert_eq!(
        tools.iter().filter(|(_, t)| t.needs_solid_neighbor).count(),
        7
    );
    let mut w = ready("t_floor", "");
    for (name, tool) in &tools {
        assert!(data.trap(&tool.surface.trap).is_some());
        give(&mut w, name);
    }
    let rows = w.trap_choices(EAST);
    assert_eq!(rows.len(), tools.len());
    assert_eq!(rows.iter().filter(|r| r.trap == "tr_glass").count(), 2);
    let blocked = rows
        .iter()
        .filter(|r| r.blocked == Some(TrapBlock::Unsupported))
        .collect::<Vec<_>>();
    assert_eq!(
        blocked.iter().map(|r| r.item).collect::<Vec<_>>(),
        ["manhack_hatch", "sprinkler_trap", "telepad", "tesla_wire"]
    );
    let before = saved(&w);
    for row in blocked {
        assert!(w.deploy_trap(EAST, row.instance, false).is_err());
    }
    assert_eq!(saved(&w), before);
}

/// Place the middle object of a stack on a spent native trap. Its siblings
/// and the two independent recovery drops must survive repeated reuse and load.
#[test]
fn deployment_consumes_the_selected_id_and_reuses_a_cleared_site() {
    let mut w = ready("t_floor", "tr_nailboard");
    let board = catalog().item_kind("board_trap").unwrap();
    let first = w.insert_items(board, 3, None).unwrap();
    let initial = w.clone();
    let before = saved(&w);
    assert_eq!(w.trap_choices(EAST)[0].blocked, Some(TrapBlock::Occupied));
    assert!(w.deploy_trap(EAST, first, false).is_err());
    assert_eq!(saved(&w), before);
    assert_eq!(w.disarm_trap(EAST).unwrap(), TrapOutcome::Disarmed);
    let row = w.trap_choices(EAST)[1];
    assert_eq!((row.moves, row.practice), (150, 2));
    assert_eq!(w.deploy_trap(EAST, first + 1, false).unwrap(), Some(EAST));
    assert!(w.confirms_deployment(EAST, u64::from(row.elapsed)));
    assert_eq!(w.elapsed_moves(), 100 + u64::from(row.elapsed));
    assert!(w.instance(first).is_some() && w.instance(first + 2).is_some());
    assert!(w.instance(first + 1).is_none());
    assert!(w.dangerous_trap(EAST));
    let mut w = reload(&w, initial.clone());
    assert_eq!(w.disarm_trap(EAST).unwrap(), TrapOutcome::Disarmed);
    assert_eq!(w.items_at(EAST), &[(board, 2)]);
    let mut w = reload(&w, initial.clone());
    w.deploy_trap(EAST, first, false).unwrap();
    let w = reload(&w, initial);
    assert_eq!(w.trap_area().unwrap().installed.len(), 1);
    assert_eq!(w.known_trap(EAST).unwrap().id, "tr_nailboard");
    assert_eq!(w.count(board), 1);
}

/// A preview of a hidden mine looks like bare ground. Physical confirmation
/// detonates it without taking the board or spending its placement moves.
#[test]
fn deployment_does_not_probe_hidden_traps() {
    let mut w = prepare(initial("t_floor", "tr_landmine_buried"), 40);
    let mut safe = prepare(initial("t_floor", ""), 40);
    let id = give(&mut w, "board_trap");
    give(&mut safe, "board_trap");
    let initial = w.clone();
    assert_eq!(w.trap_choices(EAST), safe.trap_choices(EAST));
    assert_eq!(saved(&initial), saved(&w));
    assert_eq!(w.deploy_trap(EAST, id, false).unwrap(), None);
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(w.trap_event().unwrap().outcome, TrapOutcome::Triggered);
    assert!(w.damage_taken() > 0);
    assert!(w.instance(id).is_some() && w.known_trap(EAST).is_none());
    reload(&w, initial);
}

/// What: triggering a 0-delay hidden trap during `deploy_trap` settles any
/// killed resident (including active quest state) and prunes dangling
/// conjurations before returning.
/// Why: otherwise a dead resident with an active quest or a destroyed conjured
/// item makes the save unloadable (`community/save.rs:261`, `arcana.rs:336`).
/// How: enable community, spawn a 1-HP resident on the buried landmine with an
/// active quest, insert a conjuration entry for a missing item id, deploy onto
/// the mine, and verify the resident is dead, the conjuration is pruned, and
/// `reload` succeeds.
#[test]
fn deployment_zero_delay_trap_settles_dead_resident_and_conjuration() {
    let people = crate::community::CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"friend","name_suffix":"friend","class":"helper","faction":"camp","mission_offered":"m_test"},
            {"type":"mission_definition","id":"m_test","name":{"str":"Test"},"goal":"MGOAL_FIND_ITEM","item":"rock","count":1,"difficulty":1,"value":100,"origins":["ORIGIN_SECONDARY"]}
        ])
        .to_string(),
    )
    .unwrap();
    let setup = || {
        let mut w = level("t_floor", "tr_landmine_buried");
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w = prepare(armed(w), 40);
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_magic(10, &[]).unwrap();
        w.enable_community(&people).unwrap();
        w
    };
    let base = setup();
    let mut w = setup();
    let npc = w.spawn_npc("friend", EAST).unwrap();
    w.npc_mut(npc).hp = 1;
    w.npc_mut(npc).quest = Some(crate::community::Quest {
        native_uid: None,
        followup_of: None,
        id: "m_test".into(),
        status: crate::community::QuestStatus::Active,
        kills: 0,
        deadline: None,
        accepted_at: Some(0),
        evidence: None,
    });
    let id = give(&mut w, "board_trap");
    w.magic.as_mut().unwrap().creations.insert(
        999_999,
        crate::world::magic::SpellStatus {
            spell: "none".into(),
            level: 0,
            intensity: 1,
            seconds: 10,
        },
    );
    assert_eq!(w.deploy_trap(EAST, id, false).unwrap(), None);
    assert_eq!(w.elapsed_moves(), 0);
    assert!(!w.npc(npc).unwrap().alive());
    assert_eq!(
        w.npc(npc).unwrap().quest.as_ref().unwrap().status,
        crate::community::QuestStatus::Failed
    );
    assert!(w.magic.as_ref().unwrap().creations.is_empty());
    reload(&w, base);
}

/// A shovel on the ground cannot authorize burial. Carried DIG 3 offers a
/// separate paid variant only where BN defines a digging result.
#[test]
fn deployment_burial_uses_the_correct_terrain_quality_and_cost() {
    for item in ["beartrap", "landmine", "mine_incendiary"] {
        let mut w = ready("t_dirt", "");
        let id = give(&mut w, item);
        w.place_single_by_id(EAST, "shovel").unwrap();
        assert_eq!(w.trap_choices(EAST).len(), 1);
        assert!(w.deploy_trap(EAST, id, true).is_err());
        let shovel = give(&mut w, "shovel");
        let rows = w.trap_choices(EAST);
        assert_eq!(rows.len(), 2, "{item}");
        assert_eq!((rows[0].moves, rows[0].practice), (200, 4));
        assert_eq!((rows[1].moves, rows[1].practice), (275, 7));
        assert_eq!(w.trap_choices(START).len(), 1);
        let base = w.clone();
        w.deploy_trap(EAST, id, true).unwrap();
        assert_eq!(w.elapsed_moves(), u64::from(rows[1].elapsed));
        let w = reload(&w, base);
        assert!(w.instance(shovel).is_some());
        assert_eq!(w.known_trap(EAST).unwrap().id, rows[1].trap);
    }
}

/// BN checks opposing pairs on four axes. Two walls meeting at a corner
/// are insufficient, whereas diagonal anchor points work.
#[test]
fn deployment_wire_requires_opposing_supports() {
    for (walls, allowed) in [
        (vec![2, 10], false),
        (vec![3, 15], true),
        (vec![2, 16], true),
    ] {
        let mut w = custom(&walls.into_iter().map(|i| (i, "t_wall")).collect::<Vec<_>>());
        let id = give(&mut w, "tripwire");
        let before = saved(&w);
        if allowed {
            w.deploy_trap(EAST, id, false).unwrap();
            assert_eq!(w.known_trap(EAST).unwrap().id, "tr_tripwire");
        } else {
            assert_eq!(w.trap_choices(EAST)[0].blocked, Some(TrapBlock::Supports));
            assert!(w.deploy_trap(EAST, id, false).is_err());
            assert_eq!(saved(&w), before);
        }
    }
    let mut w = ready("t_wall", "");
    give(&mut w, "beartrap");
    assert_eq!(w.trap_choices(EAST)[0].blocked, Some(TrapBlock::Surface));
}

/// The underwater flag belongs to each tool. Use a real submerged actor,
/// then check a foldable cot can be set and taken down underfoot on dry land.
#[test]
fn deployment_underwater_and_underfoot_are_independent() {
    let mut w = custom(&[(8, "t_water_cube")]);
    w.enable_mobility(0).unwrap();
    assert!(w.oxygen().is_some());
    let mine = give(&mut w, "landmine");
    let board = give(&mut w, "board_trap");
    assert_eq!(w.trap_choices(EAST)[0].blocked, Some(TrapBlock::Underwater));
    assert!(w.deploy_trap(EAST, mine, false).is_err());
    w.deploy_trap(EAST, board, false).unwrap();
    assert!(w.instance(mine).is_some());
    let mut w = ready("t_floor", "");
    let id = give(&mut w, "cot");
    let board = give(&mut w, "board_trap");
    let initial = w.clone();
    assert!(w.deploy_trap(START, board, false).is_err());
    assert_eq!(w.deploy_trap(START, id, false).unwrap(), Some(START));
    let mut w = reload(&w, initial.clone());
    assert_eq!(w.disarm_trap(START).unwrap(), TrapOutcome::Disarmed);
    assert_eq!(w.elapsed_moves(), 100);
    assert_eq!(w.item_id(w.item_at(START).unwrap()), "cot");
    reload(&w, initial);
}

/// The motor sits two squares away with eight active blades. Only a
/// successful motor disarm can clear the whole installation and yield parts.
#[test]
fn deployment_blade_footprint_is_atomic_and_recoverable() {
    let mut w = ready("t_floor", "");
    let blade = give(&mut w, "blade_trap");
    let initial = w.clone();
    let north = START.neighbor(crate::Direction::North).unwrap();
    assert_eq!(w.trap_choices(north)[0].blocked, Some(TrapBlock::NoRoom));
    assert!(w.deploy_trap(north, blade, false).is_err());
    assert_eq!(saved(&w), saved(&initial));
    assert_eq!(w.deploy_trap(EAST, blade, false).unwrap(), Some(BEYOND));
    assert_eq!(w.known_traps().count(), 9);
    assert_eq!(w.known_trap(BEYOND).unwrap().id, "tr_engine");
    assert_eq!(w.known_trap(EAST).unwrap().id, "tr_blade");
    assert!(!w.can_disarm_trap(EAST));
    let mut w = reload(&w, initial.clone());
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    for _ in 0..10 {
        if w.disarm_trap(BEYOND).unwrap() == TrapOutcome::Disarmed {
            break;
        }
    }
    assert_eq!(w.known_traps().count(), 0);
    assert_eq!(w.trap_event().unwrap().recovered, 4);
    assert!(w
        .items_at(BEYOND)
        .contains(&(catalog().item_kind("blade").unwrap(), 2)));
    reload(&w, initial);
}

/// Save with a deployed board on a parked floor. A forged source id,
/// placement, timing, burial, or duplicate footprint must fail atomically.
#[test]
fn deployment_parked_floor_and_forged_receipts() {
    let mut w = ready("t_floor", "");
    let board = give(&mut w, "board_trap");
    let live = give(&mut w, "caltrops");
    let initial = w.clone();
    w.deploy_trap(EAST, board, false).unwrap();
    w.enter_zone("cellar", Some(level("t_floor", ""))).unwrap();
    let snapshot = saved(&w);
    for (field, value) in [
        ("instance", json!(live)),
        ("instance", json!(0)),
        ("buried", json!(true)),
        ("item", json!("rock")),
        ("started", json!(1)),
        ("elapsed", json!(999)),
        ("center", json!({"x":6,"y":2})),
        ("origin", json!({"x":99,"y":8})),
    ] {
        let mut forged = snapshot.clone();
        let entry = &mut forged["traps"]["areas"]["valley"]["installed"][0];
        assert_eq!(entry["instance"], board);
        entry[field] = value;
        let mut fresh = initial.clone();
        let snapshot: WorldSnapshot = serde_json::from_value(forged).unwrap();
        assert!(
            fresh
                .restore_snapshot(&snapshot, |_| Ok(level("t_floor", "")))
                .is_err(),
            "{field}"
        );
        assert_eq!(saved(&fresh), saved(&initial));
    }
    let mut duplicate = snapshot.clone();
    duplicate["traps"]["areas"]["cellar"]["installed"] =
        snapshot["traps"]["areas"]["valley"]["installed"].clone();
    let duplicate: WorldSnapshot = serde_json::from_value(duplicate).unwrap();
    let mut fresh = initial;
    assert!(fresh
        .restore_snapshot(&duplicate, |_| Ok(level("t_floor", "")))
        .is_err());
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| Ok(level("t_floor", "")))
        .unwrap();
    assert_eq!(saved(&fresh), snapshot);
    assert!(fresh.known_trap(EAST).is_none());
    fresh.enter_zone("valley", None).unwrap();
    assert!(fresh.dangerous_trap(EAST));
}

/// A wielded board may be set directly. A pursuer stepping into it during
/// setup uses the normal trap damage path before the next player command.
#[test]
fn deployment_is_live_while_monsters_spend_the_setup_time() {
    let mut w = ready("t_floor", "");
    let board = give(&mut w, "board_trap");
    w.wield_starting_item(board).unwrap();
    w.spawn_monster(BEYOND, "mon_zombie").unwrap();
    let initial = w.clone();
    let hp = w.monsters()[0].hp;
    w.deploy_trap(EAST, board, false).unwrap();
    assert!(w.weapon_instance().is_none() && w.instance(board).is_none());
    assert!(w.monsters()[0].hp < hp);
    assert_eq!(
        w.trap_event().unwrap().monster.as_deref(),
        Some("mon_zombie")
    );
    reload(&w, initial);
}
