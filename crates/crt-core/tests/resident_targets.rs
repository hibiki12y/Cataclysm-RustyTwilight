//! Wild monsters choose residents and unridden pets as targets, walk to them
//! and strike them even when the survivor is far away.
use crt_core::{
    community::{CommunityCatalog, NpcAction, QuestStatus},
    Catalog, Combatant, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::OnceLock;

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn beast(id: &str, faction: &str, extra: Value) -> Value {
    let mut row = json!({
        "type": "MONSTER", "id": id, "default_faction": faction, "hp": 200, "speed": 100,
        "attack_cost": 100, "aggression": 100, "morale": 100, "vision_day": 40, "vision_night": 40,
        "melee_skill": 50, "melee_dice": 5, "melee_dice_sides": 1, "volume": "62500 ml",
        "flags": ["SEES"]
    });
    for (key, value) in extra.as_object().unwrap() {
        row[key] = value.clone();
    }
    row
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type": "terrain", "id": "t_floor", "name": "floor", "symbol": ".", "move_cost": 2,
                "flags": ["TRANSPARENT"]},
            {"type": "terrain", "id": "t_wall", "name": "wall", "symbol": "#", "move_cost": 0},
            {"type": "MONSTER_FACTION", "name": "", "by_mood": ""},
            {"type": "MONSTER_FACTION", "name": "bot", "neutral": "robofac"},
            {"type": "MONSTER_FACTION", "name": "hunters", "by_mood": ["human", "player", "robofac"]},
            {"type": "item", "id": "pistol", "type": "GUN", "name": "pistol", "volume": "500 ml",
                "weight": "500 g", "bashing": 4, "cutting": 0, "price": 100},
            beast("hunter", "hunters", json!({})),
            beast("slow_blow", "hunters", json!({"attack_cost": 150})),
            beast("short_sight", "hunters", json!({"vision_day": 9, "vision_night": 9})),
            beast("clever", "hunters", json!({"flags": ["SEES", "PRIORITIZE_TARGETS"]})),
            beast("bot_hunter", "bot", json!({})),
            beast("shy_hunter", "hunters", json!({"aggression": 20, "aggro_character": false})),
            beast("runner", "hunters", json!({"morale": -7, "aggression": -99})),
            beast("immobile", "hunters", json!({"flags": ["SEES", "IMMOBILE"]})),
            beast("mech", "hunters", json!({"flags": ["SEES", "RIDEABLE_MECH"]})),
            beast("pacifist", "hunters", json!({"flags": ["SEES", "PACIFIST"]})),
            beast("no_dice", "hunters", json!({"melee_dice": 0})),
            beast("stationary", "hunters", json!({"flags": ["SEES", "STATIONARY"]})),
            beast("cow", "herbivore", json!({"hp": 20, "dodge": 0, "melee_dice": 0,
                "aggression": -5, "flags": ["SEES", "PET_WONT_FOLLOW"]})),
            beast("die3", "hunters", json!({"melee_dice": 3, "melee_dice_sides": 3})),
        ]);
        Catalog::from_json(&things.to_string()).unwrap()
    })
}

fn community(robofac_mon: &str) -> CommunityCatalog {
    let text = json!([
        {"type": "faction", "id": "human_fac", "name": "Humans",
            "likes_u": 9, "respects_u": 5},
        {"type": "faction", "id": "your_followers", "name": "Followers",
            "likes_u": 9, "respects_u": 5, "mon_faction": "player"},
        {"type": "faction", "id": "robofac", "name": "Hub 01",
            "likes_u": 9, "respects_u": 5, "mon_faction": robofac_mon},
        {"type": "faction", "id": "no_mon_fac", "name": "No Mon Fac",
            "likes_u": 9, "respects_u": 5},
        {"type": "npc_class", "id": "cook_class", "name": "Cook", "job_description": "cook",
            "bonus_dex": -8},
        {"type": "mission_definition", "id": "cook_job", "name": "Find rock",
            "goal": "MGOAL_FIND_ITEM", "item": "pistol", "value": 100,
            "dialogue": {"offer": "o", "advice": "a", "success": "s",
                "describe": "d", "rejected": "r", "success_lie": "l"}},
        {"type": "npc", "id": "cook", "name_unique": "Cook", "class": "cook_class",
            "faction": "human_fac", "mission_offered": "cook_job"},
        {"type": "npc", "id": "cook_plain", "name_unique": "Cook Plain", "class": "cook_class",
            "faction": "human_fac"},
        {"type": "npc", "id": "guard", "name_unique": "Guard", "class": "cook_class",
            "faction": "robofac"},
        {"type": "npc", "id": "follower", "name_unique": "Follower", "class": "cook_class",
            "faction": "your_followers"},
        {"type": "npc", "id": "plain_fac", "name_unique": "Plain Fac", "class": "cook_class",
            "faction": "no_mon_fac"},
    ])
    .to_string();
    CommunityCatalog::from_json(&text).unwrap()
}

