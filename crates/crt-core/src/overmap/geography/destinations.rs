//! Find the OMT requested by a game-start mission. A target can be in the
//! starting building, on another floor, or across an overmap boundary.
use super::{local, overmap, rng, specials, Arc, Grid, Rng, ScenarioMap, Tile, SIZE};
use crate::{
    community::{Assignment, Goal, MissionDefinition, REFUGEE_MISSION},
    fingerprint::Fingerprint,
    overmap::{OterMatch, TerrainTarget},
    Catalog,
};
use anyhow::{ensure, Result};
use serde_json::Value;

#[derive(Clone, Debug)]
pub(crate) struct Destination {
    pub(crate) at: Tile,
    pub(crate) reveal: Option<u32>,
    pub(crate) hunt: Option<Assignment>,
    pub(crate) marked: bool,
}

struct Search<'a> {
    terrain: TerrainTarget,
    special: Option<&'a str>,
    min: i32,
    max: i32,
    z: i32,
    reveal: Option<u32>,
    random: bool,
}

fn distance(a: Tile, b: Tile) -> i32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

impl<'a> Search<'a> {
    fn new(def: &'a MissionDefinition, start: Tile, rng: &mut Rng) -> Option<Self> {
        let name = match &def.goal {
            Goal::Visit(map) => map,
            Goal::Assignment(task) if def.scenario_hunt() => &task.map,
            _ => return None,
        };
        let parameters = def.overmap_target().unwrap_or(&Value::Null);
        let number = |key: &str| parameters[key].as_i64().and_then(|n| i32::try_from(n).ok());
        let nemesis = def.id == "MISSION_KILL_NEMESIS";
        let refuge = def.id == REFUGEE_MISSION;
        // mission_target_params uses fourteen overmap widths. The refugee
        // center passes zero to find_closest, whose default is five widths.
        Some(Self {
            terrain: TerrainTarget {
                name: name.clone(),
                matching: OterMatch::Type,
            },
            special: if refuge {
                Some("evac_center")
            } else {
                parameters["om_special"].as_str()
            },
            min: number("min_distance").unwrap_or(0).max(0),
            max: if nemesis {
                rng.int(40, 80)
            } else if refuge {
                5 * SIZE
            } else {
                number("search_range")
                    .unwrap_or(14 * SIZE)
                    .clamp(1, 14 * SIZE)
            },
            z: if nemesis || refuge {
                0
            } else {
                number("z").unwrap_or(start[2])
            },
            reveal: if refuge {
                Some(3)
            } else {
                number("reveal_radius").map(|v| v.clamp(1, SIZE) as u32)
            },
            random: nemesis || parameters["random"] == true,
        })
    }

    fn candidates(&self, grid: &Grid, start: Tile, bordered: bool) -> Vec<Tile> {
        grid.matching(std::slice::from_ref(&self.terrain))
            .into_iter()
            .filter_map(|[x, y, z]| {
                if z != self.z
                    || bordered && !(1..SIZE - 1).contains(&x)
                    || bordered && !(1..SIZE - 1).contains(&y)
                {
                    return None;
                }
                let [x, y] = grid.abs([x, y]);
                let at = [x, y, z];
                (self.min..=self.max)
                    .contains(&distance(start, at))
                    .then_some(at)
            })
            .collect()
    }

    fn pick(&self, mut found: Vec<Tile>, start: Tile, rng: &mut Rng) -> Option<Tile> {
        if !self.random {
            let nearest = found.iter().map(|&p| distance(start, p)).min()?;
            found.retain(|&p| distance(start, p) == nearest);
        }
        (!found.is_empty()).then(|| found[rng.index(found.len())])
    }
}

