//! Charges that were already lit in the BN save go off after the time that
//! BN had left. The tests go from the BN files to the explosion, and through
//! a checkpoint while the fuse burns.
use super::*;
use crt_core::{overmap::Vertical, vehicles::VehicleAction, Action, Direction, Outcome};

const STICK: &str = "dynamite_act";
/// The survivor starts here, on a stair, and the ground stack lies east.
const HOME: Point = Point { x: 65, y: 65 };
const EAST: Point = Point { x: 66, y: 65 };

fn lit(charges: impl Into<Option<u32>>, turns: impl Into<Option<u32>>) -> Value {
    let mut stick = json!({"typeid":STICK,"active":true});
    if let Some(n) = charges.into() {
        stick["charges"] = json!(n);
    }
    if let Some(n) = turns.into() {
        stick["turns_active"] = json!(n);
    }
    stick
}

/// Two floors. Zombies that barely move stand on these columns of the row
/// of the survivor, whose pack and east square hold the items.
fn source(pack: Value, ground: Value, zombies: &[u16]) -> BnSave {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        let row = |&x: &u16| {
            json!({"typeid":"mon_zombie","hp":80,"speed":1,
                "pos_abs":[i32::from(x) - 72, -7, 0]})
        };
        s["active_monsters"] = zombies.iter().map(row).collect();
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = pack;
    });
    edit_map(&files, MAP, |row| {
        row["items"] = if ground == json!([]) {
            json!([])
        } else {
            json!([6, 5, ground])
        };
    });
    files.load().unwrap()
}

fn edit_map(files: &Files, map: &str, change: impl FnOnce(&mut Value)) {
    let path = files.0.join(map);
    let mut row: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut row[0]);
    fs::write(path, row.to_string()).unwrap();
}

fn state(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(save: &BnSave, w: &World) -> World<'static> {
    let mut next = layered(save);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&next), state(w));
    next
}

fn ids(w: &World, kind: &str) -> Vec<u64> {
    w.instances()
        .filter(|it| w.item_id(it.kind) == kind)
        .map(|it| it.id)
        .collect()
}

fn health(w: &World) -> Vec<u16> {
    w.monsters().iter().map(|m| m.hp).collect()
}

/// Turns until each charge goes off, and where it is.
fn fuses(w: &World) -> Vec<(u64, Point)> {
    w.active_explosives()
        .iter()
        .map(|bomb| ((bomb.detonate_at - w.elapsed_moves()) / 100, bomb.position))
        .collect()
}

/// item::process_tool burns one charge per turn and the charge goes off in
/// the turn that finds none. Compare saves from every part of a fuse with the
/// turns that the BN test counted, for a stick in the pack and on the ground.
#[test]
fn a_lit_charge_keeps_the_time_that_bn_had_left() {
    for (stick, turns) in [
        (lit(20, None), 21),
        (lit(3, 1), 3),
        (lit(1, 1), 1),
        (lit(None, None), 1),
        (lit(None, 1), 1),
    ] {
        for (pack, ground, at) in [
            (json!([stick]), json!([]), HOME),
            (json!([]), json!([stick]), EAST),
        ] {
            let save = source(pack, ground, &[]);
            assert!(save.warnings().iter().any(|s| s.contains("Lit explosives")));
            let mut w = layered(&save);
            assert_eq!(fuses(&w), [(turns, at)]);
            let id = ids(&w, STICK)[0];
            assert_eq!(w.charge_stats(id).unwrap().fuse, turns as u16);
            w.advance_time(turns as u32 * 100 - 1).unwrap();
            assert!(w.instance(id).is_some(), "too early");
            w.advance_time(1).unwrap();
            assert!(w.instance(id).is_none() && fuses(&w).is_empty());
            assert_eq!(w.ranged_report().unwrap().impact, at);
        }
    }
}

