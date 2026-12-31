//! Join-driven expansion for BN mutable overmap specials (`#476` anthills,
//! `#479` mobile home parks, streams, and mutable farms), gated behind
//! `W_CODEX_MAPGEN_W2_B2` so pre-gate overmaps stay bit-identical.

use super::{
    inside,
    rng::{rng_seed, Rng},
    sites::{rotate, Sites, LINES},
    underground::{choose, sample},
    Grid, Tile, DIRS, SIZE,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const MAX_PLACEMENTS: usize = 64;
const STREAM_MAX_LEN: usize = 12;

/// Six-way neighbor deltas matching `N, E, S, W, above, below`.
const SIX_DIRS: [Tile; 6] = [
    [DIRS[0][0], DIRS[0][1], 0],
    [DIRS[1][0], DIRS[1][1], 0],
    [DIRS[2][0], DIRS[2][1], 0],
    [DIRS[3][0], DIRS[3][1], 0],
    [0, 0, 1],
    [0, 0, -1],
];

const DIR_KEYS: [&str; 6] = ["north", "east", "south", "west", "above", "below"];
const CARDINALS: [&str; 4] = ["north", "east", "south", "west"];

fn step(at: Tile, dir: usize) -> Tile {
    let d = SIX_DIRS[dir];
    [at[0] + d[0], at[1] + d[1], at[2] + d[2]]
}

fn opp_dir(dir: usize) -> usize {
    if dir < 4 {
        (dir + 2) % 4
    } else {
        9 - dir
    }
}

fn rot_dir(dir: usize, turns: usize) -> usize {
    if dir < 4 {
        (dir + turns) % 4
    } else {
        dir
    }
}

fn unrot_dir(dir: usize, turns: usize) -> usize {
    if dir < 4 {
        (dir + 4 - (turns % 4)) % 4
    } else {
        dir
    }
}

fn rot_offset([x, y, z]: Tile, turns: usize) -> Tile {
    let [rx, ry] = rotate([x, y], turns);
    [rx, ry, z]
}

fn rotate_terrain(id: &str, turns: usize) -> String {
    let n = turns % 4;
    if n == 0 {
        return id.to_owned();
    }
    if id.starts_with("ants_") || id.starts_with("acid_ants_") {
        let mut best: Option<(usize, usize)> = None;
        for (mask, suffix) in LINES.iter().enumerate() {
            if id.ends_with(suffix) && best.map_or(true, |(_, len)| suffix.len() > len) {
                best = Some((mask, suffix.len()));
            }
        }
        if let Some((mask, len)) = best {
            let rotated = ((mask << n) | (mask >> (4 - n))) & 15;
            return format!("{}{}", &id[..id.len() - len], LINES[rotated]);
        }
    }
    if let Some((prefix, suffix)) = id.rsplit_once('_') {
        if let Some(first) = CARDINALS.iter().position(|&d| d == suffix) {
            return format!("{prefix}_{}", CARDINALS[(first + n) % 4]);
        }
    }
    id.to_owned()
}

#[derive(Clone, Debug)]
struct JoinSpec {
    id: String,
    available: bool,
    alternatives: Vec<String>,
}

impl JoinSpec {
    fn parse(v: &Value) -> Option<Self> {
        if let Some(s) = v.as_str() {
            return Some(Self {
                id: s.to_owned(),
                available: false,
                alternatives: Vec::new(),
            });
        }
        let id = v["id"].as_str()?.to_owned();
        let available = v["type"].as_str() == Some("available");
        let alternatives = v["alternatives"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        Some(Self {
            id,
            available,
            alternatives,
        })
    }

    fn matches(&self, target: &str) -> bool {
        self.id == target || self.alternatives.iter().any(|a| a == target)
    }
}

#[derive(Clone, Debug)]
struct PieceDef {
    terrain: String,
    joins: [Option<JoinSpec>; 6],
}

#[derive(Clone, Debug)]
struct ChunkPart<'a> {
    def: &'a PieceDef,
    offset: Tile,
}

#[derive(Clone, Debug)]
struct PhaseRule<'a> {
    parts: Vec<ChunkPart<'a>>,
    remaining: i32,
    weight: i32,
}

struct MutableSpec {
    opposites: BTreeMap<String, String>,
    pieces: BTreeMap<String, PieceDef>,
    root: String,
    rotate: bool,
}