impl ScenarioMap {
    /// Existing terrain takes precedence. Only stamp a missing special if
    /// the complete building fits without changing any drawn starting tile.
    fn locate(
        &mut self,
        data: &Catalog,
        search: &Search<'_>,
        rng: &mut Rng,
    ) -> Result<Option<Tile>> {
        let source = data.geography()?.of_wave(self.wave);
        let start = self.start;
        let [x, y, _] = start;
        let radius = search.max;
        let special = search
            .special
            .and_then(|name| source.sites.start_plans().find(|p| p.id == name));
        // The evacuation center has one assigned overmap. Generating the
        // intervening countryside cannot find a second instance of it.
        let fixed = special
            .filter(|p| p.flags.contains("GLOBALLY_UNIQUE"))
            .and_then(|p| p.absolute);
        let mut nearby = Vec::new();
        for my in (y - radius).div_euclid(SIZE)..=(y + radius).div_euclid(SIZE) {
            for mx in (x - radius).div_euclid(SIZE)..=(x + radius).div_euclid(SIZE) {
                let om = [mx, my];
                if self.bordered && om != overmap(start) || fixed.is_some_and(|at| at != om) {
                    continue;
                }
                let edge = [
                    x.clamp(mx * SIZE, (mx + 1) * SIZE - 1),
                    y.clamp(my * SIZE, (my + 1) * SIZE - 1),
                    search.z,
                ];
                nearby.push((distance(start, edge), om));
            }
        }
        nearby.sort_unstable();
        let mut found = Vec::new();
        // Only overmaps intersecting the original view, or already selected
        // for an opening objective, should influence a later terminal lookup.
        let existing =
            |d: i32, om| d <= 15 || self.destinations.values().any(|v| overmap(v.at) == om);
        if !search.random {
            for &(d, om) in &nearby {
                if let Some(grid) = self.grids.get(&om).filter(|_| existing(d, om)) {
                    found.extend(search.candidates(grid, start, self.bordered));
                }
            }
            if !found.is_empty() {
                return Ok(search.pick(found, start, rng));
            }
            // A floating unique must be found through the world's placement
            // order. A late private copy could otherwise duplicate its owner.
            if let Some(plan) = special.filter(|p| !p.floating_unique() || self.bordered) {
                for &(d, om) in &nearby {
                    if !existing(d, om) || plan.absolute.is_some_and(|v| v != om) {
                        continue;
                    }
                    let Some(base) = self.grids.get(&om) else {
                        continue;
                    };
                    let mut copy = base.as_ref().clone();
                    if !specials::place(&mut copy, rng, plan, &source.sites) {
                        continue;
                    }
                    let mut unchanged = true;
                    for dx in -3..=3 {
                        for dy in -3..=3 {
                            let p = [x + dx, y + dy, start[2]];
                            if overmap(p) == om && base.label(local(p)) != copy.label(local(p)) {
                                unchanged = false;
                            }
                        }
                    }
                    if !unchanged {
                        continue;
                    }
                    if let Some(at) =
                        search.pick(search.candidates(&copy, start, self.bordered), start, rng)
                    {
                        self.grids.insert(om, Arc::new(copy));
                        return Ok(Some(at));
                    }
                }
            }
        }
        // Walk outwards, retaining only matching overmaps. A missing modded
        // terrain must not cause the generation of hundreds of empty maps.
        let default_oter = if self.region_rules {
            source.sites.landscape().default_oter.clone()
        } else {
            "field".to_owned()
        };
        if search.terrain.name != "field"
            && search.terrain.name != default_oter
            && !source.sites.start_plans().any(|p| {
                p.cells
                    .iter()
                    .any(|c| c.at[2] == search.z && search.terrain.matches(&c.id))
            })
        {
            return Ok(None);
        }
        let mut nearest = radius;
        for (d, om) in nearby {
            if !search.random && d > nearest {
                break;
            }
            let grid = self.grid_at(data, source, om);
            let candidates = search.candidates(&grid, start, self.bordered);
            if let Some(best) = candidates.iter().map(|&p| distance(start, p)).min() {
                nearest = nearest.min(best);
                found.extend(candidates);
            }
        }
        Ok(search.pick(found, start, rng))
    }

    pub(crate) fn plan_destination(
        &mut self,
        data: &Catalog,
        def: &MissionDefinition,
        opening: bool,
    ) -> Result<Option<Tile>> {
        if let Some(dest) = self.destinations.get(&def.id) {
            return Ok(Some(dest.at));
        }
        let mut rng = Rng::new(rng::rng_seed(self.seed, 0, &def.id, self.start, 3));
        let Some(search) = Search::new(def, self.start, &mut rng) else {
            return Ok(None);
        };
        let Some(at) = self.locate(data, &search, &mut rng)? else {
            return Ok(None);
        };
        self.cover(data, at, search.reveal.unwrap_or(0) as i32)?;
        ensure!(
            self.label(at).is_some_and(|id| search.terrain.matches(id)),
            "invalid mission destination"
        );
        if opening {
            let mut hash = Fingerprint::new();
            hash.record(&(
                self.fingerprint,
                &def.id,
                at,
                def.overmap_target(),
                &def.goal,
            ))?;
            self.fingerprint = hash.finish();
        }
        self.destinations.insert(
            def.id.clone(),
            Destination {
                at,
                reveal: search.reveal,
                marked: def.id != "MISSION_KILL_NEMESIS",
                hunt: match &def.goal {
                    Goal::Assignment(task) => Some(task.clone()),
                    _ => None,
                },
            },
        );
        Ok(Some(at))
    }
}