/// Older bombs state a `power` instead of a damage. They cannot be thrown in
/// CRT, but one that BN had lit must go off. Import each type and compare its
/// blast with the numbers that load_explosion_data computes, then wait: the
/// bomb must be gone and the zombie two squares away hurt or dead.
#[test]
fn older_bombs_go_off_with_the_blast_of_bn() {
    for (kind, damage, radius, fragments) in [
        ("tool_rdx_charge_act", 8_933, 12, Some(25)),
        ("tool_black_powder_charge_act", 300, 5, Some(10)),
        ("tool_rdx_sand_bomb_act", 178, 4, Some(9)),
        ("pipebomb_act", 23, 2, Some(5)),
        ("fragment_bomb_act", 23, 2, Some(5)),
        ("nail_bomb_act", 23, 2, Some(5)),
        ("makeshift_grenade_act", 23, 2, Some(5)),
        ("tool_black_powder_bomb_act", 11, 2, Some(4)),
        ("fertilizer_bomb_act", 23, 2, None),
        ("matchbomb_act", 16, 2, None),
    ] {
        let mut bomb = lit(1, 1);
        bomb["typeid"] = json!(kind);
        let save = source(json!([]), json!([bomb]), &[68]);
        let mut w = resume(&save, &layered(&save));
        assert_eq!(fuses(&w), [(1, EAST)], "{kind}");
        let id = ids(&w, kind)[0];
        let blast = w.charge_stats(id).unwrap();
        assert_eq!((blast.damage, blast.radius), (damage, radius), "{kind}");
        let (amount, armor) = fragments.map_or((0, 100), |_| (damage, 300));
        assert_eq!(blast.fragment_range, fragments.unwrap_or(0), "{kind}");
        assert_eq!(blast.fragment_damage, amount, "{kind}");
        assert_eq!(blast.fragment_armor_percent, armor, "{kind}");
        w.advance_time(100).unwrap();
        assert!(ids(&w, kind).is_empty() && fuses(&w).is_empty(), "{kind}");
        assert_eq!(w.ranged_report().unwrap().impact, EAST);
        assert!(health(&w).iter().all(|&hp| hp < 80), "{kind}");
    }
}

/// The survivor throws a lit pipe bomb. The aim screen reads its blast from
/// the burning charge, and the throw must keep its deadline.
#[test]
fn an_older_bomb_can_be_thrown_while_it_burns() {
    let mut bomb = lit(6, 1);
    bomb["typeid"] = json!("pipebomb_act");
    let save = source(json!([bomb]), json!([]), &[]);
    let mut w = layered(&save);
    let id = ids(&w, "pipebomb_act")[0];
    assert_eq!(w.apply(Action::Throw { id, target: EAST }), Outcome::Thrown);
    assert_eq!(w.ranged_report().unwrap().explosion_radius, 2);
    let w = resume(&save, &w);
    let [bomb] = w.active_explosives() else {
        panic!("one charge expected");
    };
    assert_eq!((bomb.detonate_at, bomb.position), (600, EAST));
}

/// A grenade of the Aftershock mod burns one charge in two turns. Three
/// charges must last for 3 * 2 + 1 turns, less the turns already counted.
#[test]
fn a_slow_fuse_takes_several_turns_for_a_charge() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mods = crt_core::mods::ModIndex::discover(&root.join("mods")).unwrap();
        let plan = mods.resolve(&["aftershock"]).unwrap();
        plan.load_for_mission().unwrap()
    });
    CATALOG.with(|c| c.set(Some(data)));
    for (charges, ticks, turns) in [(3, 0, 7), (3, 1, 6), (1, 2, 1), (0, 1, 1)] {
        let mut bomb = lit(charges, ticks);
        bomb["typeid"] = json!("afs_kaburaya_bomb_act");
        let save = source(json!([bomb]), json!([]), &[]);
        assert_eq!(fuses(&layered(&save)), [(turns, HOME)], "{charges} {ticks}");
    }
    CATALOG.with(|c| c.set(None));
}

/// CRT has no gas or flash for these grenades, and `b-active-tools` has not
/// resumed an imported burning Molotov yet. They must not stop the import,
/// but the survivor has to learn that each one is now a dud. The two last
/// ones count with item_counter instead of charges.
#[test]
fn a_lit_grenade_without_a_blast_is_reported() {
    let duds = ["molotov_lit"];
    let timers = ["gasbomb", "smokebomb"];
    let charged = duds.map(|id| json!({"typeid":id,"active":true,"charges":1}));
    let counted = timers.map(|id| json!({"typeid":id,"active":true,"item_counter":4}));
    let pack: Vec<_> = charged.into_iter().chain(counted).collect();
    let save = source(json!(pack), json!([]), &[]);
    let mut w = layered(&save);
    w.advance_time(1_000).unwrap();
    // The warning names each grenade as the game does, not by its id.
    for id in duds.into_iter().chain(timers) {
        let kind = w.map().catalog().item_kind(id).unwrap();
        let name = &w.item_definition(kind).unwrap().name;
        let told = format!("The {name} will not go off");
        assert!(save.warnings().iter().any(|s| s.contains(&told)), "{id}");
        assert_eq!(ids(&w, id).len(), 1, "{id}");
    }
    let mut warnings = save.warnings().iter();
    assert!(!warnings.any(|s| s.contains("not resumed") || s.contains("Lit explosives")));
}

