//! Constructions that BN had begun: three sites as the native capture
//! `construction` holds them. A half wall and spikes in a pit are next to the
//! survivor, a grave that CRT cannot build is in the cellar.
use super::*;
use crt_core::{overmap::Vertical, Action, Reclaimed, TrapOutcome};
use std::collections::BTreeMap;

const HOME: &str = "maps/-1.-1.0/-1.-1.0.map";
const CELLAR: &str = "maps/-1.-1.-1/-1.-1.-1.map";
/// The half wall, west of the survivor.
const WALL: Point = Point { x: 64, y: 65 };
/// The spikes in the pit, south-west of the survivor.
const PIT: Point = Point { x: 64, y: 66 };
/// The grave, above the survivor's square in the cellar.
const GRAVE: Point = Point { x: 65, y: 64 };

fn edit(files: &Files, path: &str, change: impl FnOnce(&mut Value)) {
    let path = files.0.join(path);
    let mut rows: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    change(&mut rows[0]);
    fs::write(path, rows.to_string()).unwrap();
}

fn parts(id: &str, count: usize) -> Vec<Value> {
    vec![json!({ "typeid": id }); count]
}

fn wall_parts() -> Value {
    let mut list = parts("2x4", 10);
    list.push(json!({"typeid":"nail","charges":20}));
    json!(list)
}

/// The home submap has the two sites on the valley floor. `extra` replaces
/// the list of the home submap when given.
fn sites(extra: Option<Value>) -> Files {
    let files = native_column();
    let home = extra.unwrap_or_else(|| {
        json!([
            4,
            5,
            0,
            5_000_000,
            "constr_wall_half",
            wall_parts(),
            4,
            6,
            0,
            2_500_000,
            "constr_pit_spiked",
            parts("pointy_stick", 4)
        ])
    });
    edit(&files, HOME, |map| {
        map["terrain"] = json!([
            ["t_floor", 65],
            "t_stairs_down",
            ["t_floor", 10],
            "t_pit",
            ["t_floor", 67]
        ]);
        map["traps"] = json!([[4, 5, "tr_unfinished_construction"]]);
        map["partial_constructions"] = home;
    });
    edit(&files, CELLAR, |map| {
        map["traps"] = json!([[5, 4, "tr_unfinished_construction"]]);
        map["partial_constructions"] = json!([
            5, 4, -1, 1_000_000, "constr_grave", [{"typeid":"rock","charges":20}]
        ]);
    });
    let text = fs::read_to_string(files.0.join("test.sav")).unwrap();
    let mut player: Value = serde_json::from_str(text.split_once('\n').unwrap().1).unwrap();
    player["active_monsters"] = json!([]);
    // Noon, for the work needs light.
    player["turn"] = json!(43_200);
    files.write("test.sav", player);
    files
}

fn begin(save: &BnSave) -> World<'static> {
    let mut w = layered(save);
    w.enable_traps(81).unwrap();
    w
}

fn imported() -> BnSave {
    sites(None).load().unwrap()
}

fn skills(level: u8) -> BTreeMap<String, u8> {
    [("fabrication".to_owned(), level)].into()
}

/// Every item on a square with its number of pieces or rounds.
fn lying(w: &World<'_>, at: Point) -> BTreeMap<String, u32> {
    let mut found = BTreeMap::new();
    for it in w.instances().filter(|it| it.position == Some(at)) {
        let n = w.loose_rounds(it.id).map_or(u32::from(it.count), u32::from);
        *found.entry(w.item_id(it.kind).to_owned()).or_insert(0) += n;
    }
    found
}