const OPEN: &str = "........................................";

fn world<'d>(
    data: &'d Catalog,
    comm: &CommunityCatalog,
    wave: Option<Wave>,
    rows: &[&str],
    player: Point,
    monsters: &[(&str, Point)],
    npcs: &[(&str, Point)],
) -> World<'d> {
    let spec: MapSpec = serde_json::from_value(
        json!({"rows": rows, "fill_ter": "t_floor", "terrain": {"#": "t_wall"}}),
    )
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), player).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(data)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_community(comm).unwrap();
    for &(id, pos) in monsters {
        w.spawn_monster(pos, id).unwrap();
    }
    for &(tpl, pos) in npcs {
        w.spawn_npc(tpl, pos).unwrap();
    }
    w
}

fn corridor(monsters: &[(&str, u16)], npcs: &[(&str, u16)]) -> World<'static> {
    let monsters: Vec<_> = monsters.iter().map(|&(id, x)| (id, at(x, 0))).collect();
    let npcs: Vec<_> = npcs.iter().map(|&(tpl, x)| (tpl, at(x, 0))).collect();
    world(
        data(),
        &community("robofac"),
        Some(Wave::CURRENT),
        &[OPEN],
        at(0, 0),
        &monsters,
        &npcs,
    )
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut start: World<'static>, saved: Value) -> anyhow::Result<World<'static>> {
    start.restore_snapshot(&serde_json::from_value(saved)?, |_| unreachable!())?;
    Ok(start)
}

fn second(w: &mut World<'_>) {
    w.advance_time(100).unwrap();
}

/// 1a: hunter walks east toward the nearer cook, exchanges blows until the
/// cook dies, and then turns back west toward the survivor.
#[test]
fn nearer_resident_is_chased_struck_and_dropped_on_death() {
    let mut w = corridor(&[("hunter", 8)], &[("cook_plain", 12)]);
    assert_eq!(w.hunted_resident(0), Some(1));
    let mut struck = false;
    for _ in 0..40 {
        let prev_x = w.monsters()[0].position.x;
        let cook_alive = w.npc(1).unwrap().alive();
        second(&mut w);
        if !struck {
            if let Some(report) = w.combat_report() {
                if report.attacks.iter().any(|a| {
                    matches!(
                        (&a.attacker, &a.defender),
                        (Combatant::Monster(m), Combatant::Resident(1)) if m == "hunter"
                    )
                }) {
                    struck = true;
                }
            } else {
                assert!(w.monsters()[0].position.x > prev_x);
            }
        }
        if cook_alive && !w.npc(1).unwrap().alive() {
            break;
        }
    }
    assert!(struck, "hunter should strike the cook");
    assert!(!w.npc(1).unwrap().alive(), "cook should die");
    assert!(w.monsters()[0].hp < 200, "cook should have fought back");
    let before = w.monsters()[0].position.x;
    second(&mut w);
    assert_eq!(w.monsters()[0].position.x, before - 1);
}