/// An imported smoke or gas canister gives off its field for the time that BN
/// left on it and is empty afterwards. BN saves the seconds left, and CRT
/// keeps the seconds passed, so the import has to turn the count around.
#[test]
fn an_armed_canister_goes_on_for_its_remaining_time() {
    for id in ["gasbomb_act", "smokebomb_act"] {
        let bomb = json!({"typeid":id,"active":true,"item_counter":4});
        let save = source(json!([bomb]), json!([]), &[]);
        assert!(!save
            .warnings()
            .iter()
            .any(|s| s.contains("will not go off")));
        let mut w = resume(&save, &layered(&save));
        w.advance_time(300).unwrap();
        assert_eq!(ids(&w, id).len(), 1, "{id}");
        assert!(w.fields_at(w.player()).next().is_some(), "{id}");
        w.advance_time(100).unwrap();
        assert!(ids(&w, id).is_empty(), "{id}");
        assert_eq!(ids(&w, "canister_empty").len(), 1, "{id}");
    }
}

/// An imported active incendiary grenade or single firecracker keeps its
/// remaining fuse and goes off on schedule, while a pack of firecrackers
/// computes its fuse from `bday` (clamped age 0..=2) and its bangs from
/// `charges` (clamped 0..=26; 0 vanishes silently after 1s).
#[test]
fn imported_incendiaries_and_firecrackers_follow_their_timers() {
    let mut inc = lit(3, 1);
    inc["typeid"] = json!("grenade_inc_act");
    let save = source(json!([inc]), json!([]), &[]);
    let mut w = resume(&save, &layered(&save));
    assert_eq!(fuses(&w), [(3, HOME)]);
    w.advance_time(299).unwrap();
    assert_eq!(ids(&w, "grenade_inc_act").len(), 1);
    w.advance_time(1).unwrap();
    assert!(ids(&w, "grenade_inc_act").is_empty());
    assert_eq!(ids(&w, "canister_empty").len(), 1);

    let mut single = lit(2, 1);
    single["typeid"] = json!("firecracker_act");
    let save = source(json!([single]), json!([]), &[]);
    let mut w = resume(&save, &layered(&save));
    assert_eq!(fuses(&w), [(2, HOME)]);
    let heard = |w: &World<'_>, volume: u8| {
        let att = w.weather().map_or(0, |wt| wt.sound_attenuation);
        volume.saturating_sub(att)
    };
    w.advance_time(100).unwrap();
    assert_eq!(w.sound_at(HOME), heard(&w, 40));
    w.advance_time(100).unwrap();
    assert_eq!(w.sound_at(HOME), heard(&w, 80));
    assert!(ids(&w, "firecracker_act").is_empty());

    let turn: i64 = 123;
    for (age, expected_fuse) in [(0i64, 3u64), (1, 2), (2, 1), (50, 1), (-10, 3)] {
        let pack = json!({
            "typeid": "firecracker_pack_act",
            "active": true,
            "charges": 9,
            "bday": turn - age,
        });
        let save = source(json!([pack]), json!([]), &[]);
        let mut w = resume(&save, &layered(&save));
        assert_eq!(fuses(&w), [(expected_fuse, HOME)], "age={age}");
        let mut bangs = 0u16;
        for _ in 1..=10 {
            w.advance_time(100).unwrap();
            if let Some(r) = w.ranged_report() {
                if r.projectile == "firecracker_pack_act" && r.explosion_radius == 0 {
                    bangs += r.pellets;
                }
            }
            if ids(&w, "firecracker_pack_act").is_empty() {
                break;
            }
        }
        assert_eq!(bangs, 9, "age={age}");
    }

    // 0 charges: fuse 1, disappears silently without a bang.
    let spent = json!({
        "typeid": "firecracker_pack_act",
        "active": true,
        "charges": 0,
        "bday": turn,
    });
    let save = source(json!([spent]), json!([]), &[]);
    let mut w = resume(&save, &layered(&save));
    assert_eq!(fuses(&w), [(1, HOME)]);
    w.advance_time(100).unwrap();
    assert!(ids(&w, "firecracker_pack_act").is_empty());
    assert_eq!(w.sound_at(HOME), 0);

    // 99 charges: clamped to 26 (and BN's T=7 rule yields 25 or 26 bangs).
    let huge = json!({
        "typeid": "firecracker_pack_act",
        "active": true,
        "charges": 99,
        "bday": turn,
    });
    let save = source(json!([huge]), json!([]), &[]);
    let mut w = resume(&save, &layered(&save));
    let id = ids(&w, "firecracker_pack_act")[0];
    assert_eq!(w.item_state(id).and_then(|s| s.rounds), Some(26));
    let mut bangs = 0u16;
    for _ in 0..12 {
        w.advance_time(100).unwrap();
        if let Some(r) = w.ranged_report() {
            if r.projectile == "firecracker_pack_act" && r.explosion_radius == 0 {
                bangs += r.pellets;
            }
        }
        if ids(&w, "firecracker_pack_act").is_empty() {
            break;
        }
    }
    assert!(matches!(bangs, 25 | 26), "bangs={bangs}");
}

