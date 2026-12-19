//! draw_office_tower puts chairs on the unrotated room, but parks cars
//! *after* rotation. In particular, the four layouts use different models.
use super::{Random, SiteSection, World, FACINGS};
use crate::{Direction, Point};

type Spot = (&'static str, u16, u16, Direction, u64);

fn garage(room: Point, turns: u16, alternate: bool) -> Option<[Spot; 3]> {
    use Direction::{East, North, South, West};
    let van = if alternate {
        "cube_van"
    } else {
        "cube_van_cheap"
    };
    let fire = ("fire_truck", 6, 13, East, 5);
    Some(match (room.x, room.y, turns) {
        (0, 0, 0) => [
            ("pickup", 7, 6, South, 5),
            ("car", 14, 6, South, 5),
            ("motorcycle", 19, 6, South, 3),
        ],
        (0, 0, 1) => [
            ("car", 17, 7, West, 5),
            ("motorcycle", 17, 13, West, 3),
            if alternate {
                fire
            } else {
                ("pickup", 17, 19, West, 5)
            },
        ],
        (0, 0, 2) => [
            ("car", 10, 17, North, 5),
            ("motorcycle", 4, 18, North, 3),
            if alternate {
                fire
            } else {
                ("pickup", 16, 17, North, 5)
            },
        ],
        (0, 0, 3) => [
            ("car", 6, 4, East, 5),
            ("motorcycle", 6, 10, West, 3),
            ("pickup", 6, 16, East, 5),
        ],
        (1, 1, 0) => [
            ("pickup", 16, 16, South, 5),
            ("car", 9, 15, North, 5),
            ("beetle", 4, 16, North, 3),
        ],
        (1, 1, 1) => [
            ("car", 8, 15, East, 5),
            ("pickup", 7, 10, West, 5),
            ("beetle", 7, 3, East, 3),
        ],
        (1, 1, 2) => [
            if alternate {
                fire
            } else {
                ("pickup", 7, 7, North, 5)
            },
            ("car", 13, 8, South, 5),
            ("beetle", 20, 7, South, 3),
        ],
        (1, 1, 3) => [
            ("pickup", 16, 7, East, 5),
            ("car", 15, 13, West, 5),
            ("beetle", 15, 20, West, 3),
        ],
        (1, 0, 0) => [
            ("flatbed_truck", 16, 6, South, 5),
            ("cube_van_cheap", 10, 6, South, 5),
            ("car", 4, 6, South, 3),
        ],
        (1, 0, 1) => [
            (van, 17, 4, West, 5),
            ("pickup", 17, 10, West, 5),
            ("car", 17, 17, West, 3),
        ],
        (1, 0, 2) => [
            (van, 6, 17, North, 5),
            ("pickup", 12, 17, North, 5),
            ("fire_truck", 18, 17, North, 3),
        ],
        (1, 0, 3) => [
            ("cube_van_cheap", 6, 6, East, 5),
            if alternate {
                fire
            } else {
                ("pickup", 6, 13, East, 5)
            },
            ("car", 5, 19, West, 3),
        ],
        _ => return None,
    })
}

pub(super) fn populate(world: &mut World, layout: &[SiteSection], seed: u64, ids: &mut Vec<u32>) {
    if layout.len() != 4
        || !layout.iter().any(|s| {
            matches!(
                s.map.as_str(),
                "office_tower_1_entrance" | "office_tower_b_entrance"
            )
        })
    {
        return;
    }
    let mut rng = Random(seed ^ 0x6f66_6669_6365_7665);
    let mut condition = Random(seed ^ 0x7665_6869_636c_6573);
    let mut place = |name: &str, at: Point, facing: Direction| {
        if let Ok(id) = world.spawn_vehicle(name, at, facing, condition.below(51) as u8) {
            let wear = 40 + condition.below(61) as u32;
            for part in &mut world.vehicle_mut(id).parts {
                part.hp = (u32::from(part.hp) * wear / 100).max(1) as u16;
            }
            ids.push(id);
        }
    };
    for tile in layout {
        if tile.origin.x > 24 || tile.origin.y > 24 || tile.turns >= 4 {
            continue;
        }
        if matches!(
            tile.map.as_str(),
            "office_tower_1" | "office_tower_1_entrance"
        ) {
            for _ in 0..rng.below(7) {
                let local = Point {
                    x: 6 + rng.below(11) as u16,
                    y: 6 + rng.below(11) as u16,
                };
                if let Some(at) = tile.translate(local) {
                    place("swivel_chair", at, FACINGS[2 * usize::from(tile.turns)]);
                }
            }
        } else if tile.map == "office_tower_b" {
            if let Some(spots) = garage(
                SiteSection::office_corner(tile.origin, tile.turns),
                tile.turns,
                rng.below(3) == 0,
            ) {
                for (name, x, y, facing, chance) in spots {
                    if rng.below(chance) == 0 {
                        place(
                            name,
                            Point {
                                x: tile.origin.x + x,
                                y: tile.origin.y + y,
                            },
                            facing,
                        );
                    }
                }
            }
        }
    }
}
