//! Monsters of hostile factions fight each other. The numbers follow BN's
//! monster::compute_plan: the cut distance to the survivor against rl_dist to
//! the other monster. Every fixture blow hits (accuracy 50 * 5 against a
//! deviation of 25) and takes exactly five health.
use crt_core::{
    community::{CommunityCatalog, NpcAction},
    Catalog, Combatant, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// A monster that sees far, moves one square a second and hits every time.
fn beast(id: &str, faction: &str, extra: Value) -> Value {
    let mut row = json!({
        "type":"MONSTER","id":id,"default_faction":faction,"hp":200,"speed":100,
        "attack_cost":100,"aggression":100,"morale":100,"vision_day":40,"vision_night":40,
        "melee_skill":50,"melee_dice":5,"melee_dice_sides":1,"volume":"62500 ml",
        "flags":["SEES"]
    });
    for (key, value) in extra.as_object().unwrap() {
        row[key] = value.clone();
    }
    row
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let rock = |id: &str, faction: &str, hp: u16| {
            let extra = json!({"hp":hp,"melee_dice":0,"aggression":-5,"flags":["SEES","IMMOBILE"]});
            beast(id, faction, extra)
        };
        let things = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,
                "flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0},
            {"type":"MONSTER_FACTION","name":"","by_mood":""},
            {"type":"MONSTER_FACTION","name":"haters","hate":"prey"},
            {"type":"MONSTER_FACTION","name":"calm","neutral":"prey"},
            {"type":"MONSTER_FACTION","name":"kind","friendly":"prey"},
            {"type":"MONSTER_FACTION","name":"loners","by_mood":"loners"},
            beast("hunter", "hunters", json!({})),
            beast("clumsy", "hunters", json!({"melee_skill":4,"melee_dice":3,"melee_dice_sides":3})),
            beast("wary", "hunters", json!({"aggression":-5})),
            beast("hater", "haters", json!({"aggression":-5})),
            beast("calm", "calm", json!({})),
            beast("kind", "kind", json!({})),
            beast("runner", "hunters", json!({"morale":-7,"aggression":-99})),
            beast("loner", "loners", json!({})),
            beast("kin", "kin", json!({})),
            beast("clever", "hunters", json!({"flags":["SEES","PRIORITIZE_TARGETS"]})),
            beast("brute", "hunters", json!({"flags":["SEES","ATTACKMON"]})),
            beast("bully", "hunters", json!({"flags":["SEES","ATTACKMON","PUSH_MON"]})),
            beast("raider", "hunters", json!({"flags":["SEES","HIT_AND_RUN"]})),
            beast("rooted", "hunters", json!({"flags":["SEES","STATIONARY"]})),
            beast("frozen", "hunters",
                json!({"morale":-7,"aggression":-99,"flags":["SEES","STATIONARY"]})),
            beast("walker", "prey", json!({"melee_dice":0})),
            beast("steady", "haters", json!({"aggression":5})),
            beast("shy", "hunters", json!({"tracking_distance":20,
                "flags":["SEES","KEEP_DISTANCE"]})),
            beast("bold", "hunters", json!({"tracking_distance":4,
                "flags":["SEES","KEEP_DISTANCE"]})),
            rock("prey", "prey", 20),
            rock("stone", "prey", 200),
            rock("mate", "hunters", 200),
            beast("foe", "prey", json!({"hp":200,"melee_dice":0,"flags":["SEES","IMMOBILE"]}))
        ]);
        Catalog::from_json(&things.to_string()).unwrap()
    })
}

/// A campaign of this wave.
fn new_game() -> Option<Wave> {
    Some(Wave::CURRENT)
}

/// The survivor stands at (0, row), where row is the middle one.
fn world<'d>(
    data: &'d Catalog,
    wave: Option<Wave>,
    rows: &[&str],
    monsters: &[(&str, u16)],
) -> World<'d> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":rows,"fill_ter":"t_floor","terrain":{"#":"t_wall"}}))
            .unwrap();
    let y = rows.len() as u16 / 2;
    let mut w = World::new(spec.build(data).unwrap(), at(0, y)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(data)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_lifecycle(42).unwrap();
    for &(id, x) in monsters {
        w.spawn_monster(at(x, y), id).unwrap();
    }
    w
}

const OPEN: &str = "..............................";