fn stock(rows: &[(&str, u32)]) -> BTreeMap<String, u32> {
    rows.iter().map(|&(id, n)| (id.to_owned(), n)).collect()
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn works(w: &World<'_>) -> Value {
    saved(w)["settlement"]["zones"]["valley"]["works"].clone()
}

fn reload(save: &BnSave, w: &World<'_>) -> World<'static> {
    let mut copy = begin(save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&copy), saved(w));
    copy
}

fn summary(w: &World<'_>, at: Point) -> (Option<String>, u32, Option<u32>, BTreeMap<String, u32>) {
    let site = w.build_site(at).expect("a site");
    let parts = site
        .parts
        .iter()
        .map(|(&k, &n)| (k.to_owned(), n))
        .collect();
    (site.plan.map(str::to_owned), site.percent, site.left, parts)
}

/// BN saves a site as a record with its progress and the materials it took.
/// All three must arrive, the one on a pit without the marker trap too, and
/// the materials must not lie in the world. The same after the import was
/// written to JSON and read back without the BN files.
#[test]
fn unfinished_constructions_arrive_with_their_progress_and_materials() {
    let files = sites(None);
    let save = files.load().unwrap();
    assert_eq!(save.world_info().unwrap()["unfinished"], 3);
    drop(files);
    let text = serde_json::to_string(&save).unwrap();
    for save in [save, serde_json::from_str::<BnSave>(&text).unwrap()] {
        let mut w = begin(&save);
        assert_eq!(
            summary(&w, WALL),
            (
                Some("constr_wall_half".into()),
                50,
                Some(135_000),
                stock(&[("2x4", 10), ("nail", 20)])
            )
        );
        assert_eq!(
            summary(&w, PIT),
            (
                Some("constr_pit_spiked".into()),
                25,
                Some(22_500),
                stock(&[("pointy_stick", 4)])
            )
        );
        assert!(lying(&w, WALL).is_empty() && lying(&w, PIT).is_empty());
        assert!(works(&w).is_null(), "untouched sites save nothing");
        w.travel_native(Vertical::Down).unwrap();
        assert_eq!(
            summary(&w, GRAVE),
            (
                Some("constr_grave".into()),
                10,
                None,
                stock(&[("rock", 20)])
            )
        );
    }
}

/// Finishing takes no materials and no tools. 135,000 moves are left of the
/// 270,000 of the wall, done in three sessions with a save in between. The
/// survivor keeps the same materials in the pack as before.
#[test]
fn a_site_is_finished_without_paying_again() {
    let save = imported();
    let mut w = begin(&save);
    let board = data().item_kind("2x4").unwrap();
    for _ in 0..4 {
        w.give_starting_item(board).unwrap();
    }
    let before = w.instances().count();
    let mut moves = Vec::new();
    let mut percent = Vec::new();
    for _ in 0..2 {
        let report = w.resume_site(WALL, &skills(2), 60_000).unwrap();
        assert!(!report.completed && !report.unskilled);
        moves.push(report.moves);
        percent.push(w.build_site(WALL).unwrap().percent);
        w = reload(&save, &w);
    }
    assert_eq!(works(&w), json!({"7864": {"left": 1_500_000}}));
    let report = w.resume_site(WALL, &skills(2), 60_000).unwrap();
    moves.push(report.moves);
    assert!(report.completed);
    assert_eq!(moves, [60_000, 60_000, 15_000]);
    assert_eq!(percent, [72, 94]);
    assert_eq!(w.elapsed_moves(), 135_000);
    assert_eq!(w.map().at(WALL).unwrap().terrain.id, "t_wall_half");
    assert!(w.build_site(WALL).is_none() && w.build_site_gone(WALL));
    assert!(w.known_trap(WALL).is_none());
    assert_eq!(w.instances().count(), before);
    assert_eq!(works(&w), json!({"7864": "gone"}));
    let done = saved(&w);
    assert!(w.resume_site(WALL, &skills(2), 100).is_err());
    assert!(w.cancel_site(WALL).is_err());
    assert_eq!(saved(&w), done);
    let w = reload(&save, &w);
    assert!(w.build_site(WALL).is_none());

    // One call, on the pit that has no marker trap.
    let mut w = begin(&save);
    let report = w.resume_site(PIT, &skills(1), 60_000).unwrap();
    assert_eq!((report.moves, report.completed), (22_500, true));
    assert_eq!(w.map().at(PIT).unwrap().terrain.id, "t_pit_spiked");
}

/// Taking a site down returns every saved material to the survivor's square
/// once, without time: the marker trap goes without a roll in BN.
#[test]
fn a_site_taken_down_returns_its_materials_once() {
    let save = imported();
    let mut w = begin(&save);
    w.resume_site(WALL, &skills(2), 60_000).unwrap();
    let back = w.cancel_site(WALL).unwrap();
    assert_eq!(
        back,
        Reclaimed {
            placed: 11,
            spilled: 0,
            lost: 0
        }
    );
    let got = stock(&[("2x4", 10), ("nail", 20)]);
    let mut here = lying(&w, w.player());
    here.retain(|id, _| got.contains_key(id));
    assert_eq!(here, got);
    assert!(lying(&w, WALL).is_empty());
    assert_eq!(w.elapsed_moves(), 60_000);
    assert_eq!(w.map().at(WALL).unwrap().terrain.id, "t_floor");
    assert!(w.known_trap(WALL).is_none() && w.build_site(WALL).is_none());
    let done = saved(&w);
    assert!(w.cancel_site(WALL).is_err());
    assert_eq!(saved(&w), done);
    let mut w = reload(&save, &w);
    assert!(w.cancel_site(WALL).is_err());
    assert_eq!(saved(&w), done);
}

/// Under a site on a pit lies the pit trap. BN tries to disarm it, which
/// always fails and hurts, and returns the materials anyway. It costs the 100
/// moves of an attempt, and the save must load.
#[test]
fn taking_down_a_site_on_a_pit_falls_in_and_keeps_the_materials() {
    let save = imported();
    let mut w = begin(&save);
    let hp = w.hp();
    let back = w.cancel_site(PIT).unwrap();
    assert_eq!(back.placed, 4);
    let event = w.trap_event().unwrap();
    assert_eq!(
        (event.id.as_str(), event.outcome, event.position),
        ("tr_pit", TrapOutcome::Misfire, PIT)
    );
    assert!(w.hp() <= hp);
    // The fall comes first, so its pain slows the rest of the attempt.
    assert_eq!(w.elapsed_moves(), u64::from(w.elapsed_cost(100)));
    assert_eq!(w.player(), Point { x: 65, y: 65 });
    assert_eq!(lying(&w, w.player())["pointy_stick"], 4);
    assert_eq!(w.map().at(PIT).unwrap().terrain.id, "t_pit");
    let mut w = reload(&save, &w);
    assert!(w.cancel_site(PIT).is_err());
}

/// Disarming would remove the only trap that makes a site reachable and lose
/// its materials, so it is refused while the record exists. A new
/// construction on the square is refused too.
#[test]
fn a_site_cannot_be_disarmed_or_built_over() {
    let save = imported();
    let mut w = begin(&save);
    assert!(!w.can_disarm_trap(WALL));
    let before = saved(&w);
    assert!(w.disarm_trap(WALL).is_err());
    let recipes = crt_core::crafting::RecipeCatalog::default();
    let error = w
        .construction_preview(WALL, "constr_chair", &skills(9), &recipes)
        .unwrap_err();
    assert_eq!(error.to_string(), "unfinished construction here");
    assert_eq!(saved(&w), before);
}

/// Taking the floor apart under a site would lose its materials too.
#[test]
fn a_site_cannot_be_taken_apart() {
    let save = imported();
    let w = begin(&save);
    let recipes = crt_core::crafting::RecipeCatalog::default();
    let id = &w.takedowns().next().expect("a take-apart plan").id;
    let error = w
        .construction_preview(WALL, id, &skills(9), &recipes)
        .unwrap_err();
    assert_eq!(error.to_string(), "unfinished construction here");
}

/// BN asks for light before it offers to go on or to cancel. Wait for the
/// night, then try both: each is refused and changes nothing.
#[test]
fn a_site_needs_light_to_go_on_or_to_cancel() {
    let save = imported();
    let mut w = begin(&save);
    for _ in 0..86_400 {
        if !w.can_see_fine_details() {
            break;
        }
        w.apply(Action::Wait);
    }
    assert!(!w.can_see_fine_details() && w.hp() > 0);
    let before = saved(&w);
    let dark = "too dark for construction";
    let error = w.resume_site(WALL, &skills(2), 100).unwrap_err();
    assert_eq!(error.to_string(), dark);
    assert_eq!(w.cancel_site(WALL).unwrap_err().to_string(), dark);
    assert_eq!(saved(&w), before);
}

/// An item on the site does not stop the work. As for every construction, BN
/// moves it aside when the wall is done, and none is lost.
#[test]
fn a_finished_site_moves_the_items_on_it_aside() {
    let save = imported();
    let mut w = begin(&save);
    let board = data().item_kind("2x4").unwrap();
    let id = w.give_starting_item(board).unwrap();
    w.apply(Action::Drop {
        id,
        count: 1,
        position: WALL,
    });
    assert_eq!(lying(&w, WALL), stock(&[("2x4", 1)]));
    while !w.resume_site(WALL, &skills(2), 60_000).unwrap().completed {}
    assert!(lying(&w, WALL).is_empty());
    let at = w.instance(id).unwrap().position;
    assert!(at.is_some() && at != Some(WALL));
    reload(&save, &w);
}

/// Without the skill BN lets the worker work for one turn and keeps that
/// progress. Cancelling needs no skill.
#[test]
fn an_unskilled_worker_adds_one_turn() {
    let save = imported();
    let mut w = begin(&save);
    let report = w.resume_site(WALL, &skills(1), 60_000).unwrap();
    assert_eq!(
        (report.moves, report.completed, report.unskilled),
        (100, false, true)
    );
    assert_eq!(w.build_site(WALL).unwrap().left, Some(134_900));
    let w = reload(&save, &w);
    assert_eq!(w.build_site(WALL).unwrap().left, Some(134_900));
}

/// A plan that CRT does not read, a plan of a mod and the number that old BN
/// versions wrote keep progress and materials. They cannot be continued, can
/// be taken down, and the import says why.
#[test]
fn unknown_plans_can_only_be_taken_down() {
    for (id, plan, warning) in [
        (
            json!("constr_grave"),
            Some("constr_grave"),
            "Unfinished construction constr_grave can only be taken down.",
        ),
        (
            json!("constr_from_a_mod"),
            Some("constr_from_a_mod"),
            "Unfinished construction constr_from_a_mod can only be taken down.",
        ),
        (
            json!(17),
            None,
            "Unfinished constructions of an old BN version can only be taken down.",
        ),
    ] {
        let list = json!([4, 5, 0, 5_000_000, id, wall_parts()]);
        let save = sites(Some(list)).load().unwrap();
        assert!(save.warnings().contains(warning), "{warning}");
        let mut w = begin(&save);
        let site = w.build_site(WALL).unwrap();
        assert_eq!((site.plan, site.percent, site.left), (plan, 50, None));
        assert_eq!(
            w.resume_site(WALL, &skills(9), 100)
                .unwrap_err()
                .to_string(),
            "unsupported unfinished construction"
        );
        assert_eq!(w.cancel_site(WALL).unwrap().placed, 11);
        let back = stock(&[("2x4", 10), ("nail", 20)]);
        let mut here = lying(&w, w.player());
        here.retain(|id, _| back.contains_key(id));
        assert_eq!(here, back);
        assert!(lying(&w, WALL).is_empty());
        let w = reload(&save, &w);
        let mut here = lying(&w, w.player());
        here.retain(|id, _| back.contains_key(id));
        assert_eq!(here, back);
    }
}

/// Water for a construction comes straight from its source, so BN can save it
/// loose and poisoned. It must not stop the import. On ordinary ground it
/// turns into its field, as the drop hook of BN does, and makes no bottle.
#[test]
fn loose_water_in_a_site_spills_when_taken_down() {
    let list = json!([4, 5, 0, 0, "constr_wall_half",
        [{"typeid":"water","charges":8,"poison":3}]]);
    let save = sites(Some(list)).load().unwrap();
    let mut w = begin(&save);
    assert_eq!(w.build_site(WALL).unwrap().left, Some(270_000));
    let back = w.cancel_site(WALL).unwrap();
    assert_eq!((back.placed, back.spilled, back.lost), (0, 1, 0));
    assert!(w.field_at(w.player(), crt_core::FieldKind::Water) > 0);
    assert!(lying(&w, w.player())
        .keys()
        .all(|id| !id.contains("water") && !id.contains("bottle")));
    reload(&save, &w);
}

/// A damaged record is refused at import, with the values that BN never
/// writes. A finished counter is one that BN can write.
#[test]
fn malformed_sites_are_rejected() {
    let row =
        |x: i32, z: i32, counter: i64, id: &str, parts: Value| json!([x, 5, z, counter, id, parts]);
    let good = || json!([]);
    for (list, error) in [
        (row(12, 0, 0, "constr_chair", good()), "outside submap"),
        (
            row(-1, 0, 0, "constr_chair", good()),
            "invalid BN construction position",
        ),
        (row(4, 1, 0, "constr_chair", good()), "another floor"),
        (
            row(4, 0, -1, "constr_chair", good()),
            "construction progress",
        ),
        (
            row(4, 0, 10_000_001, "constr_chair", good()),
            "construction progress",
        ),
        (json!([4, 5, 0, 0, "constr_chair"]), "truncated"),
        (
            json!([
                4,
                5,
                0,
                0,
                "constr_chair",
                [],
                4,
                5,
                0,
                0,
                "constr_chair",
                []
            ]),
            "duplicate",
        ),
        (
            row(4, 0, 0, "constr_chair", json!([{"typeid":"no_such_item"}])),
            "unknown BN item",
        ),
        (row(4, 0, 0, &"x".repeat(257), good()), "construction id"),
        (
            row(
                4,
                0,
                0,
                "constr_chair",
                json!([{"typeid":"water","charges":1,"poison":5}]),
            ),
            "water contamination",
        ),
    ] {
        let found = sites(Some(list.clone())).load().unwrap_err();
        assert!(format!("{found:#}").contains(error), "{list}: {found:#}");
    }
    let list = row(4, 0, 10_000_000, "constr_wall_half", good());
    let save = sites(Some(list)).load().unwrap();
    let mut w = begin(&save);
    let report = w.resume_site(WALL, &skills(2), 60_000).unwrap();
    assert_eq!((report.moves, report.completed), (100, true));
}

/// A snapshot holds only what happened since the import. Rows that the
/// import does not allow, and a restore over other materials, are refused.
#[test]
fn forged_work_rows_are_rejected() {
    let save = imported();
    let mut w = begin(&save);
    w.resume_site(WALL, &skills(2), 60_000).unwrap();
    let good = saved(&w);
    for (rows, error) in [
        (json!({"7864": {"left": 0}}), "construction progress"),
        (
            json!({"7864": {"left": 13_500_000}}),
            "construction progress",
        ),
        (
            json!({"7864": {"left": 7_499_999}}),
            "construction progress",
        ),
        (json!({"7863": "gone"}), "unknown construction site"),
        (json!({"7864": "gone"}), "marker returned"),
    ] {
        let mut forged = good.clone();
        forged["settlement"]["zones"]["valley"]["works"] = rows;
        let forged = serde_json::from_value(forged).unwrap();
        let found = begin(&save)
            .restore_snapshot(&forged, |_| unreachable!())
            .unwrap_err();
        assert!(format!("{found:#}").contains(error), "{found:#}");
    }
    let list = json!([
        4,
        5,
        0,
        5_000_000,
        "constr_wall_half",
        parts("2x4", 1),
        4,
        6,
        0,
        2_500_000,
        "constr_pit_spiked",
        parts("pointy_stick", 4)
    ]);
    let other = sites(Some(list)).load().unwrap();
    let snapshot = serde_json::from_value(good).unwrap();
    let found = begin(&other)
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap_err();
    assert!(
        format!("{found:#}").contains("map has changed"),
        "{found:#}"
    );
}

/// An import of an older release wrote no sites. It loads as before: the
/// marker is an ordinary trap that can be disarmed, and nothing new is saved.
/// A record that an older release could not write is refused.
#[test]
fn an_older_import_stays_as_it_was() {
    let mut newer = serde_json::to_value(imported()).unwrap();
    rewind(&mut newer, "0.209.0");
    let found = serde_json::from_value::<BnSave>(newer)
        .map_err(anyhow::Error::from)
        .and_then(|save| save.validate())
        .unwrap_err();
    assert!(found.to_string().contains("rules"), "{found}");

    let files = sites(None);
    for path in [HOME, CELLAR] {
        edit(&files, path, |map| {
            map.as_object_mut().unwrap().remove("partial_constructions");
        });
    }
    let mut value = serde_json::to_value(files.load().unwrap()).unwrap();
    rewind(&mut value, "0.209.0");
    let save: BnSave = serde_json::from_value(value).unwrap();
    let mut w = begin(&save);
    assert!(w.build_site(WALL).is_none() && !w.has_build_sites());
    assert!(w.can_disarm_trap(WALL));
    w.disarm_trap(WALL).unwrap();
    assert!(works(&w).is_null());
}

/// The sites with another terrain and trap under the half wall. `plan` is its
/// construction and `counter` its progress; `skill` is the trap skill.
fn wall_on(terrain: &str, trap: Option<&str>, plan: &str, counter: u32, skill: u8) -> Files {
    let files = sites(Some(json!([
        4,
        5,
        0,
        counter,
        plan,
        parts("pointy_stick", 2)
    ])));
    edit(&files, HOME, |map| {
        // The survivor stands under the open sky, which lights the work.
        map["terrain"] = json!([["t_floor", 64], terrain, "t_dirt", ["t_floor", 78]]);
        map["traps"] = match trap {
            Some(trap) => json!([[4, 5, trap]]),
            None => json!([]),
        };
    });
    let text = fs::read_to_string(files.0.join("test.sav")).unwrap();
    let mut player: Value = serde_json::from_str(text.split_once('\n').unwrap().1).unwrap();
    player["player"]["skills"] = json!({ "traps": skill });
    files.write("test.sav", player);
    files
}

fn deploying(save: &BnSave, seed: u64) -> World<'static> {
    let mut w = layered(save);
    w.enable_traps(seed).unwrap();
    w.enable_trap_deployment(data().recipe_catalog().unwrap())
        .unwrap();
    w
}