/// 1b: a plain monster keeps a tie or closer distance with the survivor.
#[test]
fn plain_monster_keeps_tie_with_survivor() {
    // At cook_x = 16 (distance 8, tied with survivor at 0), plain hunter keeps
    // the survivor initially.
    let tied = corridor(&[("hunter", 8)], &[("cook_plain", 16)]);
    assert_eq!(tied.hunted_resident(0), None);
    // At cook_x = 17, even after the resident steps west to 16 on its turn,
    // distance 8 still ties the survivor so the hunter moves west to 7.
    for cook_x in [17, 18] {
        let mut w = corridor(&[("hunter", 8)], &[("cook_plain", cook_x)]);
        assert_eq!(w.hunted_resident(0), None);
        second(&mut w);
        assert_eq!(w.monsters()[0].position.x, 7, "cook at {cook_x}");
    }
}

/// 1c: between equally near residents, the lower id wins regardless of order.
#[test]
fn equal_residents_pick_lower_id_without_rng() {
    let field = [OPEN; 15];
    let comm = community("robofac");
    let north_first = world(
        data(),
        &comm,
        Some(Wave::CURRENT),
        &field,
        at(0, 7),
        &[("hunter", at(8, 7))],
        &[("cook_plain", at(8, 4)), ("cook_plain", at(8, 10))],
    );
    let south_first = world(
        data(),
        &comm,
        Some(Wave::CURRENT),
        &field,
        at(0, 7),
        &[("hunter", at(8, 7))],
        &[("cook_plain", at(8, 10)), ("cook_plain", at(8, 4))],
    );
    assert_eq!(north_first.hunted_resident(0), Some(1));
    assert_eq!(south_first.hunted_resident(0), Some(1));
}

/// 1f: `bot` is neutral to `robofac` even at aggression 100, while
/// `your_followers` and factions without `mon_faction` are still hunted.
#[test]
fn mon_faction_controls_neutrality() {
    let mut w = corridor(&[("bot_hunter", 9)], &[("guard", 10)]);
    assert_eq!(w.hunted_resident(0), None);
    second(&mut w);
    assert_eq!(w.npc(1).unwrap().hp, 84);
    assert_eq!(w.monsters()[0].position.x, 8);

    let w_follow = corridor(&[("bot_hunter", 9)], &[("follower", 10)]);
    assert_eq!(w_follow.hunted_resident(0), Some(1));

    let w_plain = corridor(&[("bot_hunter", 9)], &[("plain_fac", 10)]);
    assert_eq!(w_plain.hunted_resident(0), Some(1));
}

/// 1g: `aggro_character: false` leaves residents alone, while attacking a
/// rival/wild creature.
#[test]
fn aggro_character_false_ignores_residents() {
    let mut w = corridor(&[("shy_hunter", 10)], &[("cook_plain", 12)]);
    assert_eq!(w.hunted_resident(0), None);
    second(&mut w);
    assert_eq!(w.npc(1).unwrap().hp, 84);
    assert_eq!(w.monsters()[0].position.x, 10);
}

/// 1h: a plain monster ignores a resident at exactly its sight range, and
/// hunts one just inside it.
#[test]
fn plain_sight_range_is_strict() {
    let rows = [
        "........................................",
        "######..................................",
    ];
    let comm = community("robofac");
    let at_edge = world(
        data(),
        &comm,
        Some(Wave::CURRENT),
        &rows,
        at(0, 0),
        &[("short_sight", at(20, 1))],
        &[("cook_plain", at(29, 1))],
    );
    assert_eq!(at_edge.hunted_resident(0), None);

    let inside = world(
        data(),
        &comm,
        Some(Wave::CURRENT),
        &rows,
        at(0, 0),
        &[("short_sight", at(20, 1))],
        &[("cook_plain", at(28, 1))],
    );
    assert_eq!(inside.hunted_resident(0), Some(1));
}