impl MutableSpec {
    fn parse(row: &Value) -> Option<Self> {
        let mut opposites = BTreeMap::new();
        for entry in row["joins"].as_array()? {
            if let Some(s) = entry.as_str() {
                opposites.insert(s.to_owned(), s.to_owned());
            } else if let Some(id) = entry["id"].as_str() {
                let opp = entry["opposite"].as_str().unwrap_or(id);
                opposites.insert(id.to_owned(), opp.to_owned());
            }
        }
        let mut pieces = BTreeMap::new();
        for (key, val) in row["overmaps"].as_object()? {
            let Some(terrain) = val["overmap"].as_str() else {
                continue;
            };
            let joins = std::array::from_fn(|i| {
                let j = &val[DIR_KEYS[i]];
                (!j.is_null()).then(|| JoinSpec::parse(j)).flatten()
            });
            pieces.insert(
                key.clone(),
                PieceDef {
                    terrain: terrain.to_owned(),
                    joins,
                },
            );
        }
        let root = row["root"].as_str()?.to_owned();
        if !pieces.contains_key(&root) {
            return None;
        }
        Some(Self {
            opposites,
            pieces,
            root,
            rotate: row["rotate"].as_bool().unwrap_or(true),
        })
    }

    fn opposite<'a>(&'a self, join_id: &'a str) -> &'a str {
        self.opposites.get(join_id).map_or(join_id, String::as_str)
    }

    fn phase_rules<'a>(&'a self, phase: &Value, size: i32, rng: &mut Rng) -> Vec<PhaseRule<'a>> {
        let mut out = Vec::new();
        for rule in phase.as_array().into_iter().flatten() {
            let parts = if let Some(id) = rule["overmap"].as_str() {
                let Some(def) = self.pieces.get(id) else {
                    continue;
                };
                vec![ChunkPart {
                    def,
                    offset: [0; 3],
                }]
            } else if let Some(list) = rule["chunk"].as_array() {
                let Some(parts) = list
                    .iter()
                    .map(|item| {
                        let def = self.pieces.get(item["overmap"].as_str()?)?;
                        let pos = item["pos"].as_array()?;
                        let offset = [
                            pos.first()?.as_i64()? as i32,
                            pos.get(1)?.as_i64()? as i32,
                            pos.get(2)?.as_i64()? as i32,
                        ];
                        Some(ChunkPart { def, offset })
                    })
                    .collect::<Option<Vec<_>>>()
                else {
                    continue;
                };
                parts
            } else {
                continue;
            };
            if parts.is_empty() {
                continue;
            }
            let scale = if rule["scale"] == "size" { size } else { 1 };
            let remaining = if rule["max"].is_null() {
                i32::MAX
            } else {
                sample(&rule["max"], scale, rng)
            };
            let weight = rule["weight"].as_i64().map_or(1, |n| n.max(1) as i32);
            if remaining > 0 {
                out.push(PhaseRule {
                    parts,
                    remaining,
                    weight,
                });
            }
        }
        out
    }
}

fn can_place(grid: &Grid, occupied: &BTreeSet<Tile>, pos: Tile) -> bool {
    let [x, y, z] = pos;
    if !inside([x, y]) || !(-10..=10).contains(&z) {
        return false;
    }
    if occupied.contains(&pos) || grid.tiles.contains_key(&pos) {
        return false;
    }
    if z < 0 {
        grid.label(pos) == "empty_rock"
    } else if z == 0 {
        let land = grid.get([x, y]);
        !land.water() && !land.road()
    } else {
        true
    }
}

pub(super) fn supported_mutable(id: &str) -> bool {
    matches!(
        id,
        "Anthill" | "Acid Anthill" | "Mobile Home Park Mutable" | "stream_mutable" | "Farm Mutable"
    )
}

/// Expand every recorded mutable special root using a deterministic stream per
/// root so unrelated overmap RNG draws stay undisturbed.
pub(super) fn expand(grid: &mut Grid, sites: &Sites) {
    let roots = std::mem::take(&mut grid.mutable_roots);
    for (origin, root_turns, plan_id) in roots {
        let Some(row) = sites.special_data(&plan_id) else {
            continue;
        };
        let mut rng = Rng::new(rng_seed(
            grid.seed,
            0,
            &plan_id,
            [origin[0], origin[1], 0],
            7,
        ));
        expand_one(
            grid,
            row,
            &plan_id,
            [origin[0], origin[1], 0],
            root_turns,
            &mut rng,
        );
    }
}