fn reloaded(mut copy: World<'static>, w: &World<'_>) -> World<'static> {
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&copy), saved(w));
    copy
}

/// A square is free again when its site was taken down or finished without a
/// terrain trap. A trap that the survivor puts there afterwards must not
/// count as the returned marker: the save would never load again.
#[test]
fn a_new_trap_on_a_former_site_saves_and_loads() {
    // A half wall is cancelled; a carpet is finished and stays open.
    for (finish, plan) in [(false, "constr_wall_half"), (true, "constr_carpet_red")] {
        let marker = Some("tr_unfinished_construction");
        let save = wall_on("t_floor", marker, plan, 10_000_000, 0)
            .load()
            .unwrap();
        let mut w = deploying(&save, 81);
        let tool = data().item_kind("beartrap").unwrap();
        let id = w.give_starting_item(tool).unwrap();
        if finish {
            assert!(w.resume_site(WALL, &skills(9), 100).unwrap().completed);
        } else {
            w.cancel_site(WALL).unwrap();
        }
        w.deploy_trap(WALL, id, false).unwrap();
        assert_eq!(w.known_trap(WALL).unwrap().id, "tr_beartrap");
        reloaded(deploying(&save, 81), &w);
    }
}

/// A trap of the terrain that needs no skill, the downspout funnel, cannot be
/// removed in BN. Taking the site down leaves it, costs no time and writes
/// nothing about the trap.
#[test]
fn a_site_on_a_downspout_funnel_is_taken_down() {
    let save = wall_on("t_gutter_downspout", None, "constr_deconstruct", 0, 0)
        .load()
        .unwrap();
    let mut w = begin(&save);
    assert_eq!(w.cancel_site(WALL).unwrap().placed, 2);
    assert!(w.trap_event().is_none());
    assert_eq!(w.elapsed_moves(), 0);
    reload(&save, &w);
}