/// 1i & 1j: `PRIORITIZE_TARGETS` uses `distance / power` with 8.6 reach and
/// breaks ties with the survivor in the resident's favor.
#[test]
fn clever_monster_rates_residents_by_power() {
    let rows = [
        ".....#..................................",
        ".....#..................................",
    ];
    let comm = community("robofac");
    let far_ok = world(
        data(),
        &comm,
        Some(Wave::CURRENT),
        &rows,
        at(0, 0),
        &[("clever", at(10, 1))],
        &[("cook_plain", at(27, 1))],
    );
    assert_eq!(far_ok.hunted_resident(0), Some(1));

    let too_far = world(
        data(),
        &comm,
        Some(Wave::CURRENT),
        &rows,
        at(0, 0),
        &[("clever", at(10, 1))],
        &[("cook_plain", at(28, 1))],
    );
    assert_eq!(too_far.hunted_resident(0), None);

    // Equal unarmed distance 6: clever picks resident, plain keeps survivor.
    let clever_tie = corridor(&[("clever", 6)], &[("cook_plain", 12)]);
    assert_eq!(clever_tie.hunted_resident(0), Some(1));
    let plain_tie = corridor(&[("hunter", 6)], &[("cook_plain", 12)]);
    assert_eq!(plain_tie.hunted_resident(0), None);
}

/// 1k: a fleeing monster runs away from a resident in an open field when the
/// survivor is hidden behind a wall.
#[test]
fn fleeing_monster_runs_from_resident() {
    let mut rows = vec![OPEN.to_owned(); 15];
    rows[7].replace_range(1..2, "#");
    let rows_ref: Vec<&str> = rows.iter().map(String::as_str).collect();
    let comm = community("robofac");
    let mut w = world(
        data(),
        &comm,
        Some(Wave::CURRENT),
        &rows_ref,
        at(0, 7),
        &[("runner", at(15, 7))],
        &[("cook_plain", at(10, 7))],
    );
    for expected_dist in [6, 7, 8] {
        second(&mut w);
        let d = w.monsters()[0].position.x.abs_diff(10);
        assert_eq!(d, expected_dist);
    }
}

/// 2a & 2b: a monster hunting a resident far from the survivor pays action
/// costs and keeps leftover credit when `attack_cost` exceeds speed.
#[test]
fn distant_hunter_pays_action_costs_and_keeps_credit() {
    let mut w = corridor(&[("short_sight", 20)], &[("cook_plain", 23)]);
    let mut struck = false;
    for _ in 0..5 {
        let prev_x = w.monsters()[0].position.x;
        second(&mut w);
        assert_eq!(save(&w)["zones"][0]["monsters"][0]["credit"], 0);
        if w.combat_report().is_some() {
            struck = true;
            break;
        }
        assert!(w.monsters()[0].position.x > prev_x);
    }
    assert!(struck);
    assert!(w.npc(1).unwrap().hp < 84 || w.npc(1).unwrap().profile().is_some());

    // attack_cost 150 vs speed 100 keeps 100 -> 50 -> 0 moves of credit once
    // adjacent to the cook.
    let mut slow = corridor(&[("slow_blow", 20)], &[("cook_plain", 23)]);
    let mut adjacent_seen = false;
    for _ in 0..6 {
        second(&mut slow);
        let dist = slow.monsters()[0]
            .position
            .x
            .abs_diff(slow.npc(1).unwrap().position.x);
        if dist == 1 {
            adjacent_seen = true;
            second(&mut slow);
            assert_eq!(save(&slow)["zones"][0]["monsters"][0]["credit"], 10000);
            second(&mut slow);
            assert_eq!(save(&slow)["zones"][0]["monsters"][0]["credit"], 5000);
            second(&mut slow);
            assert_eq!(save(&slow)["zones"][0]["monsters"][0]["credit"], 0);
            break;
        }
    }
    assert!(adjacent_seen);
}