/// Not everything that looks lit has a fuse. BN saves some sticks unlit, Both must come in without stopping the
/// import and stay quiet, next to rocket candy that really burns.
#[test]
fn only_a_burning_blast_gets_a_fuse() {
    let pack = json!([
        {"typeid":STICK,"charges":5},
        {"typeid":"dynamite"},
        {"typeid":"tool_rocket_candy_act","active":true,"charges":1}
    ]);
    let save = source(pack, json!([]), &[]);
    let mut w = layered(&save);
    let quiet = [STICK, "dynamite"];
    assert!(quiet
        .iter()
        .all(|id| w.item_state(ids(&w, id)[0]).is_none()));
    assert_eq!(fuses(&w), [(2, HOME)]);
    w.advance_time(2_500).unwrap();
    assert!(quiet.iter().all(|id| ids(&w, id).len() == 1));
    assert!(ids(&w, "tool_rocket_candy_act").is_empty());
}

/// A lit flashbang and gas bomb of a BN save keep their fuse and go off on the
/// survivor's square and in the next square. A checkpoint in between loads.
#[test]
fn lit_flash_and_gas_bombs_go_off_after_their_fuse() {
    let bomb = |id: &str, charges| json!({"typeid":id,"active":true,"charges":charges});
    let save = source(
        json!([bomb("flashbang_act", 3)]),
        json!([bomb("tear_gas_payload_act", 2)]),
        &[],
    );
    assert!(save.warnings().iter().any(|s| s.contains("Lit explosives")));
    let mut w = layered(&save);
    // BN goes off in the turn that finds no charge left.
    assert_eq!(fuses(&w), [(3, EAST), (4, HOME)]);
    w.advance_time(150).unwrap();
    let mut w = resume(&save, &w);
    w.advance_time(250).unwrap();
    assert!(fuses(&w).is_empty());
    assert!(ids(&w, "flashbang_act").is_empty());
    assert!(ids(&w, "tear_gas_payload_act").is_empty());
}

/// Carry a stick away from the square where the save held it. It must go
/// off on the survivor's last square, hurt the survivor and use the item up,
/// with a checkpoint in the middle of the fuse or without one.
#[test]
fn a_carried_charge_goes_off_where_the_survivor_stands() {
    let save = source(json!([lit(3, 1)]), json!([]), &[69, 70, 71]);
    let mut straight = layered(&save);
    let mut resumed = layered(&save);
    let stand = Point { x: 63, y: 65 };
    for (w, reload) in [(&mut straight, false), (&mut resumed, true)] {
        for left in [2, 1] {
            let before = w.elapsed_moves();
            assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
            assert!(w.elapsed_moves() < before + 200);
            assert_eq!(fuses(w)[0].1, w.player(), "{left}");
            if reload {
                let deadline = w.active_explosives()[0].detonate_at;
                *w = resume(&save, w);
                assert_eq!(w.active_explosives()[0].detonate_at, deadline);
            }
        }
        assert_eq!(w.player(), stand);
        assert_eq!(w.active_explosives()[0].detonate_at, 300);
        let hp = w.hp();
        w.advance_time(300 - w.elapsed_moves() as u32).unwrap();
        assert_eq!(w.ranged_report().unwrap().impact, stand);
        assert!(w.hp() < hp);
        assert!(ids(w, STICK).is_empty());
        // Only the nearest zombie is within the outer half of six squares.
        assert_eq!(health(w), [30, 80, 80]);
    }
    assert_eq!(state(&straight), state(&resumed));
}