fn corridor(monsters: &[(&str, u16)]) -> World<'static> {
    world(data(), new_game(), &[OPEN], monsters)
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut start: World<'static>, save: Value) -> anyhow::Result<World<'static>> {
    start.restore_snapshot(&serde_json::from_value(save)?, |_| unreachable!())?;
    Ok(start)
}

fn second(w: &mut World<'_>) {
    w.advance_time(100).unwrap();
}

/// Monsters keep their place in the list in the order of their birth, and no
/// test here kills any but the last one.
fn x_of(w: &World<'_>, nth: usize) -> u16 {
    w.monsters()[nth].position.x
}

/// Zero for a monster that is gone.
fn hp_of(w: &World<'_>, nth: usize) -> u16 {
    w.monsters().get(nth).map_or(0, |m| m.hp)
}

/// The survivor is 8 squares west and the prey 6 squares east, so the hunter
/// goes east, strikes four times for five and then turns back to the
/// survivor. No step or blow counts for the survivor. A save after each
/// second goes on as the game that was never saved.
#[test]
fn a_nearer_enemy_is_hunted_killed_and_dropped() {
    let new = || corridor(&[("hunter", 8), ("prey", 14)]);
    let (mut w, mut straight) = (new(), new());
    let mut positions = Vec::new();
    for _ in 0..10 {
        w = load(new(), save(&w)).unwrap();
        second(&mut w);
        positions.push((x_of(&w, 0), hp_of(&w, 1)));
    }
    assert_eq!(
        positions,
        [
            (9, 20),
            (10, 20),
            (11, 20),
            (12, 20),
            (13, 20),
            (13, 15),
            (13, 10),
            (13, 5),
            (13, 0),
            (12, 0)
        ]
    );
    assert_eq!(w.monster_quarry(0), None);
    assert_eq!(w.kills(), 0);
    straight.advance_time(1000).unwrap();
    let (mut resumed, mut uncut) = (save(&w), save(&straight));
    resumed["combat"]["report"] = Value::Null;
    uncut["combat"]["report"] = Value::Null;
    assert_eq!(resumed, uncut);
    load(new(), save(&w)).unwrap();
}

/// The same fight with blows that can miss: a save in the middle keeps the
/// rolls, so the loaded game has the same result.
#[test]
fn a_fight_with_misses_resumes_the_same() {
    let new = || corridor(&[("clumsy", 8), ("foe", 9), ("clumsy", 12), ("stone", 13)]);
    let mut w = new();
    let mut kept = new();
    for _ in 0..15 {
        w = load(new(), save(&w)).unwrap();
        second(&mut w);
        second(&mut kept);
        assert_eq!(save(&w), save(&kept));
    }
    assert!(hp_of(&w, 1) < 200 && hp_of(&w, 3) < 200);
}

/// A plain monster keeps the survivor when both are 8 squares away, and when
/// the other monster is farther.
#[test]
fn the_survivor_wins_a_plain_tie_and_the_shorter_way() {
    for prey in [16, 17] {
        let mut w = corridor(&[("hunter", 8), ("prey", prey)]);
        second(&mut w);
        assert_eq!((x_of(&w, 0), w.monster_quarry(0)), (7, None));
    }
    // The survivor at 3 is nearer than the prey at 6 more squares. A hater
    // without anger ignores the survivor, who still holds the plan.
    let mut w = corridor(&[("hater", 3), ("prey", 9)]);
    second(&mut w);
    assert_eq!((x_of(&w, 0), w.monster_quarry(0)), (3, None));
}

/// Hate needs no anger. By mood a calm monster does not hunt, and neutral or
/// friendly factions are left alone by an angry one, which goes on to the
/// survivor.
#[test]
fn relations_decide_who_is_hunted() {
    let behind_wall = "..#...........................";
    for (hunter, x) in [("hater", 9), ("wary", 8)] {
        let monsters = [(hunter, 8), ("prey", 14)];
        let mut w = world(data(), new_game(), &[behind_wall], &monsters);
        second(&mut w);
        assert_eq!(x_of(&w, 0), x, "{hunter}");
    }
    for hunter in ["calm", "kind"] {
        let mut w = corridor(&[(hunter, 8), ("prey", 9)]);
        second(&mut w);
        assert_eq!((x_of(&w, 0), hp_of(&w, 1)), (7, 20), "{hunter}");
    }
}

