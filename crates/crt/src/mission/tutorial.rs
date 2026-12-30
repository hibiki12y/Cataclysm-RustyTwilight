//! BN's tutorial game (`tutorial_game::init` and `mapgen_tutorial`): a small
//! two-floor house with the things that the lessons talk about.
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use crt_core::{
    gates, overmap::Vertical, Catalog, Map, MapLibrary, MapSpec, Point, Survivor, World,
};

use super::{Mission, PickupMode, Start};
use crate::controls::Session;

pub(crate) const SEED: u64 = 1;
/// The zone under the house.
pub(crate) const BASEMENT: &str = "tutorial-z-1";
const GROUND: &str = "valley";
pub(crate) const SIZE: u16 = 24;
pub(crate) const PLAYER: Point = Point { x: 2, y: 4 };
pub(crate) const STAIRS: Point = Point { x: 10, y: 14 };
pub(crate) const RACK: Point = Point { x: 7, y: 20 };

/// The state of a running tutorial. A campaign has none.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tutorial {
    /// Ids of the lessons that were shown.
    pub seen: BTreeSet<String>,
}

/// The tutorial has its own save file, beside the given one.
pub(crate) fn save_path(given: Option<&Path>) -> PathBuf {
    let name = "crt-tutorial.json";
    given.map_or_else(|| name.into(), |path| path.with_file_name(name))
}

/// A new tutorial game with its first lessons on the screen.
#[cfg_attr(not(any(test, feature = "graphics")), allow(dead_code))]
pub(crate) fn session<'a>(data: &'a Catalog, maps: &'a MapLibrary) -> Result<Session<'a>> {
    let game = Start::tutorial(data).build(data, Some(maps))?;
    let mut session = Session::new(game);
    session.teach();
    Ok(session)
}

impl Start<'static> {
    pub(crate) fn tutorial(data: &Catalog) -> Self {
        Self {
            tutorial: true,
            campaign: true,
            seed: Some(SEED),
            survivor: Some(Survivor {
                melee: 5,
                ..Survivor::new(data)
            }),
            pickup: PickupMode::Manual,
            ..Self::default()
        }
    }
}

/// BN's `mapgen_tutorial` for one floor.
fn floor(data: &Catalog, basement: bool) -> Result<Map<'_>> {
    let rows: Vec<String> = (0..SIZE)
        .map(|y| {
            (0..SIZE)
                .map(|x| match (x, y) {
                    (10, 14) => {
                        if basement {
                            '<'
                        } else {
                            '>'
                        }
                    }
                    (2 | 3, 2 | 3) if basement => '~',
                    _ if x == 0 || y == 0 || x == SIZE - 1 || y == SIZE - 1 => '#',
                    (_, 12) if x % 4 == 2 => '+',
                    (_, 12) if !basement && x % 5 == 3 => '"',
                    (_, 12) => '#',
                    (7, 20) => 'R',
                    (22, 20) if !basement => 'G',
                    _ => '.',
                })
                .collect()
        })
        .collect();
    let fill = if basement { "t_rock_floor" } else { "t_floor" };
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": rows,
        "fill_ter": fill,
        "terrain": {
            "#": "t_wall", "+": "t_door_c", "\"": "t_window_domestic",
            "<": "t_stairs_up", ">": "t_stairs_down", "~": "t_water_sh",
            "G": "t_gas_pump"
        },
        "furniture": { "R": "f_rack" }
    }))?;
    let mut map = spec.build(data)?;
    if basement {
        map.bury();
    } else {
        map.light_interior();
    }
    Ok(map)
}

pub(crate) fn ground(data: &Catalog) -> Result<World<'_>> {
    World::new(floor(data, false)?, PLAYER)
}

fn basement(data: &Catalog) -> Result<World<'_>> {
    World::new(floor(data, true)?, STAIRS)
}

/// The things of the ground floor, and the lighter that John Smith carries.
pub(crate) fn stock(world: &mut World) -> Result<()> {
    let at = |x, y| Point { x, y };
    let things = [
        (at(5, 13), "helmet_bike"),
        (at(4, 13), "backpack"),
        (at(3, 13), "pants_cargo"),
        (RACK, "machete"),
        (RACK, "9mm"),
        (RACK, "9mmP"),
        (RACK, "uzi"),
        (RACK, "uzimag"),
        (at(22, 17), "bubblewrap"),
        (at(22, 18), "grenade"),
        (at(21, 18), "flashlight"),
        (at(21, 18), "light_disposable_cell"),
        (at(22, 19), "cig"),
        (at(22, 19), "codeine"),
        (at(21, 19), "water"),
    ];
    let data = world.map().catalog();
    let lighter = data.item_kind("lighter").context("missing lighter")?;
    if world.in_wave(gates::MISC_TUTORIAL_STOCK) {
        for (seed, (square, id)) in (SEED..).zip(things) {
            world
                .spawn_item(square, id, seed)
                .with_context(|| format!("placing {id}"))?;
        }
        let lighter = world.give_starting_item(lighter)?;
        return world.draw_tool_charges(lighter, SEED);
    }
    for (square, id) in things {
        let count = data
            .item_definitions()
            .find(|item| item.id == id)
            .with_context(|| format!("missing tutorial item {id}"))?
            .default_charges
            .max(1);
        world
            .place_item_by_id(square, id, u32::from(count))
            .with_context(|| format!("placing {id}"))?;
    }
    world.give_starting_item(lighter)?;
    Ok(())
}

impl<'a> Mission<'a> {
    pub(crate) fn tutorial(&self) -> Option<&Tutorial> {
        self.campaign.as_ref()?.tutorial.as_ref()
    }

    pub(crate) fn in_basement(&self) -> bool {
        self.world.active_zone() == BASEMENT
    }

    /// Whether the lessons run. Saves of older rules have no tutorial.
    pub(crate) fn lessons_on(&self) -> bool {
        self.tutorial().is_some() && self.world.in_wave(gates::MISC_TUTORIAL)
    }

    /// Take the stairs of the tutorial house.
    pub(super) fn tutorial_stairs(&mut self) -> Result<()> {
        let to = if self.in_basement() { GROUND } else { BASEMENT };
        let fresh = match self.world.zone_map(to) {
            Some(_) => None,
            None => Some(basement(self.world.map().catalog())?),
        };
        self.world.enter_zone(to, fresh)?;
        if self.world.vehicles_enabled() {
            self.world.populate_vehicle_sections(Some(&[]), SEED)?;
        }
        Ok(())
    }

    pub(super) fn tutorial_can_climb(&self, dir: Vertical) -> bool {
        !self.phase.finished()
            && self.in_basement() == (dir == Vertical::Up)
            && self
                .world
                .map()
                .at(self.world.player())
                .is_some_and(|cell| dir.available(cell))
    }

    /// The template of a saved floor that is not the active one.
    pub(crate) fn tutorial_floor(&self, data: &'a Catalog, id: &str) -> Result<World<'a>> {
        anyhow::ensure!(id == BASEMENT, "unknown tutorial floor {id}");
        basement(data)
    }
}