/// BN tries whatever trap lies under a site, also one that CRT does not let
/// the survivor disarm (goo), a hidden one and an inert telepad. Every
/// outcome must save and load. An easy trap takes no time, as in BN.
#[test]
fn any_trap_under_a_site_gives_a_save_that_loads() {
    let plan = "constr_wall_half";
    let save = wall_on("t_floor", Some("tr_goo"), plan, 0, 8)
        .load()
        .unwrap();
    let mut seen = Vec::new();
    for seed in 0..60 {
        let mut w = layered(&save);
        w.enable_traps(seed).unwrap();
        w.cancel_site(WALL).unwrap();
        let outcome = w.trap_event().unwrap().outcome;
        if !seen.contains(&outcome) {
            seen.push(outcome);
            let mut copy = layered(&save);
            copy.enable_traps(seed).unwrap();
            reloaded(copy, &w);
        }
    }
    assert_eq!(seen.len(), 3, "{seen:?}");
    for trap in ["tr_telepad", "tr_cot", "tr_glow"] {
        let save = wall_on("t_floor", Some(trap), plan, 0, 0).load().unwrap();
        let mut w = begin(&save);
        assert_eq!(w.cancel_site(WALL).unwrap().placed, 2, "{trap}");
        assert_eq!(w.player(), Point { x: 65, y: 65 });
        if trap != "tr_glow" {
            assert_eq!(w.elapsed_moves(), 0, "{trap}");
        }
        reload(&save, &w);
    }
}

