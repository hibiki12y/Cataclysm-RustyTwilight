//! Laboratories projected from data/json/lua/mapgen/lab.lua. Legacy starts
//! keep the one-sided room next to the finale. New campaigns have a separate
//! central floor and finale below the entry, with a locked exit at ground level.
mod beside;
mod effects;
mod floors;
mod scenario;
use super::{nested, paint, SiteStairs};
use crate::{
    mapgen::spawn::SpawnRolls,
    overmap::{Overmap, Vertical, SECTOR_SIZE},
    random::Random,
    Catalog, Cell, Direction, GeneratedMap, Map, MapLibrary, Point, World,
};
use anyhow::{ensure, Context, Result};
pub(crate) use scenario::scenario_lab;
use serde_json::json;

fn entry<'a>(data: &'a Catalog, maps: &MapLibrary, seed: u64) -> Result<GeneratedMap<'a>> {
    let rows = (0..SECTOR_SIZE)
        .map(|y| {
            (0..SECTOR_SIZE)
                .map(|x| match (x, y) {
                    (10, 0) => 'C',
                    (11 | 12, 0) => 'L',
                    (11 | 12, 1) => '.',
                    (10 | 13, 11 | 12) => 'D',
                    (11 | 12, 21) => '>',
                    (0 | 1 | 10 | 13 | 22 | 23, _) | (_, 0 | 1 | 22 | 23) => '#',
                    _ => '.',
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>();
    let rooms = [(2, 2), (2, 14), (14, 2), (14, 14)]
        .map(|(x, y)| json!({"chunks":["lab_room_7x7"],"x":x,"y":y}));
    let mut generated = maps.projected_template(
        data,
        json!({
            "rows":rows,"terrain":{"C":"t_card_science","L":"t_door_metal_locked",
            ".":"t_thconc_floor","D":"t_door_metal_c",">":"t_stairs_down","#":"t_concrete_wall"},
            "place_nested":rooms
        }),
        seed,
    )?;
    let mut guards = SpawnRolls::default();
    data.groups.draw_pack(
        "GROUP_TURRET",
        Point { x: 12, y: 5 },
        &mut Random(!seed),
        &mut guards,
    )?;
    generated.spawns.extend(guards.spawns);
    Ok(generated)
}

pub(in crate::mapgen) fn underground<'a>(
    data: &'a Catalog,
    maps: &MapLibrary,
    id: &str,
    seed: u64,
) -> Result<GeneratedMap<'a>> {
    layout(data, maps, id, seed, Layout::Original)
}

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Original,
    Entrance,
    Central,
}

