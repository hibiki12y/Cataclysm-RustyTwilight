//! Breaking the walls of the real BN data, and who is under or above them.
use std::{path::Path, sync::OnceLock};

use super::*;
use crate::{
    character::{CorpseState, NativeItemState, StartingItem},
    map::NativeFloor,
    world::combat::{AttackReport, Combatant},
    Calendar, Catalog, Direction, Map, Survivor, Wave,
};

const TARGET: Point = Point { x: 2, y: 1 };

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn yard(target: &str, wave: Wave) -> World<'static> {
    let data = checkout();
    let tile = |id: &str| Cell {
        terrain: data.terrain(id).unwrap(),
        furniture: None,
    };
    let mut cells = vec![tile("t_dirt"); 12 * 12];
    cells[12 + 2] = tile(target);
    let map = Map::from_cells(data, 12, 12, cells);
    let mut w = World::new(map, Point { x: 5, y: 5 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w
}

fn found(w: &World<'_>) -> String {
    w.map.at(TARGET).unwrap().terrain.id.clone()
}

/// Every wall of BN whose result is `t_null` leaves ground under a body
/// as well as under a blast, and both ways end on the same tile. Before
/// wave 2 only the blast could do it, and it still can.
#[test]
fn walls_without_a_result_leave_ground_for_every_caller() {
    let old = Wave::of_release("0.208.0").unwrap();
    let mut walls = 0;
    for terrain in checkout().terrains() {
        let Some(bash) = &terrain.site.bash else {
            continue;
        };
        let wall = terrain.flags.contains("WALL") && terrain.cost == 0;
        if !wall || bash.terrain.as_deref() != Some("t_null") {
            continue;
        }
        walls += 1;
        for wave in [old, Wave::CURRENT] {
            let mut hit = yard(&terrain.id, wave);
            let result = hit.bash_with_force(TARGET, u16::MAX);
            assert_eq!(result.is_ok(), wave == Wave::CURRENT, "{}", terrain.id);
            let mut blast = yard(&terrain.id, wave);
            blast.breach_cover(TARGET, u16::MAX, &mut Random(7));
            assert_eq!(found(&blast), "t_rock_floor_no_roof", "{}", terrain.id);
            if wave == Wave::CURRENT {
                assert_eq!(found(&hit), found(&blast));
            }
        }
    }
    assert!(walls > 20, "{walls}");
}

/// The ground left by a wall depends on the floor below: nothing under
/// the deepest one, the roof the lower tile brings along, or dirt.
#[test]
fn a_broken_wall_shows_the_roof_of_the_floor_below() {
    for (z, below, expected) in [
        (-10, None, "t_rock_floor"),
        (-9, None, "t_rock_floor"),
        (-9, Some("t_dirt"), "t_rock_floor"),
        (-8, None, "t_rock_floor_no_roof"),
        (0, None, "t_rock_floor_no_roof"),
        (3, None, "t_flat_roof"),
        (1, Some("t_wall"), "t_flat_roof"),
        (1, Some("t_dirt"), "t_dirt"),
        (-3, Some("t_dirt"), "t_rock_floor_no_roof"),
    ] {
        let mut w = yard("t_brick_wall", Wave::CURRENT);
        let origin = [0, 0, z];
        w.map.native = Some(Arc::new(native(origin)));
        w.map.set_elevation(z as i8);
        if let Some(id) = below {
            let mut lower = yard(id, Wave::CURRENT).map;
            lower.native = Some(Arc::new(native([0, 0, z - 1])));
            lower.set_elevation(z as i8 - 1);
            let home = World::new(lower, Point { x: 5, y: 5 }).unwrap();
            w.enter_zone("cellar", Some(home)).unwrap();
            w.enter_zone("valley", None).unwrap();
        }
        assert!(w.bash_with_force(TARGET, u16::MAX).unwrap());
        assert_eq!(found(&w), expected, "{z} {below:?}");
    }
}

fn native(origin: [i32; 3]) -> NativeFloor {
    NativeFloor {
        bare: Default::default(),
        origin,
        saved: 1,
        connections: [0; 6],
        offsets: Default::default(),
        sky: [((0, 0), [0; 12])].into(),
        sites: Default::default(),
    }
}

fn build(w: &mut World<'_>, p: Point, id: &str) {
    let recipes = crate::crafting::RecipeCatalog::default();
    let skills = [("fabrication".to_owned(), 10)].into();
    assert!(w.construct(p, id, &skills, &recipes).unwrap().completed);
}

fn give(w: &mut World<'_>, item: &str, count: usize) {
    for _ in 0..count {
        let kind = checkout().item_kind(item).unwrap();
        w.give_starting_item(kind).unwrap();
    }
}

/// An imported map remembers which squares had a ceiling. Breaking a
/// support opens its square, and loading the change opens it again. A new
/// wall closes it, and one in the yard shuts out the sky there too. Setting
/// the glass into a window frame leaves the ceiling alone.
#[test]
fn an_imported_ceiling_opens_with_its_support() {
    const YARD: Point = Point { x: 1, y: 2 };
    const FRAME: Point = Point { x: 3, y: 1 };
    let mut w = yard("t_brick_wall", Wave::CURRENT);
    let frame = Cell {
        terrain: checkout().terrain("t_window_empty").unwrap(),
        furniture: None,
    };
    w.map.rebuild_tile(FRAME, frame);
    let mut floor = native([0, 0, 0]);
    floor.sky.get_mut(&(0, 0)).unwrap()[2] = 1 << 1;
    w.map.native = Some(Arc::new(floor));
    w.player = Point { x: 2, y: 2 };
    give(&mut w, "alien_pod_resin", 4);
    give(&mut w, "glass_sheet", 1);
    let base = w.map.clone();
    let check = |w: &mut World<'static>, open: [bool; 3]| {
        let mut fresh = base.clone();
        w.restore_site("valley", &mut fresh, 0).unwrap();
        for map in [&w.map, &fresh] {
            assert_eq!([TARGET, YARD, FRAME].map(|p| map.admits_daylight(p)), open);
        }
    };
    check(&mut w, [false, true, false]);
    build(&mut w, FRAME, "constr_window_no_curtains");
    check(&mut w, [false, true, false]);
    w.breach_cover(TARGET, u16::MAX, &mut Random(7));
    check(&mut w, [true, true, false]);
    w.edit_site(TARGET, w.map.at(FRAME).unwrap());
    check(&mut w, [true, true, false]);
    w.edit_site(TARGET, w.map.at(Point { x: 5, y: 5 }).unwrap());
    // A site has to be clear before the work.
    w.drop_ground(("valley", TARGET), ("valley", Point { x: 8, y: 8 }));
    build(&mut w, TARGET, "constr_wall_resin");
    build(&mut w, YARD, "constr_wall_resin");
    check(&mut w, [false, false, false]);
    w.breach_cover(YARD, u16::MAX, &mut Random(7));
    check(&mut w, [false, true, false]);
}