/// A faction that lists itself under by_mood fights its own kind. Any other
/// faction is friendly to itself.
#[test]
fn only_a_listed_faction_fights_its_own_kind() {
    let behind_wall = "..#...........................";
    for (kind, hurt) in [("loner", 5), ("kin", 0)] {
        let monsters = [(kind, 8), (kind, 9)];
        let mut w = world(data(), new_game(), &[behind_wall], &monsters);
        second(&mut w);
        assert_eq!((hp_of(&w, 0), hp_of(&w, 1)), (200 - hurt, 200 - hurt));
    }
}

/// A frightened monster runs from the chosen monster, one square a second.
#[test]
fn a_frightened_monster_runs_from_its_quarry() {
    let behind_wall = "..#...........................";
    let monsters = [("runner", 8), ("stone", 3)];
    let mut w = world(data(), new_game(), &[behind_wall], &monsters);
    for x in 9..14 {
        second(&mut w);
        assert_eq!((x_of(&w, 0), w.monster_quarry(0)), (x, None));
    }
}

/// HIT_AND_RUN holds for a blow at a monster too: the raider hits its quarry
/// once, runs from it for five more turns and then comes back.
#[test]
fn a_raider_runs_from_its_quarry_after_each_blow() {
    let mut w = corridor(&[("raider", 14), ("foe", 15)]);
    second(&mut w);
    assert_eq!(hp_of(&w, 1), 195);
    assert_eq!(w.monsters()[0].retreat_until(), Some(600));
    w.advance_time(500).unwrap();
    assert_eq!((x_of(&w, 0), hp_of(&w, 1)), (9, 195));
    w.advance_time(600).unwrap();
    assert_eq!(hp_of(&w, 1), 190);
}

/// A STATIONARY monster stores no moves while its enemy is away. The walker
/// comes to it in five seconds, and then each second brings one blow, not all
/// the blows of the time before. A frightened one stays where it is.
#[test]
fn a_stationary_monster_stores_no_moves() {
    let mut w = corridor(&[("rooted", 8), ("walker", 14)]);
    let mut health = Vec::new();
    for _ in 0..9 {
        second(&mut w);
        assert_eq!(x_of(&w, 0), 8);
        health.push(hp_of(&w, 1));
    }
    assert_eq!(x_of(&w, 1), 9);
    assert!(health.windows(2).all(|h| h[0] - h[1] <= 5), "{health:?}");
    assert!(health[8] < 200, "{health:?}");
    load(corridor(&[("rooted", 8), ("walker", 14)]), save(&w)).unwrap();

    let mut w = corridor(&[("frozen", 8), ("stone", 3)]);
    for _ in 0..3 {
        second(&mut w);
    }
    assert_eq!(x_of(&w, 0), 8);
}

/// monster::is_fleeing ignores a near survivor when morale is 100. The hater
/// with anger 5 only follows the survivor 4 squares west, and goes on to the
/// hated monster 3 squares east.
#[test]
fn high_morale_does_not_shy_from_a_near_survivor() {
    let mut w = corridor(&[("steady", 4), ("stone", 7)]);
    second(&mut w);
    assert_eq!((x_of(&w, 0), w.monster_quarry(0)), (5, Some(1)));
}

/// KEEP_DISTANCE: a monster moves away from a quarry nearer than its tracking
/// distance, and walks up to one that is farther. A wall hides the survivor,
/// so only the quarry counts.
#[test]
fn keep_distance_keeps_away_from_a_near_quarry() {
    for (kind, x) in [("shy", 7), ("bold", 9)] {
        let behind_wall = "..#...........................";
        let monsters = [(kind, 8), ("stone", 14)];
        let mut w = world(data(), new_game(), &[behind_wall], &monsters);
        second(&mut w);
        assert_eq!(x_of(&w, 0), x, "{kind}");
    }
}

/// BN cuts the circular distance to the survivor to whole squares, but rounds
/// the one to a monster. The survivor at offset (3, 2) is 3.61 away and
/// counts as 3, so a plain monster keeps them beside a rival at 3. At offset
/// (2, 2) they count as 2: a clever monster rates them 2 / 2, better than the
/// hostile rival's 4 / 3.
#[test]
fn the_distance_to_the_survivor_is_cut_to_whole_squares() {
    for (hunter, x, other, rival) in [("hunter", 3, "stone", 6), ("clever", 2, "foe", 6)] {
        let rows = [OPEN; 5];
        let mut w = world(data(), new_game(), &rows, &[]);
        w.spawn_monster(at(x, 0), hunter).unwrap();
        w.spawn_monster(at(rival, 0), other).unwrap();
        assert_eq!(w.monster_quarry(0), None, "{hunter}");
    }
}