fn layout<'a>(
    data: &'a Catalog,
    maps: &MapLibrary,
    id: &str,
    seed: u64,
    layout: Layout,
) -> Result<GeneratedMap<'a>> {
    let ice = id.starts_with("ice_");
    let mut rng = Random(seed ^ 0x6c61_625f_7374_6169);
    let finale = if ice {
        "lab_finale_1level_ice"
    } else {
        "lab_finale_1level"
    };
    let mut rooms = Vec::new();
    if id.ends_with("_stairs") && layout != Layout::Central {
        let room = if ice && rng.below(4) == 0 {
            "lab_1side_ice"
        } else {
            "lab_1side"
        };
        let mut local = maps.build_expedition(data, room, rng.next())?;
        nested::rotate_section(&mut local, 1)?;
        rooms.push(local);
    }
    match layout {
        Layout::Original => rooms.push(maps.build_expedition(data, finale, seed)?),
        Layout::Central => rooms.push(maps.build_expedition(data, "lab_4side", seed)?),
        Layout::Entrance => {}
    }
    let width = SECTOR_SIZE * rooms.len() as u16;
    let wall = data
        .terrain("t_concrete_wall")
        .context("missing lab wall")?;
    let door = data.terrain("t_door_metal_c").context("missing lab door")?;
    let mut cells = Vec::new();
    let mut stairs = Vec::new();
    let mut spawns = Vec::new();
    let mut radiation = crate::map::radiation::Radiation::default();
    let mut fields = Vec::new();
    let mut traps = Vec::new();
    let mut notes = Vec::new();
    let boundary = |p: Point| p.x == 0 || matches!(p.y, 0 | 23) || p.x % SECTOR_SIZE == 23;
    for (i, mut room) in rooms.into_iter().enumerate() {
        let origin = Point {
            x: i as u16 * SECTOR_SIZE,
            y: 0,
        };
        for s in &mut room.spawns {
            s.position.x += origin.x;
        }
        spawns.extend(
            room.spawns
                .into_iter()
                .filter(|s| !boundary(s.position) || s.kind == crate::SpawnKind::Monster),
        );
        traps.extend(
            room.map
                .initial_traps
                .iter()
                .map(|t| t.offset(origin))
                .filter(|t| !boundary(t.position)),
        );
        radiation.append(origin, &room.map);
        notes.push((origin, std::mem::take(&mut room.map.annotations)));
        fields.extend(room.map.initial_fields.iter().map(|f| f.offset(origin)));
        cells.push(room.map);
    }
    let mut tiles = Vec::new();
    for p in paint::points((width, SECTOR_SIZE)) {
        let cell = if boundary(p) {
            let passage = p.x == 23 && width > 24 && matches!(p.y, 11 | 12);
            Cell {
                terrain: if passage { door } else { wall },
                furniture: None,
            }
        } else {
            cells[usize::from(p.x / SECTOR_SIZE)]
                .at(Point {
                    x: p.x % SECTOR_SIZE,
                    y: p.y,
                })
                .context("incomplete lab room")?
        };
        let name = cell.terrain.id.as_str();
        if p.x < SECTOR_SIZE
            && name.contains("floor")
            && !matches!(name, "t_strconc_floor" | "t_floor_blue")
            && cell.furniture.is_none()
            && cell.move_cost().is_some()
            && !spawns.iter().any(|s| s.position == p)
        {
            stairs.push(p);
        }
        tiles.push(cell);
    }
    ensure!(!stairs.is_empty(), "no stairs landing in lab");
    let at = stairs[rng.below(stairs.len() as u64) as usize];
    tiles[paint::index(at, width)].terrain =
        data.terrain("t_stairs_up").context("missing lab stairs")?;
    traps.retain(|t| t.position != at);
    let mut map = Map::from_cells(data, width, SECTOR_SIZE, tiles);
    map.radiation = radiation;
    map.initial_fields = fields;
    map.initial_traps = traps;
    for (origin, room) in notes {
        // The outer wall and the stairs cover whatever the room had there.
        let kept = room.relocate(|p| {
            let q = Point {
                x: origin.x + p.x,
                y: p.y,
            };
            (!boundary(q) && q != at).then_some(p)
        });
        map.annotate(origin, kept);
    }
    Ok(GeneratedMap { map, spawns })
}

pub(super) fn reachable_card(zone: &World<'_>, up: Point) -> bool {
    let connected = zone.map().connected_to(up);
    zone.instances()
        .filter(|i| zone.item_id(i.kind) == "id_science")
        .filter_map(|i| i.position)
        .any(|p| {
            zone.map().at(p).is_some_and(|c| {
                !c.terrain.flags.contains("SEALED")
                    && !c.furniture.is_some_and(|f| f.flags.contains("SEALED"))
            }) && std::iter::once(p)
                .chain(Direction::ALL.into_iter().filter_map(|d| p.neighbor(d)))
                .any(&connected)
        })
}

pub(super) fn prepare<'a>(
    world: &World<'a>,
    region: &Overmap,
    maps: &MapLibrary,
    id: &str,
) -> Option<(World<'a>, SiteStairs)> {
    let data = world.map().catalog();
    let surface = if id.starts_with("ice_") {
        "ice_lab_stairs"
    } else {
        "lab_stairs"
    };
    if !maps.lab_method(surface) {
        return None;
    }
    let mut rng = Random(region.seed() ^ 0x656e_7472_795f_6c61);
    let (valley, down, surface_seed) = std::iter::once(region.seed())
        .chain((0..8).map(|_| rng.next()))
        .find_map(|seed| {
            let top = World::from_sector(entry(data, maps, seed).ok()?, seed).ok()?;
            let mut valley = world.clone();
            let down = valley.start_in_lab(region, surface, &top).ok()?;
            Some((valley, down, seed))
        })?;
    for seed in std::iter::once(region.seed()).chain((0..32).map(|_| rng.next())) {
        let Ok(zone) = maps
            .build_expedition(data, id, seed)
            .and_then(|g| World::from_sector(g, seed))
        else {
            continue;
        };
        let Some(up) = paint::points((SECTOR_SIZE, SECTOR_SIZE)).find(|&p| {
            zone.map().at(p).is_some_and(|c| Vertical::Up.available(c))
                && zone.items_at(p).is_empty()
                && !zone.monsters().iter().any(|m| m.position == p)
                && reachable_card(&zone, p)
        }) else {
            continue;
        };
        return Some((
            valley,
            SiteStairs {
                surface: surface.into(),
                lower: id.into(),
                up,
                down,
                surface_seed,
                lower_seed: seed,
                ascent_only: false,
            },
        ));
    }
    None
}