/// A room whose floors fall with their wall. `rolls` are the dice of the
/// survivor's blows.
fn room(rolls: u64) -> World<'static> {
    let data = checkout();
    let mut w = yard("t_brick_wall", Wave::CURRENT);
    let floor = Cell {
        terrain: data.terrain("t_floor").unwrap(),
        furniture: None,
    };
    w.map.rebuild_tile(BESIDE, floor);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_community(data.community_catalog().unwrap())
        .unwrap();
    w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w.settlement.as_mut().unwrap().rolls = Random(rolls.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    w
}

/// The floor beside the wall.
const BESIDE: Point = Point { x: 3, y: 1 };

fn saved(w: &World<'_>) -> serde_json::Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn reload(w: &World<'_>, mut fresh: World<'static>) {
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&fresh), saved(w));
}

/// A resident under a falling floor loses up to 40 points. Nobody is hurt
/// where the floor holds, and a save keeps the wound.
#[test]
fn a_falling_floor_hurts_a_resident() {
    let mut hurt = 0;
    for rolls in 1..=300 {
        let mut w = room(rolls);
        let id = w.spawn_npc("science_rep", BESIDE).unwrap();
        let whole = w.npc(id).unwrap().hp;
        assert!(w.bash_with_force(TARGET, u16::MAX).unwrap());
        let lost = whole - w.npc(id).unwrap().hp;
        if w.map.at(BESIDE).unwrap().furniture.is_none() {
            assert_eq!(lost, 0);
            continue;
        }
        assert!(lost <= 40, "{lost}");
        hurt += u32::from(lost > 0);
        if lost > 0 {
            reload(&w, room(rolls));
        }
    }
    assert!(hurt > 0);
}