fn expand_one(
    grid: &mut Grid,
    row: &Value,
    plan_id: &str,
    root_pos: Tile,
    root_turns: usize,
    rng: &mut Rng,
) {
    let Some(spec) = MutableSpec::parse(row) else {
        return;
    };
    let Some(phases) = row["phases"].as_array() else {
        return;
    };
    let size = if row["shared"]["size"].is_null() {
        1
    } else {
        sample(&row["shared"]["size"], 1, rng).clamp(1, 5)
    };
    let is_stream = plan_id == "stream_mutable";
    let mut occupied: BTreeSet<Tile> = BTreeSet::new();
    let mut unresolved: VecDeque<(Tile, usize, String)> = VecDeque::new();
    let mut open_by_edge: BTreeMap<(Tile, usize), String> = BTreeMap::new();

    let place_piece = |grid: &mut Grid,
                       occupied: &mut BTreeSet<Tile>,
                       unresolved: &mut VecDeque<(Tile, usize, String)>,
                       open_by_edge: &mut BTreeMap<(Tile, usize), String>,
                       pos: Tile,
                       def: &PieceDef,
                       turns: usize,
                       write_grid: bool| {
        occupied.insert(pos);
        if write_grid && !(pos[2] == 10 && def.terrain == "open_air") {
            let id = rotate_terrain(&def.terrain, turns);
            grid.put(pos, id);
        }
        for (orig_dir, join) in def.joins.iter().enumerate() {
            let Some(join) = join else { continue };
            let dir = rot_dir(orig_dir, turns);
            let neighbor = step(pos, dir);
            let back = opp_dir(dir);
            let opp = spec.opposite(&join.id);
            if let Some(existing) = open_by_edge.get(&(neighbor, back)) {
                if join.matches(existing) || existing == opp {
                    open_by_edge.remove(&(neighbor, back));
                    unresolved.retain(|(p, d, _)| !(*p == neighbor && *d == back));
                    continue;
                }
            }
            if !join.available
                && !occupied.contains(&neighbor)
                && !grid.tiles.contains_key(&neighbor)
            {
                unresolved.push_back((pos, dir, join.id.clone()));
                open_by_edge.insert((pos, dir), join.id.clone());
            } else if join.available && !occupied.contains(&neighbor) {
                open_by_edge.insert((pos, dir), join.id.clone());
            }
        }
    };

    let root_def = &spec.pieces[&spec.root];
    place_piece(
        grid,
        &mut occupied,
        &mut unresolved,
        &mut open_by_edge,
        root_pos,
        root_def,
        root_turns,
        false,
    );

    let mut placed_count = 0usize;
    let rot_limit = if spec.rotate { 4 } else { 1 };
    for (phase_idx, phase) in phases.iter().enumerate() {
        if unresolved.is_empty() || placed_count >= MAX_PLACEMENTS {
            break;
        }
        let mut rules = spec.phase_rules(phase, size, rng);
        let mut postponed = VecDeque::new();
        let phase_cap = if is_stream && phase_idx == 0 {
            STREAM_MAX_LEN
        } else {
            MAX_PLACEMENTS
        };
        let mut phase_placed = 0usize;
        while let Some((src, dir, join_id)) = unresolved.pop_front() {
            if placed_count >= MAX_PLACEMENTS || phase_placed >= phase_cap {
                postponed.push_back((src, dir, join_id));
                break;
            }
            if !open_by_edge.contains_key(&(src, dir)) {
                continue;
            }
            let target = step(src, dir);
            let need_dir = opp_dir(dir);
            let need_opp = spec.opposite(&join_id);
            if !can_place(grid, &occupied, target) {
                postponed.push_back((src, dir, join_id));
                continue;
            }
            let mut candidates: Vec<(usize, Tile, usize, i32)> = Vec::new();
            for (r_idx, rule) in rules.iter().enumerate() {
                if rule.remaining <= 0 {
                    continue;
                }
                let weight = rule.weight.min(rule.remaining).max(1);
                for turns in 0..rot_limit {
                    let orig_dir = unrot_dir(need_dir, turns);
                    for part in &rule.parts {
                        let Some(j) = part.def.joins[orig_dir].as_ref() else {
                            continue;
                        };
                        if !j.matches(need_opp) {
                            continue;
                        }
                        let off = rot_offset(part.offset, turns);
                        let anchor = [target[0] - off[0], target[1] - off[1], target[2] - off[2]];
                        let fits = rule.parts.iter().all(|p| {
                            let ro = rot_offset(p.offset, turns);
                            let at = [anchor[0] + ro[0], anchor[1] + ro[1], anchor[2] + ro[2]];
                            can_place(grid, &occupied, at)
                        });
                        if fits {
                            candidates.push((r_idx, anchor, turns, weight));
                        }
                    }
                }
            }
            let weights: Vec<i32> = candidates.iter().map(|c| c.3).collect();
            let Some(pick) = choose(&weights, rng) else {
                postponed.push_back((src, dir, join_id));
                continue;
            };
            let (r_idx, anchor, turns, _) = candidates[pick];
            let rule = &mut rules[r_idx];
            if rule.remaining != i32::MAX {
                rule.remaining -= 1;
            }
            open_by_edge.remove(&(src, dir));
            for part in &rule.parts {
                let ro = rot_offset(part.offset, turns);
                let at = [anchor[0] + ro[0], anchor[1] + ro[1], anchor[2] + ro[2]];
                place_piece(
                    grid,
                    &mut occupied,
                    &mut unresolved,
                    &mut open_by_edge,
                    at,
                    part.def,
                    turns,
                    true,
                );
            }
            placed_count += 1;
            phase_placed += 1;
        }
        unresolved.extend(postponed);
    }
    let _ = SIZE;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::checkout::data;

    /// Regular and acid anthills expand their `below_entrance` underground
    /// junction directly below the surface root when `codex_w2_b2` is enabled
    /// (`#476`), while pre-gate overmaps leave `empty_rock`.
    #[test]
    fn codex_476_anthills_expand_below_entrance_only_when_gated() {
        let sites = &data().geography().unwrap().sites;
        for (plan_name, surface, expected_prefix) in [
            ("Anthill", "anthill_north", "ants_"),
            ("Acid Anthill", "acid_anthill_north", "acid_ants_"),
        ] {
            let mut old = Grid::new(104, [0, 0]);
            sites.plan(plan_name).unwrap().put(&mut old, [60, 60], 0);
            super::super::underground::generate(&mut old, &mut Rng::new(104), sites);
            assert_eq!(old.label([60, 60, -1]), "empty_rock", "{plan_name}");

            let mut new = Grid::new(104, [0, 0]);
            new.codex_w2_b2 = true;
            sites.plan(plan_name).unwrap().put(&mut new, [60, 60], 0);
            new.mutable_roots.push(([60, 60], 0, plan_name.to_owned()));
            expand(&mut new, sites);
            assert_eq!(new.label([60, 60, 0]), surface);
            assert!(
                new.label([60, 60, -1]).starts_with(expected_prefix),
                "{plan_name}: got {}",
                new.label([60, 60, -1])
            );
            assert!(
                new.tiles.len() > 2,
                "{plan_name}: expected tunnel network beyond entrance, got {}",
                new.tiles.len()
            );
        }
    }

    /// Mobile home parks, streams, and mutable farms expand past their root
    /// tile when `codex_w2_b2` is enabled (`#479`), leaving pre-gate roots
    /// unexpanded.
    #[test]
    fn codex_479_surface_mutable_specials_expand_past_root() {
        let sites = &data().geography().unwrap().sites;
        for (plan_name, turns, adj_delta) in [
            ("Mobile Home Park Mutable", 0usize, [1, 0]),
            ("stream_mutable", 0usize, [0, 1]),
            ("Farm Mutable", 0usize, [0, 1]),
        ] {
            let mut old = Grid::new(42, [0, 0]);
            sites
                .plan(plan_name)
                .unwrap()
                .put(&mut old, [80, 80], turns);
            assert_eq!(old.tiles.len(), 1, "{plan_name}: pre-gate root only");

            let mut new = Grid::new(42, [0, 0]);
            new.codex_w2_b2 = true;
            sites
                .plan(plan_name)
                .unwrap()
                .put(&mut new, [80, 80], turns);
            new.mutable_roots
                .push(([80, 80], turns, plan_name.to_owned()));
            expand(&mut new, sites);
            let next = [80 + adj_delta[0], 80 + adj_delta[1], 0];
            assert!(
                new.tiles.contains_key(&next),
                "{plan_name}: expected continuation at {next:?}, got {:?}",
                new.tiles.keys().collect::<Vec<_>>()
            );
            assert!(new.tiles.len() >= 3, "{plan_name}: got {}", new.tiles.len());
        }
    }
}
