//! Broken cover, what it leaves behind, and its place in a save beside the
//! terrain spells of Magical Nights.
use super::bursts::{at, Arena, CENTER};
use super::*;
use crate::{Calendar, Survivor};

fn state(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn amount(w: &World, id: &str, p: Point) -> u32 {
    objects(w, id)
        .iter()
        .filter(|it| it.position == Some(p))
        .map(|it| u32::from(it.count))
        .sum()
}

/// A blast breaks every solid tile whose minimum bash strength its pressure
/// reaches, and leaves the debris of that tile. The dice come from the
/// blast, so the survivor's own bashing rolls must not move. A locker needs
/// 12 and holds against the raptor's 10.
#[test]
fn broken_furniture_leaves_its_debris() {
    let shelf = at(1, 0);
    for (source, furniture, breaks) in [
        ("mon_hazmatbot", "f_bookcase", true),
        ("mon_spawn_raptor_unstable", "f_bookcase", true),
        ("mon_hazmatbot", "f_locker", true),
        ("mon_spawn_raptor_unstable", "f_locker", false),
    ] {
        let setup = || {
            Arena {
                tiles: &[(shelf, "t_dirt", Some(furniture))],
                ..Arena::default()
            }
            .with(&[(source, CENTER)])
        };
        let mut w = setup();
        let rolls = state(&w)["settlement"]["rolls"].clone();
        assert!(w.kill_monster(0));
        assert_eq!(w.map().at(shelf).unwrap().furniture.is_none(), breaks);
        assert_eq!(state(&w)["settlement"]["rolls"], rolls);
        let bash = checkout()
            .furniture(furniture)
            .and_then(|f| f.site.bash.as_ref())
            .unwrap();
        for d in &bash.debris {
            let n = amount(&w, &d.item, shelf);
            let range = if breaks {
                u32::from(d.min)..=u32::from(d.max)
            } else {
                0..=0
            };
            assert!(range.contains(&n), "{source} {furniture} {}: {n}", d.item);
        }
        if breaks {
            assert!(w.items_at(shelf).len() > 1);
        }
        resume(setup(), &w);
        let mut again = setup();
        assert!(again.kill_monster(0));
        assert_eq!(state(&again), state(&w));
    }
}

/// Without settlement rules no permanent edit can be saved, so a blast has
/// to leave the cover alone and still work.
#[test]
fn a_world_without_permanent_edits_keeps_its_cover() {
    let setup = || {
        let mut w = yard(checkout(), "mon_uafv_xm246e1", true);
        w.enable_death_spawns().unwrap();
        w.enable_death_blasts().unwrap();
        let shelf = Cell {
            terrain: checkout().terrain("t_dirt").unwrap(),
            furniture: checkout().furniture("f_bookcase"),
        };
        w.map.rebuild_tile(Point { x: 4, y: 2 }, shelf);
        w
    };
    let mut w = setup();
    assert!(w.kill_monster(0));
    let shelf = w.map().at(Point { x: 4, y: 2 }).unwrap();
    assert_eq!(shelf.furniture.unwrap().id, "f_bookcase");
    resume(setup(), &w);
}

fn magic() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut data = Catalog::load(&root.join("json")).unwrap();
        let mods = root.join("mods/MagicalNights");
        data.load_spells(&mods.join("Spells")).unwrap();
        data.enable_arcana(&mods).unwrap();
        data
    })
}

/// The bookcase the caster stands beside, on a wooden floor.
const SHELF: Point = Point { x: 3, y: 2 };

/// A library with a searchlight on the far side of the shelf. The light
/// cannot move while the survivor casts.
fn library(blasts: bool) -> World<'static> {
    let data = magic();
    let floor = Cell {
        terrain: data.terrain("t_floor").unwrap(),
        furniture: None,
    };
    let mut cells = vec![floor; 45];
    cells[2 * 9 + 3].furniture = data.furniture("f_bookcase");
    let mut w = World::new(Map::from_cells(data, 9, 5, cells), Point { x: 2, y: 2 }).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_settlement(Calendar::new(0, 12, 30).unwrap())
        .unwrap();
    w.enable_lifecycle(5).unwrap();
    w.enable_death_effects().unwrap();
    w.enable_death_spawns().unwrap();
    if blasts {
        w.enable_death_blasts().unwrap();
    }
    w.enable_magic(20, &[("move_earth", 20)]).unwrap();
    w.spawn_monster(Point { x: 4, y: 2 }, "mon_turret_searchlight")
        .unwrap();
    w
}

fn tile(w: &World) -> (String, Option<String>) {
    let cell = w.map().at(SHELF).unwrap();
    (
        cell.terrain.id.clone(),
        cell.furniture.map(|f| f.id.clone()),
    )
}