/// A blow of the survivor spends its time after the roof has come down. The
/// news of the collapse and the lost health must still be there afterwards,
/// after a load, and also when the blow kills and no time passes. Stand
/// under the floor beside a wall and strike it with many dice.
#[test]
fn a_falling_floor_is_news_of_the_blow() {
    let strong = |rolls| {
        let mut w = room(rolls);
        w.survivor.as_mut().unwrap().strength = 100;
        w
    };
    let struck = |rolls, hp: Option<u16>| {
        let mut w = strong(rolls);
        w.player = BESIDE;
        if let Some(hp) = hp {
            w.hp = hp;
        }
        // Harm of an earlier action is no news of this one.
        w.damage_taken = 7;
        let whole = w.hp;
        let broke = w.bash_at(TARGET).unwrap();
        (w, whole, broke)
    };
    let (mut hurt, mut killed) = (0, 0);
    for rolls in 1..=300 {
        let (w, whole, broke) = struck(rolls, None);
        if !broke {
            continue;
        }
        let buried = w.map.at(BESIDE).unwrap().furniture.is_some();
        assert_eq!(w.last_collapse().is_some_and(|c| c.buried), buried);
        assert_eq!(w.damage_taken(), whole - w.hp);
        assert!(w.elapsed_moves() > 0);
        if w.damage_taken() == 0 {
            continue;
        }
        hurt += 1;
        reload(&w, strong(rolls));
        let (dead, ..) = struck(rolls, Some(1));
        if dead.hp == 0 {
            assert_eq!(dead.elapsed_moves(), 0);
            assert_eq!(dead.damage_taken(), 1);
            assert!(dead.last_collapse().is_some_and(|c| c.buried));
            killed += 1;
        }
    }
    assert!(hurt > 0 && killed > 0, "{hurt} {killed}");
}

/// The part of a vehicle that stands under a falling floor takes the damage,
/// and the others stay as they were.
#[test]
fn a_falling_floor_dents_the_vehicle_below() {
    let mut dented = 0;
    for rolls in 1..=300 {
        let mut w = room(rolls);
        let id = w
            .spawn_vehicle("shopping_cart", BESIDE, Direction::East, 0)
            .unwrap();
        let before = w.vehicle(id).unwrap().clone();
        assert!(w.bash_with_force(TARGET, u16::MAX).unwrap());
        let after = w.vehicle(id).unwrap();
        let fell = w.map.at(BESIDE).unwrap().furniture.is_some();
        for (old, new) in before.parts.iter().zip(&after.parts) {
            let below = before.position(old.offset) == Some(BESIDE);
            assert!(new.hp <= old.hp && (fell && below || new.hp == old.hp));
        }
        let dent = before.parts != after.parts;
        assert_eq!(dent, fell);
        // The news of the blow names the hit on the vehicle.
        assert_eq!(w.last_collapse().is_some_and(|c| c.vehicle), fell);
        dented += u32::from(dent);
        if dent {
            reload(&w, room(rolls));
        }
    }
    assert!(dented > 0);
}

