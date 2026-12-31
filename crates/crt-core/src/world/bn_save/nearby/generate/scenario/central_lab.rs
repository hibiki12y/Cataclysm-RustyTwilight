//! The Central Lab as a new game draws it, from the gate to the portal.
use super::{section, Abs};
use crate::{
    catalog::checkout::checkout,
    mapgen::{late_section, LabRules, Neighbors},
    overmap::{geography::ScenarioMap, Vertical},
    Cell, GeneratedMap, Point,
};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const PORTAL: &str = "t_dimensional_portal";
/// Doors that a lockpick or a Halligan bar opens. A crowbar is too weak.
const PICKED: [&str; 2] = ["t_door_metal_interior_locked", "t_door_metal_pickable"];
/// A door that only the reader beside it opens.
const READER_DOOR: &str = "t_door_metal_locked";

fn around(plan: &ScenarioMap, [x, y, z]: Abs) -> Neighbors {
    let mut around = Neighbors::default();
    for (side, [dx, dy, dz]) in [
        ("north", [0, -1, 0]),
        ("east", [1, 0, 0]),
        ("south", [0, 1, 0]),
        ("west", [-1, 0, 0]),
        ("north_east", [1, -1, 0]),
        ("south_east", [1, 1, 0]),
        ("south_west", [-1, 1, 0]),
        ("north_west", [-1, -1, 0]),
        ("above", [0, 0, 1]),
        ("below", [0, 0, -1]),
    ] {
        around.set(side, plan.label([x + dx, y + dy, z + dz]).unwrap_or(""));
    }
    around
}

type Tile = (String, GeneratedMap<'static>, bool);

/// Every section of the lab, from the roofs to the basement 10.
fn lab(seed: u64, labs: LabRules) -> Result<BTreeMap<Abs, Tile>> {
    let (data, maps) = checkout();
    let characters = data.character_catalog()?;
    let location = characters.start_location("sloc_shelter").context("start")?;
    let mut plan = ScenarioMap::find(data, seed, location, false, true)?;
    plan.labs = labs;
    plan.cover(data, [90, -90, 0], 60)?;
    let mut tiles = BTreeMap::new();
    for z in -10..=1 {
        for y in -180..0 {
            for x in 0..180 {
                let at = [x, y, z];
                let Some(id) = plan.label(at).filter(|id| id.starts_with("central_lab")) else {
                    continue;
                };
                let id = id.to_owned();
                let (tile, bare) = section(data, maps, &plan, at, &around(&plan, at))?;
                tiles.insert(at, (id, tile, bare.is_some()));
            }
        }
    }
    Ok(tiles)
}

struct Walk<'a> {
    tiles: &'a BTreeMap<Abs, Tile>,
    seen: BTreeSet<Abs>,
    /// The doors that a reader has opened.
    opened: BTreeSet<Abs>,
    queue: VecDeque<Abs>,
}

fn section_of([x, y, z]: Abs) -> Abs {
    [x.div_euclid(24), y.div_euclid(24), z]
}

fn near([x, y, z]: Abs, reach: i32) -> impl Iterator<Item = Abs> {
    (-reach..=reach).flat_map(move |dy| (-reach..=reach).map(move |dx| [x + dx, y + dy, z]))
}

