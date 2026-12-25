//! Wave-gated BN wilderness wildlife and quiet-district static monster spawns
//! for frontier regions (`W_MAPGEN_RULES`). Runs after base site selection,
//! map extras, and tunnel entrances so `map_id` and `seed` never change and
//! `0.209.0` / un-waved frontiers stay bit-for-bit identical.

use crate::{
    mapgen::spawn::SpawnRolls,
    overmap::{Frontier, FrontierRegion, RegionKind, SECTOR_SIZE},
    random::Random,
    world::gates,
    Catalog, GeneratedMap, Map, Point, Spawn, SpawnKind, World,
};

/// Dedicated salt for frontier wilderness wildlife and quiet-district spawns.
const FRONTIER_SPAWN_STREAM: u64 = 0x7769_6c64_6c69_6665;
/// Minimum Chebyshev distance from any region gate so new spawns never ambush
/// the survivor on the arrival square or block entrances.
const GATE_CLEARANCE: u16 = 3;
/// Wilderness wildlife groups in `data/json/monstergroups/wilderness.json`.
const WILDLIFE_GROUPS: [(&str, u64); 3] = [
    ("GROUP_WILDERNESS_FOREST_MAMMAL", 55),
    ("GROUP_WILDERNESS_FOREST_BIRD", 30),
    ("GROUP_WILDERNESS_FOREST_MAMMAL_WINTER", 15),
];

fn far_from_gates(at: Point, gates: [Option<Point>; 4]) -> bool {
    gates
        .into_iter()
        .flatten()
        .all(|gate| at.x.abs_diff(gate.x).max(at.y.abs_diff(gate.y)) >= GATE_CLEARANCE)
}

fn candidate_tiles(map: &Map<'_>, gates: [Option<Point>; 4], outdoor_only: bool) -> Vec<Point> {
    (1..SECTOR_SIZE - 1)
        .flat_map(|y| (1..SECTOR_SIZE - 1).map(move |x| Point { x, y }))
        .filter(|&p| {
            far_from_gates(p, gates)
                && map.standing_cost(p).is_some()
                && (!outdoor_only || map.outdoors(p))
                && map.at(p).is_some_and(|c| {
                    !c.terrain.flags.contains("NO_FLOOR")
                        && !c.terrain.flags.contains("DEEP_WATER")
                        && !c.terrain.flags.contains("SWIMMABLE")
                        && !c.terrain.flags.contains("LAVA")
                })
        })
        .collect()
}

fn pick_wildlife_group(catalog: &Catalog, rng: &mut Random) -> Option<&'static str> {
    let available: Vec<(&'static str, u64)> = WILDLIFE_GROUPS
        .into_iter()
        .filter(|&(group, _)| catalog.groups.contains(group))
        .collect();
    if available.is_empty() {
        return catalog
            .groups
            .contains("GROUP_FOREST")
            .then_some("GROUP_FOREST");
    }
    let total: u64 = available.iter().map(|&(_, w)| w).sum();
    let mut ticket = rng.below(total);
    for (group, weight) in available {
        if ticket < weight {
            return Some(group);
        }
        ticket -= weight;
    }
    None
}

fn valid_spawn_candidate(catalog: &Catalog, spawn: &Spawn) -> bool {
    if spawn.kind != SpawnKind::Monster
        || spawn.count == 0
        || !catalog.spawn_enabled(SpawnKind::Monster, &spawn.id)
    {
        return false;
    }
    catalog
        .monster_definition(&spawn.id)
        .is_some_and(|def| def.hp > 0 && def.attack_cost > 0 && def.speed > 0)
}