/// PRIORITIZE_TARGETS divides the distance by the power of the target. The
/// unarmed survivor at 10 rates 10 / 2 = 5. A medium monster that is not
/// hostile rates its distance, a hostile one a third of it, and a tie goes
/// to the monster. Without the flag the nearer monster always wins.
#[test]
fn a_clever_monster_ranks_its_targets() {
    for (other, x, clever) in [
        ("stone", 16, false),
        ("stone", 14, true),
        ("stone", 15, true),
        ("foe", 19, true),
    ] {
        for hunter in ["clever", "hunter"] {
            let mut w = corridor(&[(hunter, 10), (other, x)]);
            let chosen = hunter == "hunter" || clever;
            assert_eq!(w.monster_quarry(0), chosen.then_some(1), "{hunter} {x}");
            second(&mut w);
            assert_eq!(x_of(&w, 0), if chosen { 11 } else { 9 }, "{hunter} {x}");
        }
    }
}

/// An ATTACKMON brute strikes a friendly monster that stands in a corridor.
/// Without the flag, or with PUSH_MON as well, it does not.
#[test]
fn attackmon_strikes_the_monster_in_the_way() {
    for (hunter, hp) in [("brute", 195), ("bully", 200), ("hunter", 200)] {
        let mut w = corridor(&[(hunter, 5), ("mate", 4)]);
        second(&mut w);
        assert_eq!(hp_of(&w, 1), hp, "{hunter}");
    }
}

/// With both diagonals free BN's choice among the squares leaves the brute on
/// the blocked one with 1/2 for each of them: 1/4. 400 seeds give 100 blows
/// with a standard deviation of 8.7.
#[test]
fn an_open_way_leaves_one_blow_in_four() {
    let mut blows = 0;
    for seed in 0..400 {
        let monsters = [("brute", 10), ("mate", 9)];
        let mut w = world(data(), new_game(), &[OPEN, OPEN, OPEN], &monsters);
        w.seed_combat(seed);
        second(&mut w);
        blows += u32::from(hp_of(&w, 1) < 200);
    }
    assert!((65..=135).contains(&blows), "{blows}");
}

/// A blow between monsters is reported with both species, but does not end
/// a wait. Behind a wall there is no report and the same health is lost.
#[test]
fn a_fight_is_reported_only_in_sight_and_ends_no_wait() {
    let mut w = corridor(&[("hunter", 8), ("stone", 9)]);
    second(&mut w);
    let log = w.combat_report().unwrap();
    assert_eq!(log.attacks[0].attacker, Combatant::Monster("hunter".into()));
    assert_eq!(log.attacks[0].defender, Combatant::Monster("stone".into()));
    assert!(!w.survivor_fought());
    load(corridor(&[("hunter", 8), ("stone", 9)]), save(&w)).unwrap();

    let behind_wall = "..#...........................";
    let monsters = [("hunter", 8), ("stone", 9)];
    let mut hidden = world(data(), new_game(), &[behind_wall], &monsters);
    second(&mut hidden);
    assert_eq!(hidden.combat_report(), None);
    assert_eq!(hp_of(&hidden, 1), 195);
}