impl Walk<'_> {
    fn cell(&self, at: Abs) -> Option<Cell<'static>> {
        let (_, tile, _) = self.tiles.get(&section_of(at))?;
        let inside = |n: i32| n.rem_euclid(24) as u16;
        tile.map.at(Point {
            x: inside(at[0]),
            y: inside(at[1]),
        })
    }

    fn passable(&self, at: Abs, cell: Cell<'static>) -> bool {
        let map = &self.tiles[&section_of(at)].1.map;
        let door = map.door_transition(cell, true);
        // A flooded room is no way on foot.
        cell.move_cost().is_some() && cell.terrain.id != "t_water_dp"
            || door.is_some_and(|open| open.move_cost().is_some())
            || PICKED.contains(&cell.terrain.id.as_str())
            || self.opened.contains(&at)
    }

    fn enter(&mut self, at: Abs) {
        let Some(cell) = self.cell(at).filter(|_| !self.seen.contains(&at)) else {
            return;
        };
        if self.passable(at, cell) {
            self.seen.insert(at);
            self.queue.push_back(at);
        } else if matches!(
            cell.terrain.id.as_str(),
            "t_card_science" | "t_card_military"
        ) {
            // BN `iexamine::cardreader` opens the doors within three squares.
            for door in near(at, 3) {
                let locked = self.cell(door).is_some_and(|c| c.terrain.id == READER_DOOR);
                if locked
                    && self.opened.insert(door)
                    && near(door, 1).any(|p| self.seen.contains(&p))
                {
                    self.enter(door);
                }
            }
        }
    }

    /// Stairs lead to the matching ones of the same section.
    fn climb(&mut self, at: Abs, cell: Cell<'static>) {
        for (way, back, step) in [
            (Vertical::Down, Vertical::Up, -1),
            (Vertical::Up, Vertical::Down, 1),
        ] {
            if way.available(cell) {
                let [x, y, _] = section_of(at);
                for (dy, dx) in (0..24).flat_map(|dy| (0..24).map(move |dx| (dy, dx))) {
                    let to = [x * 24 + dx, y * 24 + dy, at[2] + step];
                    if self.cell(to).is_some_and(|c| back.available(c)) {
                        self.enter(to);
                    }
                }
            }
        }
    }

    fn go(&mut self) {
        while let Some(at) = self.queue.pop_front() {
            for next in near(at, 1) {
                self.enter(next);
            }
            self.climb(at, self.cell(at).expect("a square in the lab"));
        }
    }
}

/// What: a new game draws every section of the Central Lab, and an older one
/// still leaves the late sections bare. Why: the middle of each basement was
/// bare earth, and games of 0.211.0 keep the maps they began with. How: draw
/// the whole lab under both rules and list the sections without a map.
#[test]
fn a_new_game_draws_the_whole_central_lab() -> Result<()> {
    let bare = |tiles: BTreeMap<Abs, Tile>| -> BTreeSet<String> {
        let bare = tiles.into_values().filter(|(_, _, bare)| *bare);
        bare.map(|(id, ..)| id).collect()
    };
    assert_eq!(bare(lab(42, LabRules::Beside)?), BTreeSet::new());
    let sides = ["_north", "_east", "_south", "_west"];
    let base = |id: String| {
        let side = sides.iter().find_map(|side| id.strip_suffix(side));
        side.unwrap_or(&id).to_owned()
    };
    let old: BTreeSet<_> = bare(lab(42, LabRules::Plain)?)
        .into_iter()
        .map(base)
        .collect();
    assert_eq!(old.len(), 6, "{old:?}");
    assert!(old.iter().all(|id| late_section(id)), "{old:?}");
    Ok(())
}

/// What: a survivor can walk from the parking lots to the portal in basement
/// 10. Why: the game cannot be won if one floor has no way on. How: flood the
/// lab of three seeds on foot. A lockpick or a Halligan bar opens inner doors, and a
/// locked one opens only from a card reader that the walk has reached.
#[test]
fn the_portal_can_be_reached_on_foot() -> Result<()> {
    for seed in [42, 104, 161] {
        let tiles = lab(seed, LabRules::Beside)?;
        let mut walk = Walk {
            tiles: &tiles,
            seen: BTreeSet::new(),
            opened: BTreeSet::new(),
            queue: VecDeque::new(),
        };
        let lots = tiles.iter().filter(|(_, (id, ..))| id.contains("parking"));
        for &[x, y, z] in lots.map(|(at, _)| at).filter(|at| at[2] == 0) {
            for (dy, dx) in (0..24).flat_map(|dy| (0..24).map(move |dx| (dy, dx))) {
                walk.enter([x * 24 + dx, y * 24 + dy, z]);
            }
        }
        walk.go();
        for z in -10..=0 {
            assert!(
                walk.seen.iter().any(|at| at[2] == z),
                "seed {seed}: no way to {z}"
            );
        }
        let beside =
            walk.seen.iter().filter(|at| at[2] == -10).any(|&at| {
                near(at, 1).any(|p| walk.cell(p).is_some_and(|c| c.terrain.id == PORTAL))
            });
        assert!(beside, "seed {seed}: the portal is walled off");
    }
    Ok(())
}