impl Frontier {
    /// Populate quiet frontier wilderness sites with BN wildlife and quiet city
    /// or special sites with BN overmap zombie packs under `W_MAPGEN_RULES`.
    pub(super) fn add_frontier_spawns<'a>(
        &self,
        catalog: &'a Catalog,
        mut region: FrontierRegion<'a>,
    ) -> FrontierRegion<'a> {
        if !self.frontier_spawns || !self.reaches(gates::W_MAPGEN_RULES) {
            return region;
        }
        let has_monsters = region
            .generated
            .spawns
            .iter()
            .any(|s| s.kind == SpawnKind::Monster && s.count > 0);
        if has_monsters {
            return region;
        }
        let gates = super::SIDES.map(|d| self.gate(region.coord, d));
        let Some(first_gate) = gates.into_iter().flatten().next() else {
            return region;
        };
        let mut rng = Random(region.seed ^ FRONTIER_SPAWN_STREAM);
        let added = match region.kind {
            RegionKind::Wilderness => {
                // ~65% of quiet wilderness tiles carry BN wildlife packs.
                if rng.below(100) >= 65 {
                    return region;
                }
                self.draw_wildlife(catalog, &region.generated.map, gates, &mut rng)
            }
            RegionKind::City => {
                // ~70% of quiet city tiles receive an overmap zombie pack.
                if rng.below(100) >= 70 {
                    return region;
                }
                self.draw_overmap_zombies(catalog, &region.generated.map, gates, 12, 28, &mut rng)
            }
            RegionKind::Special => {
                // ~50% of quiet special sites receive a modest zombie pack.
                if rng.below(100) >= 50 {
                    return region;
                }
                self.draw_overmap_zombies(catalog, &region.generated.map, gates, 10, 22, &mut rng)
            }
            RegionKind::Road | RegionKind::Valley => return region,
        };
        if added.is_empty() {
            return region;
        }
        let mut trial = GeneratedMap {
            map: region.generated.map.clone(),
            spawns: region.generated.spawns.clone(),
        };
        trial.spawns.extend(added.iter().cloned());
        if let Ok(check) = World::from_frontier(trial, region.seed, first_gate) {
            let gates_clear = gates.into_iter().flatten().all(|p| {
                check.items_at(p).is_empty() && !check.monsters().iter().any(|m| m.position == p)
            });
            if check.unplaced_monsters() == 0 && gates_clear {
                region.generated.spawns.extend(added);
            }
        }
        region
    }

    fn draw_wildlife(
        &self,
        catalog: &Catalog,
        map: &Map<'_>,
        gates: [Option<Point>; 4],
        rng: &mut Random,
    ) -> Vec<Spawn> {
        let tiles = candidate_tiles(map, gates, true);
        if tiles.is_empty() {
            return Vec::new();
        }
        let packs = 1 + rng.below(2) as usize;
        let mut out = Vec::new();
        for _ in 0..packs {
            let Some(group) = pick_wildlife_group(catalog, rng) else {
                break;
            };
            let at = tiles[rng.below(tiles.len() as u64) as usize];
            let mut rolls = SpawnRolls::default();
            if catalog
                .groups
                .draw_pack(group, at, rng, &mut rolls)
                .is_err()
            {
                continue;
            }
            for mut spawn in rolls.spawns {
                if !valid_spawn_candidate(catalog, &spawn) {
                    continue;
                }
                // Cap huge flocks (e.g. 18 turkeys) on a single 24×24 tile so
                // pack spreading never crowds out the site.
                spawn.count = spawn.count.min(4);
                let ok_habitat = map
                    .at(spawn.position)
                    .zip(catalog.monster_definition(&spawn.id))
                    .is_some_and(|(cell, def)| def.allows_water_depth(cell));
                if ok_habitat {
                    out.push(spawn);
                }
            }
        }
        out
    }

    fn draw_overmap_zombies(
        &self,
        catalog: &Catalog,
        map: &Map<'_>,
        gates: [Option<Point>; 4],
        min_budget: u64,
        max_budget: u64,
        rng: &mut Random,
    ) -> Vec<Spawn> {
        if !catalog.groups.contains("GROUP_ZOMBIE") {
            return Vec::new();
        }
        let tiles = candidate_tiles(map, gates, false);
        if tiles.is_empty() {
            return Vec::new();
        }
        let mut budget = min_budget + rng.below(max_budget - min_budget + 1);
        let mut out = Vec::new();
        let mut placed = 0u32;
        while budget > 0 && placed < 6 {
            let at = tiles[rng.below(tiles.len() as u64) as usize];
            let mut rolls = SpawnRolls::default();
            let Ok(cost) = catalog
                .groups
                .draw_pack("GROUP_ZOMBIE", at, rng, &mut rolls)
            else {
                break;
            };
            budget = budget.saturating_sub(cost.max(1));
            for mut spawn in rolls.spawns {
                if !valid_spawn_candidate(catalog, &spawn) {
                    continue;
                }
                let room = 6_u32.saturating_sub(placed);
                if room == 0 {
                    break;
                }
                spawn.count = spawn.count.min(room);
                let ok_habitat = map
                    .at(spawn.position)
                    .zip(catalog.monster_definition(&spawn.id))
                    .is_some_and(|(cell, def)| def.allows_water_depth(cell));
                if ok_habitat {
                    placed += spawn.count;
                    out.push(spawn);
                }
            }
        }
        out
    }
}