/// Throw a stick with six turns left, reload while its fuse burns and wait.
/// The throw must neither restart nor shorten the fuse, and the stick stays
/// an item that lies where it landed until then.
#[test]
fn a_thrown_charge_keeps_its_deadline() {
    let save = source(json!([lit(6, 1)]), json!([]), &[70, 71]);
    let mut w = layered(&save);
    let id = ids(&w, STICK)[0];
    assert_eq!(w.active_explosives()[0].detonate_at, 600);
    assert_eq!(w.apply(Action::Throw { id, target: EAST }), Outcome::Thrown);
    let landed = w.instance(id).unwrap().position.unwrap();
    assert_eq!(landed, EAST);
    let [bomb] = w.active_explosives() else {
        panic!("one charge expected");
    };
    assert_eq!((bomb.detonate_at, bomb.position), (600, landed));
    let mut w = resume(&save, &w);
    w.advance_time(599 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(health(&w), [80, 80]);
    let mut w = resume(&save, &w);
    w.advance_time(1).unwrap();
    assert_eq!(w.ranged_report().unwrap().impact, landed);
    // 50 from the blast plus 12 from blast fling.
    assert_eq!(health(&w), [18, 18]);
    assert!(ids(&w, STICK).is_empty() && fuses(&w).is_empty());
}

/// The survivor holds a stick with six turns left beside an open window.
fn window() -> BnSave {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([lit(5, None)]);
    });
    edit_map(&files, MAP, |row| {
        row["terrain"] = json!([
            ["t_floor", 65],
            "t_stairs_down",
            "t_single_pane_glass_open",
            ["t_floor", 77]
        ]);
        row["items"] = json!([]);
    });
    files.load().unwrap()
}

