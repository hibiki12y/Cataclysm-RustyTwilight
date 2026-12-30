//! `lab.special_effects` of lab.lua: one room in ten is flooded, leaks gas or
//! has gone over to the fungus. Earlier games have no such rooms.
use super::{paint, Catalog, Cell, GeneratedMap, Random, SECTOR_SIZE};
use crate::{map::FieldPlacement, FieldKind};
use anyhow::{Context, Result};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Effect {
    FullFlood,
    PartFlood,
    Smoke,
    Fungus,
}

fn roll(rng: &mut Random, id: &str) -> Option<Effect> {
    if rng.below(10) != 0 {
        return None;
    }
    let effect = match rng.below(5) {
        0 => Effect::FullFlood,
        1 => Effect::PartFlood,
        2 | 3 => Effect::Smoke,
        _ => Effect::Fungus,
    };
    // Water would cut a staircase off, and it is ice in the cold rooms.
    let dry = id.contains("stairs") || id.contains("ice");
    (!dry || !matches!(effect, Effect::FullFlood | Effect::PartFlood)).then_some(effect)
}

pub(super) fn apply(drawn: &mut GeneratedMap<'_>, id: &str, seed: u64) -> Result<()> {
    let mut rng = Random(seed ^ 0x6c61_625f_6566_6665);
    if let Some(effect) = roll(&mut rng, id) {
        spread(drawn, effect, &mut rng)?;
    }
    Ok(())
}

fn spread(drawn: &mut GeneratedMap<'_>, effect: Effect, rng: &mut Random) -> Result<()> {
    let data = drawn.map.catalog();
    let get = |id| data.terrain(id).context("missing terrain of a laboratory");
    let fluid = get(if rng.below(3) == 0 {
        "t_sewage"
    } else {
        "t_water_sh"
    })?;
    let (floor, wall) = (get("t_fungus_floor_in")?, get("t_fungus_wall")?);
    for p in paint::points((SECTOR_SIZE, SECTOR_SIZE)) {
        let old = drawn.map.at(p).context("incomplete laboratory")?;
        let terrain = old.terrain;
        let bare = matches!(terrain.id.as_str(), "t_thconc_floor" | "t_strconc_floor");
        let lit = terrain.id == "t_thconc_floor_olight";
        let new = match effect {
            Effect::FullFlood | Effect::PartFlood => {
                let full = effect == Effect::FullFlood;
                let wet = if full {
                    rng.below(10) != 0
                } else {
                    rng.below(5) == 0
                };
                if wet {
                    (bare || lit).then_some(Cell {
                        terrain: fluid,
                        ..old
                    })
                } else if terrain.flags.contains("DOOR") && (rng.below(3) == 0) != full {
                    Some(broken(data, old, fluid))
                } else {
                    None
                }
            }
            Effect::Smoke => {
                if rng.below(200) == 0 && bare {
                    // The script names the gas vent, but it never uses it.
                    drawn.map.initial_fields.push(FieldPlacement {
                        position: p,
                        kind: FieldKind::SmokeVent,
                        intensity: 1,
                        age: 0,
                    });
                }
                None
            }
            Effect::Fungus if rng.below(5) == 0 => None,
            Effect::Fungus => {
                let flag = |name| {
                    terrain.flags.contains(name)
                        || old.furniture.is_some_and(|f| f.flags.contains(name))
                };
                if flag("FLAT") {
                    let organic = old.furniture.is_some_and(|f| f.flags.contains("ORGANIC"));
                    Some(Cell {
                        terrain: floor,
                        furniture: if organic {
                            data.furniture("f_fungal_clump")
                        } else {
                            old.furniture
                        },
                    })
                } else if terrain.flags.contains("DOOR") {
                    Some(Cell {
                        terrain: floor,
                        ..old
                    })
                } else {
                    terrain.flags.contains("WALL").then_some(Cell {
                        terrain: wall,
                        ..old
                    })
                }
            }
        };
        if let Some(cell) = new {
            drawn.map.rebuild_tile(p, cell);
        }
    }
    Ok(())
}

/// BN `make_rubble` without rubble: a door that is shut breaks, and the fluid
/// only comes where the wreck still closes the way.
fn broken<'a>(data: &'a Catalog, old: Cell<'a>, fluid: &'a crate::Definition) -> Cell<'a> {
    let open = |terrain| Cell {
        terrain,
        furniture: None,
    };
    if open(old.terrain).move_cost().is_some() {
        return open(old.terrain);
    }
    let bash = old.terrain.site.bash.as_ref();
    let wreck = bash.and_then(|b| data.terrain(b.terrain.as_deref()?));
    let wreck = wreck.filter(|&t| open(t).move_cost().is_some());
    open(wreck.unwrap_or(fluid))
}