fn cast(w: &mut World) {
    assert!(w.cast_spell("move_earth", SHELF).unwrap().success);
}

/// Spells that still have to be replayed on the shelf's own square.
fn spells(state: &Value) -> usize {
    state["magic"]["terrain"]["valley"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["tile"] == json!(SHELF))
        .count()
}

/// Break the shelf by hand. The strength roll can fail a few times.
fn smash(w: &mut World) {
    let done = (0..200).any(|_| w.bash_at(SHELF).unwrap());
    assert!(done);
}

/// Move Earth turns the floor under a bookcase to sand, and then a blast or
/// the survivor breaks the bookcase. A load replays edits before spells, so
/// the edit must start from the floor that will be generated and absorb the
/// spell. Saves made between and after further spells and edits must load.
#[test]
fn an_edit_after_a_terrain_spell_can_be_saved_and_loaded() {
    let sand = |furniture: Option<&str>| ("t_sand".to_owned(), furniture.map(str::to_owned));
    for blast in [true, false] {
        let mut w = library(blast);
        cast(&mut w);
        assert_eq!(tile(&w), sand(Some("f_bookcase")));
        assert_eq!(spells(&state(&w)), 1);
        let mut w = resume(library(blast), &w);
        if blast {
            assert!(w.kill_monster(0));
        } else {
            smash(&mut w);
        }
        assert_eq!(tile(&w), sand(None));
        let saved = state(&w);
        assert_eq!(spells(&saved), 0);
        let edits = saved["settlement"]["zones"]["valley"]["changes"]
            .as_object()
            .unwrap();
        assert_eq!(edits.len(), 1);
        assert_eq!(
            edits.values().next().unwrap()["original"],
            json!({"terrain":"t_floor","furniture":"f_bookcase"})
        );
        let mut w = resume(library(blast), &w);
        assert_eq!(tile(&w), sand(None));

        // The next spell changes the edited tile and is replayed after it.
        cast(&mut w);
        assert_eq!(tile(&w).0, "t_pit_shallow");
        assert_eq!(spells(&state(&w)), 1);
        let mut w = resume(library(blast), &w);
        assert_eq!(tile(&w).0, "t_pit_shallow");
        let mut cell = w.map().at(SHELF).unwrap();
        cell.terrain = magic().terrain("t_dirt").unwrap();
        w.edit_site(SHELF, cell);
        assert_eq!(spells(&state(&w)), 0);
        resume(library(blast), &w);

        // Putting the first tile back leaves neither an edit nor a spell.
        w.edit_site(SHELF, library(blast).map().at(SHELF).unwrap());
        let saved = state(&w);
        assert_eq!(spells(&saved), 0);
        assert_eq!(saved["settlement"]["zones"]["valley"]["changes"], json!({}));
        resume(library(blast), &w);
    }
}

/// Up to v0.205 the same smashed bookcase saved sand as the original tile
/// and kept the spell, and the campaign could not be loaded again. Rebuild
/// that save, load it and expect the same world as a correct one. A tile
/// that no spell explains must still be refused.
#[test]
fn a_campaign_broken_by_the_old_edit_order_loads_again() {
    let mut w = library(false);
    cast(&mut w);
    let spell = state(&w)["magic"]["terrain"].clone();
    smash(&mut w);
    let repaired = state(&w);
    let mut old = repaired.clone();
    old["magic"]["terrain"] = spell;
    let edit = old["settlement"]["zones"]["valley"]["changes"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap();
    edit["original"]["terrain"] = json!("t_sand");
    let load = |state: &Value| {
        let mut w = library(false);
        w.restore_snapshot(
            &serde_json::from_value(state.clone()).unwrap(),
            |_| unreachable!(),
        )
        .map(|()| w)
    };
    assert_eq!(state(&load(&old).unwrap()), repaired);
    let edits = &mut old["settlement"]["zones"]["valley"]["changes"];
    let edit = edits.as_object_mut().unwrap().values_mut().next().unwrap();
    edit["original"]["terrain"] = json!("t_dirt");
    let err = load(&old).unwrap_err();
    assert_eq!(err.root_cause().to_string(), "original site changed");
}

/// The survivor breaks the bookcase first and casts afterwards. Such saves
/// always loaded. Their edit and their spell must both stay in the save.
#[test]
fn a_terrain_spell_after_an_edit_keeps_both_records() {
    let mut w = library(false);
    smash(&mut w);
    cast(&mut w);
    assert_eq!(tile(&w), ("t_sand".to_owned(), None));
    let saved = state(&w);
    assert_eq!(spells(&saved), 1);
    let edits = &saved["settlement"]["zones"]["valley"]["changes"];
    let edit = edits.as_object().unwrap().values().next().unwrap();
    assert_eq!(edit["current"]["terrain"], "t_floor");
    resume(library(false), &w);
}