/// An open window holds no items. A stick thrown there is used up like any
/// thrown charge, but it still goes off there at the old time.
#[test]
fn a_charge_thrown_where_nothing_can_lie_still_goes_off() {
    let save = window();
    let mut w = layered(&save);
    let id = ids(&w, STICK)[0];
    assert_eq!(w.apply(Action::Throw { id, target: EAST }), Outcome::Thrown);
    assert!(w.instance(id).is_none());
    assert_eq!(w.active_explosives()[0].item, None);
    let mut w = resume(&save, &w);
    w.advance_time(599 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(fuses(&w).len(), 1);
    w.advance_time(1).unwrap();
    assert_eq!(w.ranged_report().unwrap().impact, EAST);
    assert!(fuses(&w).is_empty());
}

/// Pick a burning stick up, put it down two squares further and walk on.
/// The charge follows the item at every step and stays with it at the end.
#[test]
fn a_charge_follows_its_item_between_hands_and_ground() {
    let save = source(json!([]), json!([lit(20, None)]), &[]);
    let mut w = layered(&save);
    let id = ids(&w, STICK)[0];
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    assert_eq!(fuses(&w)[0].1, w.player());
    let position = w.player();
    let drop = Action::Drop {
        id,
        count: 1,
        position,
    };
    assert!(matches!(w.apply(drop), Outcome::Dropped(_)));
    for _ in 0..3 {
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    let mut w = resume(&save, &w);
    assert_eq!(w.active_explosives()[0].position, position);
    assert_eq!(w.active_explosives()[0].detonate_at, 2_100);
    w.advance_time(2_100 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(w.ranged_report().unwrap().impact, position);
}

/// BN lost the charges of this stick when it loaded the save, and a fuse of
/// zero goes off in the next turn. Save before and after it: loading must
/// neither delay the blast nor repeat it.
#[test]
fn a_spent_fuse_goes_off_exactly_once() {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        let row = |&x: &u16| {
            json!({"typeid":"mon_zombie","hp":80,"speed":1,
                "pos_abs":[i32::from(x) - 72, -7, 0]})
        };
        s["active_monsters"] = [70_u16, 71].iter().map(row).collect();
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([]);
        // Stand out of point-blank blast range so the survivor lives to wait
        // another 500 moves and prove the spent fuse never fires a second time.
        s["player"]["abs_pos"] = json!([-10, -7, 0]);
    });
    edit_map(&files, MAP, |row| {
        row["items"] = json!([6, 5, [lit(None, None)]]);
    });
    let save = files.load().unwrap();
    let mut w = resume(&save, &layered(&save));
    w.advance_time(50).unwrap();
    for _ in 0..3 {
        w = resume(&save, &w);
        assert_eq!(w.active_explosives()[0].detonate_at, 100);
    }
    w.advance_time(50).unwrap();
    let after = health(&w);
    // The blast deals 50 (leaving 30); collapsing floor debris may take more.
    assert!(after.iter().all(|&hp| (1..=30).contains(&hp)), "{after:?}");
    let mut w = resume(&save, &w);
    w.advance_time(500).unwrap();
    assert_eq!(health(&w), after);
    assert!(ids(&w, STICK).is_empty() && fuses(&w).is_empty());
}

/// Two sticks side by side each have a fuse. The first blast may not use up
/// or delay the other one.
#[test]
fn every_charge_has_a_fuse_of_its_own() {
    let save = source(json!([lit(8, None)]), json!([lit(2, None)]), &[70]);
    let mut w = layered(&save);
    assert_eq!(fuses(&w), [(3, EAST), (9, HOME)]);
    w.advance_time(300).unwrap();
    // 50 from the blast plus 21 from the collapsing floor debris plus 6 from blast fling.
    assert_eq!(health(&w), [3]);
    let w = resume(&save, &w);
    assert_eq!(fuses(&w), [(6, HOME)]);
    assert_eq!(ids(&w, STICK).len(), 1);
}

/// A stick lies in the cellar. Its fuse waits while the survivor is
/// upstairs, burns from the moment of arrival, and nobody can leave it.
#[test]
fn a_fuse_on_another_floor_waits_for_the_survivor() {
    let files = native_column();
    edit_native(&files, "test.sav", |s| s["active_monsters"] = json!([]));
    edit_map(&files, "maps/-1.-1.-1/-1.-1.-1.map", |row| {
        row["items"] = json!([1, 5, [lit(9, None)]]);
    });
    let save = files.load().unwrap();
    let mut w = layered(&save);
    w.advance_time(2_000).unwrap();
    assert!(fuses(&w).is_empty());
    let mut w = resume(&save, &w);
    let left = w.elapsed_moves();
    w.travel_native(Vertical::Down).unwrap();
    let [bomb] = w.active_explosives() else {
        panic!("one charge expected");
    };
    assert_eq!(bomb.detonate_at, left + 1_000);
    assert!(w.clone().travel_native(Vertical::Up).is_err());
    let mut w = resume(&save, &w);
    w.advance_time((left + 1_000 - w.elapsed_moves()) as u32)
        .unwrap();
    assert!(ids(&w, STICK).is_empty());
}

/// The basket of the bicycle holds a stick, where its fuse waits. Taken out
/// it burns, and stowing it again would stop the fuse, so that is refused.
#[test]
fn a_burning_charge_cannot_be_hidden_in_a_vehicle() {
    let files = Files::new();
    edit_map(&files, MAP, |row| {
        row["vehicles"][0]["posx"] = json!(5);
        row["vehicles"][0]["posy"] = json!(6);
        row["vehicles"][0]["parts"][1]["items"] = json!([lit(9, None)]);
        row["items"] = json!([]);
    });
    let save = files.load().unwrap();
    let mut w = start(&save);
    assert!(fuses(&w).is_empty());
    let car = w.vehicles().next().unwrap();
    let (vehicle, item) = (car.id, car.cargo[0]);
    assert_eq!(w.item_state(item).unwrap().fuse, Some(10));
    w.vehicle_action(vehicle, VehicleAction::Retrieve(item))
        .unwrap();
    assert_eq!(w.active_explosives()[0].item, Some(item));
    let before = state(&w);
    let error = w
        .vehicle_action(vehicle, VehicleAction::Store(item))
        .unwrap_err();
    assert!(format!("{error:#}").contains("burning fuse"), "{error}");
    assert_eq!(state(&w), before);
}

/// A checkpoint may not give a charge more time, another blast, someone
/// else's item or a second fuse on one stick.
#[test]
fn a_changed_fuse_is_refused() {
    let save = source(json!([lit(6, None)]), json!([]), &[]);
    let mut w = layered(&save);
    w.advance_time(200).unwrap();
    let saved = state(&w);
    let row = "/ranged/explosives/0";
    let good = saved.pointer(row).unwrap().clone();
    let restore = |saved: Value| {
        let snapshot = serde_json::from_value(saved).unwrap();
        layered(&save).restore_snapshot(&snapshot, |_| unreachable!())
    };
    restore(saved.clone()).unwrap();
    for (field, value) in [
        ("detonate_at", json!(901)),
        ("detonate_at", json!(200)),
        ("item", json!(1)),
        ("item_id", json!("grenade_act")),
        ("position", json!({"x":900,"y":0})),
    ] {
        let mut bad = saved.clone();
        bad.pointer_mut(row).unwrap()[field] = value;
        assert!(restore(bad).is_err(), "{field}");
    }
    for (field, value) in [("fuse", 60), ("fuse", 0), ("damage", 1)] {
        let mut bad = saved.clone();
        bad.pointer_mut(row).unwrap()["stats"][field] = json!(value);
        assert!(restore(bad).is_err(), "{field}");
    }
    let mut bad = saved;
    bad["ranged"]["explosives"] = json!([good, good]);
    assert!(restore(bad).is_err(), "two fuses");
}

/// A checkpoint can also change the fuse by what it leaves out. Remove the
/// deadline of a stick, unlink a charge from its stick, or give both records
/// of the fuse the same longer time. A stick or a hammer that was not lit in
/// BN cannot get a fuse either. All of these must be refused.
#[test]
fn a_fuse_must_come_from_the_bn_save() {
    let pack = json!([lit(6, None), {"typeid":STICK,"charges":5}, {"typeid":"hammer"}]);
    let save = source(pack, json!([]), &[]);
    let mut w = layered(&save);
    w.advance_time(200).unwrap();
    let burning = w.active_explosives()[0].item.unwrap();
    let quiet = ids(&w, STICK).into_iter().find(|&id| id != burning);
    let hammer = ids(&w, "hammer")[0];
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut saved = state(&w);
        change(&mut saved);
        let snapshot = serde_json::from_value(saved).unwrap();
        let result = layered(&save).restore_snapshot(&snapshot, |_| unreachable!());
        result.map_err(|error| format!("{error:#}")).err()
    };
    assert_eq!(refused(&|_| ()), None);
    let changed = Some("changed fuse of a lit explosive".to_owned());
    let bombs = "/ranged/explosives";
    let forgotten = refused(&|s| *s.pointer_mut(bombs).unwrap() = json!([]));
    assert_eq!(forgotten, changed);
    let unlinked = |fuse: u16| {
        refused(&|s| {
            let bomb = &mut s.pointer_mut(bombs).unwrap()[0];
            bomb.as_object_mut().unwrap().remove("item");
            bomb["stats"]["fuse"] = json!(fuse);
        })
    };
    assert!(unlinked(7).is_some() && unlinked(60).is_some());
    let longer = refused(&|s| {
        s.pointer_mut(bombs).unwrap()[0]["stats"]["fuse"] = json!(60);
        object(s, burning).unwrap()["native"]["fuse"] = json!(60);
    });
    assert_eq!(longer, changed);
    for id in [quiet.unwrap(), hammer] {
        let lit = refused(&|s| object(s, id).unwrap()["native"] = json!({"fuse":7}));
        assert_eq!(lit, changed, "{id}");
    }
}