/// Only an attempt on a site that is gone can have misfired. The marker and
/// the pit of an untouched site accept no such feedback.
#[test]
fn a_misfire_on_a_live_site_is_refused() {
    let save = imported();
    let mut w = begin(&save);
    w.resume_site(WALL, &skills(2), 100).unwrap();
    for (at, id) in [(WALL, "tr_unfinished_construction"), (PIT, "tr_pit")] {
        let mut forged = saved(&w);
        forged["traps"]["last"] = json!({
            "position": at, "id": id, "outcome": "misfire",
            "monster": null, "recovered": 0
        });
        let forged = serde_json::from_value(forged).unwrap();
        let found = begin(&save)
            .restore_snapshot(&forged, |_| unreachable!())
            .unwrap_err();
        assert!(format!("{found:#}").contains("trap feedback"), "{found:#}");
    }
}

/// The work of all sites was done in the same elapsed time. Two rows that
/// each fit into it, but not together, are a changed save.
#[test]
fn the_work_of_all_sites_fits_into_the_elapsed_time() {
    let save = imported();
    let mut w = begin(&save);
    w.resume_site(WALL, &skills(2), 60_000).unwrap();
    let mut forged = saved(&w);
    forged["settlement"]["zones"]["valley"]["works"]["7984"] = json!({"left": 250_000});
    let forged = serde_json::from_value(forged).unwrap();
    let found = begin(&save)
        .restore_snapshot(&forged, |_| unreachable!())
        .unwrap_err();
    assert!(
        format!("{found:#}").contains("construction progress"),
        "{found:#}"
    );
}