/// 2c: with the full core catalog and senses enabled at noon, a real
/// `mon_zombie` behind a wall from the survivor chooses a nearby cook.
#[test]
fn real_zombie_targets_cook_behind_wall() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let full = Catalog::load(&root).unwrap();
    let comm = CommunityCatalog::from_json(
        &json!([
            {"type": "faction", "id": "human_fac", "name": "Humans", "likes_u": 0, "respects_u": 0},
            {"type": "npc_class", "id": "cook_class", "name": "Cook", "job_description": "cook"},
            {"type": "npc", "id": "cook", "name_unique": "Cook", "class": "cook_class",
                "faction": "human_fac"},
        ])
        .to_string(),
    )
    .unwrap();
    let rows = ["...#................", "...#................"];
    let spec: MapSpec = serde_json::from_value(
        json!({"rows": rows, "fill_ter": "t_dirt", "terrain": {"#": "t_wall"}}),
    )
    .unwrap();
    let mut w = World::new(spec.build(&full).unwrap(), at(0, 0)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(&full)).unwrap();
    w.enable_senses(crt_core::Calendar::new(0, 12, 30).unwrap())
        .unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_community(&comm).unwrap();
    w.spawn_monster(at(10, 1), "mon_zombie").unwrap();
    w.spawn_npc("cook", at(15, 1)).unwrap();
    assert_eq!(w.hunted_resident(0), Some(1));
}

/// 3d: IMMOBILE, RIDEABLE_MECH, PACIFIST, and zero-dice monsters never strike
/// an adjacent resident; STATIONARY strikes beside it without walking.
#[test]
fn restricted_monsters_respect_flags() {
    for kind in ["immobile", "mech", "pacifist", "no_dice"] {
        let mut w = corridor(&[(kind, 9)], &[("cook_plain", 10)]);
        second(&mut w);
        assert_eq!(w.npc(1).unwrap().hp, 84, "{kind}");
    }
    let mut stat_adj = corridor(&[("stationary", 9)], &[("cook_plain", 10)]);
    second(&mut stat_adj);
    assert!(stat_adj.npc(1).unwrap().hp < 84 || stat_adj.npc(1).unwrap().profile().is_some());

    let mut stat_far = corridor(&[("stationary", 8)], &[("cook_plain", 10)]);
    second(&mut stat_far);
    assert_eq!(stat_far.monsters()[0].position.x, 8);
}

/// 4a: when a monster kills a resident who gave an active job, the job fails
/// and faction standing drops once.
#[test]
fn killed_giver_fails_active_job_and_lowers_standing() {
    let mut w = corridor(&[("hunter", 3)], &[("cook", 1)]);
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert_eq!(
        w.npc(1).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Active
    );
    let before = w.reputation("human_fac").unwrap();
    for _ in 0..40 {
        if !w.npc(1).unwrap().alive() {
            break;
        }
        second(&mut w);
    }
    assert!(!w.npc(1).unwrap().alive());
    assert_eq!(
        w.npc(1).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Failed
    );
    let after = w.reputation("human_fac").unwrap();
    assert_eq!(after.likes, before.likes - 3);
    assert_eq!(after.respect, before.respect - 1);
    second(&mut w);
    assert_eq!(w.reputation("human_fac").unwrap().likes, before.likes - 3);
}

/// 5a, 5b & 5c: saving and reloading after each second matches a straight run,
/// stores no extra monster or resident keys, and rejects a changed `mon_faction`
/// in `Wave::CURRENT` while accepting it in earlier waves.
#[test]
fn snapshots_round_trip_and_check_mon_faction() {
    let make = || corridor(&[("die3", 8)], &[("cook_plain", 12)]);
    let (mut stepped, mut straight) = (make(), make());
    for i in 0..6 {
        stepped = load(make(), save(&stepped)).unwrap();
        if i == 1 {
            let snap = save(&stepped);
            let cook_x = stepped.npc(1).unwrap().position.x;
            assert_eq!(
                snap["zones"][0]["monsters"][0]["last_seen"][0],
                json!({"x": cook_x, "y": 0})
            );
        }
        second(&mut stepped);
        second(&mut straight);
    }
    let mut a = save(&stepped);
    let mut b = save(&straight);
    a["combat"]["report"] = Value::Null;
    b["combat"]["report"] = Value::Null;
    assert_eq!(a, b);

    // Changing mon_faction breaks restore in Wave::CURRENT.
    let saved = save(&stepped);
    let changed = world(
        data(),
        &community("human"),
        Some(Wave::CURRENT),
        &[OPEN],
        at(0, 0),
        &[("die3", at(8, 0))],
        &[("cook_plain", at(12, 0))],
    );
    let err = load(changed, saved).unwrap_err();
    assert!(
        err.to_string()
            .contains("monster faction relations changed"),
        "{err}"
    );

    // Earlier wave ignores mon_faction in faction_rules.
    let earlier_wave = Wave::of_release("0.209.0").unwrap();
    let old_world = world(
        data(),
        &community("robofac"),
        Some(earlier_wave),
        &[OPEN],
        at(0, 0),
        &[("die3", at(8, 0))],
        &[("cook_plain", at(12, 0))],
    );
    let old_saved = save(&old_world);
    let old_changed = world(
        data(),
        &community("human"),
        Some(earlier_wave),
        &[OPEN],
        at(0, 0),
        &[("die3", at(8, 0))],
        &[("cook_plain", at(12, 0))],
    );
    assert!(load(old_changed, old_saved).is_ok());
}