/// The charge that flew into a window has no item left. A checkpoint may keep
/// it with the time of the BN save, and with no other time.
#[test]
fn a_charge_without_its_item_keeps_the_time_of_the_save() {
    let save = window();
    let mut w = layered(&save);
    let id = ids(&w, STICK)[0];
    assert_eq!(w.apply(Action::Throw { id, target: EAST }), Outcome::Thrown);
    for (fuse, accepted) in [(6, true), (5, false), (60, false)] {
        let mut saved = state(&w);
        assert!(saved["ranged"]["explosives"][0].get("item").is_none());
        saved["ranged"]["explosives"][0]["stats"]["fuse"] = json!(fuse);
        let snapshot = serde_json::from_value(saved).unwrap();
        let result = layered(&save).restore_snapshot(&snapshot, |_| unreachable!());
        assert_eq!(result.is_ok(), accepted, "{fuse} {result:?}");
    }
}

/// The neighbor carries a lit stick. Its fuse waits there, and a checkpoint
/// must find it in the BN save although the stick is on no floor.
#[test]
fn a_fuse_with_a_resident_survives_a_reload() {
    let files = native_column();
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["inv"] = json!([lit(9, None)])
    });
    let save = files.load().unwrap();
    let mut w = layered(&save);
    let lit = w.npcs().flat_map(|n| n.gear.iter()).flat_map(|g| g.ids());
    let lit: Vec<_> = lit.filter(|&id| w.item_state(id).is_some()).collect();
    assert_eq!(lit.len(), 1);
    w.advance_time(2_000).unwrap();
    let w = resume(&save, &w);
    assert!(fuses(&w).is_empty());
    assert_eq!(w.item_state(lit[0]).unwrap().fuse, Some(10));
}