/// A kill by a monster is no kill of the survivor: not in the count and not
/// in a job to kill that species. The save of that death loads, and a save
/// that claims more deaths than there were does not.
#[test]
fn a_monsters_kill_counts_for_nobody() {
    static PEOPLE: OnceLock<CommunityCatalog> = OnceLock::new();
    let people =
        PEOPLE.get_or_init(|| {
            CommunityCatalog::from_json(&json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guardian","name_suffix":"guardian","class":"helper",
                "faction":"camp","mission_offered":"job"},
            {"type":"mission_definition","id":"job","name":"watch","value":220,
                "goal":"MGOAL_KILL_MONSTER_TYPE","monster_type":"prey","monster_kill_goal":1}
        ]).to_string())
        .unwrap()
        });
    let new = || {
        let mut w = corridor(&[("hunter", 8), ("prey", 13)]);
        w.enable_community(people).unwrap();
        w
    };
    let mut w = new();
    let id = w.spawn_npc("guardian", at(1, 0)).unwrap();
    w.interact_npc(id, NpcAction::Accept).unwrap();
    for _ in 0..12 {
        second(&mut w);
    }
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.kills(), 0);
    assert_eq!(w.npc(id).unwrap().quest.as_ref().unwrap().kills, 0);
    let saved = save(&w);
    load(new(), saved.clone()).unwrap();
    let text = saved.to_string();
    assert!(text.contains(r#""mount_losses":1"#), "{text}");
    let forged = text.replace(r#""mount_losses":1"#, r#""mount_losses":2"#);
    let error = load(new(), serde_json::from_str(&forged).unwrap()).map(drop);
    let error = format!("{:#}", error.unwrap_err());
    assert!(error.contains("invalid creature death history"), "{error}");
}

/// The save holds the relations of the factions, and only a game with these
/// rules has them.
#[test]
fn a_save_is_bound_to_the_faction_relations() {
    let new = || corridor(&[("hunter", 8), ("prey", 14)]);
    let saved = save(&new());
    assert!(saved["faction_rules"].is_u64());
    load(new(), saved.clone()).unwrap();
    let mut other = saved.clone();
    other["faction_rules"] = json!(1);
    let mut missing = saved.clone();
    missing.as_object_mut().unwrap().remove("faction_rules");
    for forged in [other, missing] {
        let error = format!("{:#}", load(new(), forged).map(drop).unwrap_err());
        assert!(
            error.contains("monster faction relations changed"),
            "{error}"
        );
    }
    let old = || {
        let wave = Some(Wave::of_release("0.209.0").unwrap());
        world(data(), wave, &[OPEN], &[("hunter", 8), ("prey", 14)])
    };
    let mut claimed = save(&old());
    claimed["faction_rules"] = saved["faction_rules"].clone();
    assert!(load(old(), claimed).is_err());
}

/// Campaigns from before the waves and from released waves keep their game:
/// every monster walks to the survivor, nothing else is hurt and the save
/// has no new key. A world without the lifecycle cannot keep a death without
/// credit and has no fights either.
#[test]
fn earlier_campaigns_do_not_change() {
    let earlier = ["0.207.0", "0.208.0", "0.209.0"].map(Wave::of_release);
    for wave in earlier.into_iter().chain([None]) {
        let monsters = [("hunter", 8), ("prey", 14), ("brute", 20), ("mate", 19)];
        let mut w = world(data(), wave, &[OPEN], &monsters);
        assert!(!w.faction_fights());
        second(&mut w);
        assert_eq!((x_of(&w, 0), hp_of(&w, 1), hp_of(&w, 3)), (7, 20, 200));
        assert_eq!(w.combat_report(), None);
        assert_eq!(save(&w).get("faction_rules"), None);
    }
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[OPEN],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), at(0, 0)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.spawn_monster(at(8, 0), "hunter").unwrap();
    w.spawn_monster(at(14, 0), "prey").unwrap();
    assert!(!w.faction_fights());
    second(&mut w);
    assert_eq!((x_of(&w, 0), hp_of(&w, 1)), (7, 20));
}

/// An armed monster shoots the hostile one that is nearer than the survivor:
/// no aim at the survivor and no kill for them. A defense turret rates the
/// zombie 3 / 3 against the survivor's 8 / 2. A wall between them leaves the
/// survivor as the target.
#[test]
fn a_gun_turns_on_the_nearer_enemy() {
    static FULL: OnceLock<Catalog> = OnceLock::new();
    let data = FULL.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap().0
    });
    for (rows, monster) in [(".............", true), ("......#......", false)] {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":[".............", rows, "............."],
            "fill_ter":"t_pavement","terrain":{"#":"t_wall"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), at(10, 1)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.seed_combat(42);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_monster_guns().unwrap();
        w.spawn_monster(at(2, 1), "mon_turret_light").unwrap();
        // Behind the turret's wall the zombie is out of its sight.
        let x = if monster { 5 } else { 8 };
        w.spawn_monster(at(x, 1), "mon_zombie").unwrap();
        assert_eq!(w.monster_quarry(0), monster.then_some(1));
        let hp = w.hp();
        w.advance_time(300).unwrap();
        if monster {
            assert!(w.gun_aiming_at_survivor().is_none());
            assert!(hp_of(&w, 1) < data.monster_definition("mon_zombie").unwrap().hp);
            assert_eq!((w.hp(), w.kills()), (hp, 0));
        } else {
            assert_eq!(w.monster_quarry(0), None);
        }
    }
}