/// What: `build_blueprint` finishes a live BN unfinished construction with no
/// blueprint zone, and importing `ACT_MULTIPLE_CONSTRUCTION` binds straight
/// into `build_blueprint` without advancing the clock; an older release
/// ignores it. Why: `ui-multi-work-build` unfinished sites and BN
/// `ACT_MULTIPLE_*` import. How: reuse the `sites()` fixture with and without
/// `ACT_MULTIPLE_CONSTRUCTION` in `player.activity`.
#[test]
fn blueprint_chore_finishes_unfinished_site_and_imports_multi_activity() {
    let files = sites(None);
    edit_native(&files, "test.sav", |s| {
        s["player"]["skills"] = json!({"fabrication": {"level": 2}});
        s["player"]["activity"] = json!({
            "type": "ACT_MULTIPLE_CONSTRUCTION",
            "actor": null,
            "index": 0,
            "str_values": []
        });
    });
    let save = files.load().unwrap();
    let w = begin(&save);
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(
        w.current_work().map(|job| job.job.as_str()),
        Some("build_blueprint")
    );
    let mut world = w;
    let first = world.continue_work(10_000).unwrap();
    assert_eq!(first.end, crt_core::work::WorkEnd::Spent);
    let mut reloaded = begin(&save);
    reloaded
        .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let done = reloaded.continue_work(u32::MAX).unwrap();
    assert_eq!(done.end, crt_core::work::WorkEnd::Finished);
    assert!(reloaded.build_site_gone(WALL));
    assert_eq!(reloaded.map().at(WALL).unwrap().terrain.id, "t_wall_half");

    // Earlier release does not bind `ACT_MULTIPLE_CONSTRUCTION`.
    let old_files = native_column();
    edit_native(&old_files, "test.sav", |s| {
        s["player"]["skills"] = json!({"fabrication": {"level": 2}});
        s["player"]["activity"] = json!({
            "type": "ACT_MULTIPLE_CONSTRUCTION",
            "actor": null,
            "index": 0,
            "str_values": []
        });
    });
    let mut old_raw = serde_json::to_value(old_files.load().unwrap()).unwrap();
    let with_multi = old_raw.clone();
    old_raw.as_object_mut().unwrap().remove("multi_task");
    rewind(&mut old_raw, "0.209.0");
    let old_save: BnSave = serde_json::from_value(old_raw).unwrap();
    let mut old = old_save.build_nearby(data()).unwrap();
    old.enable_wave(Wave::of_release("0.209.0").unwrap())
        .unwrap();
    old.import_bn_save(&old_save).unwrap();
    old.enable_vehicles(data().vehicle_catalog().unwrap(), old_save.calendar())
        .unwrap();
    old.enable_lifecycle(42).unwrap();
    old_save.populate_nearby(&mut old).unwrap();
    assert!(old.current_work().is_none());

    // Retaining `multi_task` on an earlier release must be rejected by validate().
    let mut forged = with_multi;
    rewind(&mut forged, "0.209.0");
    let forged_save: BnSave = serde_json::from_value(forged).unwrap();
    assert!(forged_save.validate().is_err());
}