/// The nymphs of a pregnant cockroach are counted from its body, so a load has
/// to find that body where it died. Its floor stays until the body is gone.
#[test]
fn the_body_of_a_parent_keeps_its_floor() {
    let floor = |target: &str, z: i32| {
        let mut w = yard(target, Wave::CURRENT);
        w.map.native = Some(Arc::new(native([0, 0, z])));
        w.map.set_elevation(z as i8);
        w
    };
    for (kind, falls) in [
        ("mon_pregnant_giant_cockroach", false),
        ("mon_zombie", true),
    ] {
        let mut w = floor("t_brick_wall", 0);
        w.set_survivor(Survivor::new(checkout())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_lifecycle(5).unwrap();
        w.enable_death_effects().unwrap();
        w.enable_death_spawns().unwrap();
        let mut above = World::new(floor("t_flat_roof", 1).map, Point { x: 5, y: 5 }).unwrap();
        above.spawn_monster(TARGET, kind).unwrap();
        w.enter_zone("above", Some(above)).unwrap();
        assert!(w.kill_monster(0));
        while let Some(last) = w.monsters().len().checked_sub(1) {
            assert!(w.kill_monster(last));
        }
        assert!(w.corpses().any(|c| c.position == TARGET));
        w.enter_zone("valley", None).unwrap();
        assert!(w.bash_with_force(TARGET, u16::MAX).unwrap());
        assert_eq!(w.corpses().any(|c| c.position == TARGET), falls, "{kind}");
        let tile = w.zone_map("above").unwrap().at(TARGET).unwrap();
        assert_eq!(tile.terrain.id == "t_open_air", falls, "{kind}");
    }
}

/// A BN save can leave a body on a floor above the survivor. Its record stays
/// on that map, so the floor under it must not open: the body would hang in
/// the air. The tile opens in the same scene without the body.
#[test]
fn a_body_from_a_bn_save_keeps_its_floor() {
    let floor = |target: &str, z: i32| {
        let mut w = yard(target, Wave::CURRENT);
        w.map.native = Some(Arc::new(native([0, 0, z])));
        w.map.set_elevation(z as i8);
        w
    };
    for body in [true, false] {
        let mut above = floor("t_flat_roof", 1);
        above.set_survivor(Survivor::new(checkout())).unwrap();
        above.enable_injuries().unwrap();
        above.enable_combat().unwrap();
        above.enable_monster_tactics().unwrap();
        above.enable_advanced_tactics().unwrap();
        if body {
            let state = NativeItemState {
                corpse: Some(CorpseState {
                    monster: "mon_zombie".into(),
                    age: 3600,
                    ..Default::default()
                }),
                ..Default::default()
            };
            let item = StartingItem {
                id: "corpse".into(),
                count: 1,
                native: Some(state),
                ..Default::default()
            };
            above.place_bn_stack(TARGET, &[item]).unwrap();
        }
        above.enable_lifecycle(5).unwrap();
        assert_eq!(above.corpses().any(|c| c.position == TARGET), body);
        let below = World::new(floor("t_brick_wall", 0).map, Point { x: 5, y: 5 }).unwrap();
        above.enter_zone("below", Some(below)).unwrap();
        assert!(above.bash_with_force(TARGET, u16::MAX).unwrap());
        let tile = above.zone_map("valley").unwrap().at(TARGET).unwrap();
        assert_eq!(tile.terrain.id == "t_open_air", !body);
    }
}

/// A creature can be struck by debris and then fall through the floor that
/// opens under it in the same collapse. It moves to the other map under a new
/// number, and both wounds must still reach it. Crush a zombie on the upper
/// floor, open that floor and compare the lost health with the two wounds.
#[test]
fn a_crushed_creature_keeps_the_wound_when_it_falls() {
    let floor = |z: i32| {
        let mut w = yard("t_floor", Wave::CURRENT);
        w.map.native = Some(Arc::new(native([0, 0, z])));
        w.map.set_elevation(z as i8);
        w
    };
    let mut crushed = 0;
    for seed in 1..=20 {
        let mut w = floor(0);
        w.set_survivor(Survivor::new(checkout())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_lifecycle(5).unwrap();
        let mut above = World::new(floor(1).map, Point { x: 5, y: 5 }).unwrap();
        above.spawn_monster(TARGET, "mon_zombie_hulk").unwrap();
        w.enter_zone("above", Some(above)).unwrap();
        w.enter_zone("valley", None).unwrap();
        let whole = w.actors("above")[0].hp;
        let spot = |zone: &str| Spot {
            zone: zone.into(),
            at: TARGET,
        };
        let (mut rolls, mut hurts) = (Random(seed), Vec::new());
        w.crush(&spot("above"), &mut rolls, &mut hurts);
        let debris: u16 = hurts.iter().map(|h| h.damage).sum();
        w.open_above(&spot("valley"), &mut rolls, &mut hurts);
        assert!(w.actors("above").is_empty());
        let total: u16 = hurts.iter().map(|h| h.damage).sum();
        w.deal(hurts);
        assert_eq!(whole - w.monsters()[0].hp, total);
        crushed += u32::from(debris > 0);
    }
    assert!(crushed > 0);
}

/// A thrown creature runs into a squirrel, breaks the wall behind it and is
/// buried by what the wall carried. The flight ends there, and the log must
/// still tell of the squirrel. Throw a hulk west with new dice until the
/// debris kills it once. That is rare: the floor beside the wall must fall.
#[test]
fn a_buried_flight_still_reports_its_collisions() {
    let squirrel = Combatant::Monster("mon_squirrel".into());
    let mut buried = 0;
    for rolls in 1..=2000 {
        let mut w = room(rolls);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.player = Point { x: 5, y: 1 };
        let start = Point { x: 4, y: 1 };
        w.spawn_monster(start, "mon_zombie_hulk").unwrap();
        w.spawn_monster(BESIDE, "mon_squirrel").unwrap();
        w.zombies[0].hp = 12;
        w.zombies[1].hp = 1;
        let report = AttackReport::new(
            Combatant::Monster("mon_mech_lifter".into()),
            Combatant::Monster("mon_zombie_hulk".into()),
            0,
            0,
        );
        w.hydraulic_strike(0, 400, report, Random(rolls));
        let Some(report) = w.combat_report() else {
            continue;
        };
        // A buried creature has no flight path to draw.
        let cut = report.attacks[0].trajectory.is_none();
        if cut && !w.monsters().iter().any(|m| m.kind.id() == "mon_squirrel") {
            assert!(
                report.attacks.iter().any(|a| a.defender == squirrel),
                "{rolls}: {:?}",
                report.attacks
            );
            buried += 1;
            break;
        }
    }
    assert!(buried > 0);
}

/// A plant of a BN import that sinks with its floor keeps its crop, as BN
/// keeps the seed. A lost record made every later checkpoint fail. Put a
/// planter under the floor beside the wall and break the wall.
#[test]
fn a_falling_floor_keeps_an_imported_plant() {
    use crate::world::settlement::{Before, Crop, CropStage};
    let planted = |rolls| {
        let data = checkout();
        let mut w = room(rolls);
        w.map.rebuild_tile(
            BESIDE,
            Cell {
                terrain: data.terrain("t_rock_floor").unwrap(),
                furniture: None,
            },
        );
        w.map.native = Some(Arc::new(native([0, 0, 1])));
        w.map.set_elevation(1);
        let mut lower = yard("t_dirt", Wave::CURRENT).map;
        lower.rebuild_tile(
            BESIDE,
            Cell {
                terrain: data.terrain("t_thconc_floor").unwrap(),
                furniture: data.furniture("f_planter_seed"),
            },
        );
        lower.native = Some(Arc::new(native([0, 0, 0])));
        let mut home = World::new(lower, Point { x: 5, y: 5 }).unwrap();
        home.enable_wave(Wave::CURRENT).unwrap();
        w.enter_zone("cellar", Some(home)).unwrap();
        w.enter_zone("valley", None).unwrap();
        let crop = Crop {
            taint: Default::default(),
            seed: "seed_zucchini".into(),
            planted_at: 0,
            stage: CropStage::Seed,
            before: Some(Before {
                age: 0,
                stage: CropStage::Seed,
                taint: Default::default(),
            }),
            fertilizer: None,
        };
        let i = index(&w.map, BESIDE);
        let site = w.settlement.as_mut().unwrap().zones.get_mut("cellar");
        let site = site.unwrap();
        site.crops.insert(i, crop);
        site.imported.insert(i);
        w
    };
    let roofed = |w: &World<'_>| {
        let below = w.zone_map("cellar").unwrap().at(BESIDE).unwrap();
        below.terrain.id != "t_thconc_floor"
    };
    let mut fell = 0;
    for rolls in 1..=300 {
        let mut w = planted(rolls);
        assert!(w.bash_with_force(TARGET, u16::MAX).unwrap());
        if !roofed(&w) {
            continue;
        }
        let below = w.zone_map("cellar").unwrap().at(BESIDE).unwrap();
        assert_eq!(below.furniture.unwrap().id, "f_planter_seed");
        let site = &w.settlement.as_ref().unwrap().zones["cellar"];
        assert_eq!(site.crops.len(), 1);
        // The check that a load runs on the lower floor.
        let mut fresh = planted(rolls).zone_map("cellar").unwrap().clone();
        let now = w.elapsed_moves;
        w.restore_site("cellar", &mut fresh, now).unwrap();
        fell += 1;
    }
    assert!(fell > 0);
}

/// What: smashing a furniture sign with a mapgen `Note::Sign` on a `0.209.0`
/// save does not populate `site.erased`, so restoring the site still succeeds.
/// Why: `settlement/save.rs` rejects non-empty `site.erased` before
/// `takedowns_open()`. How: attach a `Note::Sign` to `f_sign`, smash it, assert
/// `site.erased.is_empty()`, and call `restore_site`.
#[test]
fn smashing_a_mapgen_sign_before_takedowns_leaves_erased_empty() {
    let data = checkout();
    let old = Wave::of_release("0.209.0").unwrap();
    let make = || {
        let mut cells = vec![
            Cell {
                terrain: data.terrain("t_dirt").unwrap(),
                furniture: None,
            };
            12 * 12
        ];
        cells[12 + 2].furniture = data.furniture("f_sign");
        let mut map = Map::from_cells(data, 12, 12, cells);
        map.note_sign(TARGET, "Keep out");
        let mut w = World::new(map, Point { x: 5, y: 5 }).unwrap();
        w.enable_wave(old).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w
    };
    let mut w = make();
    for _ in 0..10 {
        if w.map.at(TARGET).unwrap().furniture.is_none() {
            break;
        }
        let _ = w.bash_with_force(TARGET, u16::MAX);
    }
    assert!(w.map.at(TARGET).unwrap().furniture.is_none());
    let zone = w.active_zone().to_owned();
    assert!(w.settlement.as_ref().unwrap().zones[&zone]
        .erased
        .is_empty());
    let mut fresh = make().map;
    let now = w.elapsed_moves;
    w.restore_site(&zone, &mut fresh, now).unwrap();
}