/// Release 0.208 had no lit items. Its import refuses the new record, and a
/// stick that its survivor lights by throwing works and saves as before.
#[test]
fn an_earlier_campaign_has_no_lit_items() {
    let raw = |pack| {
        let mut raw = serde_json::to_value(source(pack, json!([]), &[])).unwrap();
        rewind(&mut raw, "0.208.0");
        raw
    };
    let new: BnSave = serde_json::from_value(raw(json!([lit(6, None)]))).unwrap();
    assert!(new.validate().is_err());
    let old: BnSave = serde_json::from_value(raw(json!([{"typeid":"dynamite"}]))).unwrap();
    let mut w = layered(&old);
    let id = ids(&w, "dynamite")[0];
    assert_eq!(w.apply(Action::Throw { id, target: EAST }), Outcome::Thrown);
    assert!(w.instance(id).is_none());
    let mut w = resume(&old, &w);
    let bomb = state(&w)["ranged"]["explosives"][0].clone();
    assert_eq!(bomb["detonate_at"], 2_000);
    assert!(bomb.get("item").is_none());
    w.advance_time(2_000 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(w.ranged_report().unwrap().impact, EAST);
}

/// Write a fuse on a stick in a checkpoint. A campaign that started with
/// 0.208 must refuse the unknown record itself. The current release knows the
/// record, and refuses it because the stick was not lit in the BN save.
#[test]
fn an_earlier_checkpoint_cannot_gain_a_fuse() {
    for (version, reason) in [
        (None, "changed fuse of a lit explosive"),
        (Some("0.208.0"), "invalid item state"),
    ] {
        let save = source(json!([{"typeid":STICK,"charges":5}]), json!([]), &[]);
        let mut raw = serde_json::to_value(save).unwrap();
        if let Some(version) = version {
            rewind(&mut raw, version);
        }
        let save: BnSave = serde_json::from_value(raw).unwrap();
        let mut saved = state(&layered(&save));
        let id = ids(&layered(&save), STICK)[0];
        let stick = object(&mut saved, id).expect("the stick is in the checkpoint");
        stick["native"] = json!({"fuse":6});
        let snapshot = serde_json::from_value(saved).unwrap();
        let result = layered(&save).restore_snapshot(&snapshot, |_| unreachable!());
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains(reason), "{version:?} {error}");
    }
}

/// The saved object with this id, wherever the checkpoint keeps it.
fn object(value: &mut Value, id: u64) -> Option<&mut Value> {
    if value.get("kind").is_some() && value.get("id").is_some_and(|n| n == id) {
        return Some(value);
    }
    match value {
        Value::Array(rows) => rows.iter_mut().find_map(|v| object(v, id)),
        Value::Object(rows) => rows.values_mut().find_map(|v| object(v, id)),
        _ => None,
    }
}