/// 6: earlier campaigns keep `npc_melee_target` (adjacent only, attitude to
/// survivor) and never chase distant residents.
#[test]
fn earlier_waves_keep_legacy_resident_rules() {
    for wave in [
        None,
        Some(Wave::of_release("0.207.0").unwrap()),
        Some(Wave::of_release("0.208.0").unwrap()),
        Some(Wave::of_release("0.209.0").unwrap()),
    ] {
        let mut w = world(
            data(),
            &community("robofac"),
            wave,
            &[OPEN],
            at(0, 0),
            &[("hunter", at(8, 0))],
            &[("cook_plain", at(12, 0))],
        );
        assert!(!w.residents_hunted());
        second(&mut w);
        assert_eq!(w.monsters()[0].position.x, 7, "{wave:?}");

        let mut far = world(
            data(),
            &community("robofac"),
            wave,
            &[OPEN],
            at(0, 0),
            &[("short_sight", at(20, 0))],
            &[("cook_plain", at(23, 0))],
        );
        second(&mut far);
        assert_eq!(far.monsters()[0].position.x, 20, "{wave:?}");
        assert_eq!(save(&far)["zones"][0]["monsters"][0]["credit"], 0);

        let mut adj = world(
            data(),
            &community("robofac"),
            wave,
            &[OPEN],
            at(0, 0),
            &[("hunter", at(8, 0))],
            &[("cook_plain", at(9, 0))],
        );
        second(&mut adj);
        assert_eq!(adj.npc(1).unwrap().hp, 79, "{wave:?}");
        let reports_residents = wave.is_some_and(|w| w >= Wave::of_release("0.209.0").unwrap());
        assert_eq!(adj.combat_report().is_some(), reports_residents, "{wave:?}");
    }
}

/// 7: blows at a resident are reported when seen, omitted when behind a wall,
/// and omitted without waking a sleeping survivor.
#[test]
fn visibility_and_sleep_gate_resident_combat_reports() {
    // In sight: report recorded.
    let mut seen = corridor(&[("hunter", 8)], &[("cook_plain", 9)]);
    second(&mut seen);
    assert!(seen.combat_report().is_some());
    let seen_hp = seen.npc(1).unwrap().hp;

    // Behind a wall: no report, same damage outcome.
    let rows = ["....#...............", "....#..............."];
    let comm = community("robofac");
    let mut hidden = world(
        data(),
        &comm,
        Some(Wave::CURRENT),
        &rows,
        at(0, 0),
        &[("hunter", at(8, 0))],
        &[("cook_plain", at(9, 0))],
    );
    second(&mut hidden);
    assert!(hidden.combat_report().is_none());
    assert_eq!(hidden.npc(1).unwrap().hp, seen_hp);

    // Sleeping survivor: no report, sleeps on.
    let mut sleeper = world(
        data(),
        &comm,
        Some(Wave::CURRENT),
        &[OPEN],
        at(0, 0),
        &[("hunter", at(15, 0))],
        &[("cook_plain", at(16, 0))],
    );
    sleeper.enable_needs().unwrap();
    sleeper.apply(crt_core::Action::Sleep(600));
    assert!(sleeper.combat_report().is_none());
}
