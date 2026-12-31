//! Grow the variable underground parts of laboratories and mines from
//! the roots stamped by their surface specials. Existing floors are fixed.

use super::{
    inside,
    rng::Rng,
    sites::{base, Plan, Sites},
    Grid, TerrainTarget, Tile, DIRS, SIZE,
};
use serde_json::Value;
use std::collections::BTreeSet;

fn below([x, y, z]: Tile) -> Tile {
    [x, y, z - 1]
}

fn adjacent([x, y, z]: Tile, dir: usize) -> Tile {
    let [dx, dy] = DIRS[dir];
    [x + dx, y + dy, z]
}

fn rock(grid: &Grid, at: Tile) -> bool {
    inside([at[0], at[1]])
        && (-10..0).contains(&at[2])
        && !grid.tiles.contains_key(&at)
        && grid.label(at) == "empty_rock"
}

fn terrain<'a>(row: &'a Value, part: &str) -> Option<&'a str> {
    row["overmaps"][part]["overmap"].as_str()
}

fn root(id: &str, z: i32, codex_w2_b1: bool) -> Option<&'static str> {
    match (id, z) {
        ("lab_core", ..=-1) => Some("lab_basement"),
        ("ice_lab_stairs", 0) => Some("Ice Lab"),
        ("empty_rock", -1) => Some("mine_tunnel"),
        ("slimepit_down", 0) if codex_w2_b1 => Some("Slime Pit"),
        _ => None,
    }
}

pub(super) fn generate(grid: &mut Grid, rng: &mut Rng, sites: &Sites) {
    let origins = grid
        .tiles
        .iter()
        .filter_map(|(&p, id)| root(id, p[2], grid.codex_w2_b1).map(|_| p))
        .collect::<Vec<_>>();
    extend(grid, rng, sites, origins);
    if grid.codex_w2_b2 {
        super::mutable::expand(grid, sites);
    }
}

/// BN includes every possible terrain of nested mutable specials in a
/// starting-location search, including rooms absent from the fixed plan.
pub(super) fn can_generate(plan: &Plan, target: &TerrainTarget, sites: &Sites) -> bool {
    plan.cells
        .iter()
        .filter_map(|cell| {
            let [x, y, z] = cell.at;
            let name = root(&cell.id, z, false)?;
            (name != "mine_tunnel"
                || plan
                    .cells
                    .iter()
                    .any(|c| c.at == [x, y, 0] && base(&c.id) == "mine_entrance_parking"))
            .then_some(name)
        })
        .any(|name| {
            sites
                .special_data(name)
                .and_then(|row| row["overmaps"].as_object())
                .is_some_and(|parts| {
                    parts
                        .values()
                        .filter_map(|part| part["overmap"].as_str())
                        .any(|id| target.matches(id))
                })
        })
}

pub(super) fn extend(
    grid: &mut Grid,
    rng: &mut Rng,
    sites: &Sites,
    origins: impl IntoIterator<Item = Tile>,
) {
    let mut roots = Vec::new();
    for at in origins {
        let [x, y, z] = at;
        let Some(name) = root(grid.label(at), z, grid.codex_w2_b1) else {
            continue;
        };
        if name == "mine_tunnel" && base(grid.label([x, y, 0])) != "mine_entrance_parking" {
            continue;
        }
        // A completed laboratory contains many more cores than the
        // original plan. They must never become independent new roots.
        if name == "lab_basement"
            && (z < -1 && grid.label([x, y, z + 1]) == "lab_stairs"
                || (0..4).any(|d| {
                    matches!(
                        grid.label(adjacent(at, d)),
                        "lab"
                            | "lab_stairs"
                            | "lab_filler"
                            | "lab_finale"
                            | "lab_train_depot"
                            | "lab_escape_entrance"
                    )
                }))
        {
            continue;
        }
        roots.push((at, name));
    }
    for (at, name) in roots {
        let Some(row) = sites.special_data(name) else {
            continue;
        };
        match name {
            "mine_tunnel" => mine(grid, rng, row, below(at)),
            "Ice Lab" => {
                if let Some(core) = terrain(row, "ice_lab_core").filter(|_| rock(grid, below(at))) {
                    grid.put(below(at), core.into());
                    laboratory(grid, rng, row, below(at));
                }
            }
            "Slime Pit" => slime_pit(grid, rng, row, below(at)),
            _ => laboratory(grid, rng, row, at),
        }
    }
}

/// The stand-alone hidden staircase has a mapgen but no special that
/// creates it. Only an explicit start may link it to a real house basement.
pub(super) fn hidden_lab(grid: &mut Grid, rng: &mut Rng, sites: &Sites) -> bool {
    if !sites.start_plans().any(|plan| plan.id == "Lab") {
        return false;
    }
    let Some(row) = sites.special_data("lab_basement") else {
        return false;
    };
    let Some(core) = terrain(row, "lab_core") else {
        return false;
    };
    let mut lots = Vec::new();
    for (&p, id) in &grid.tiles {
        let [x, y, z] = p;
        if z != -1 || !base(grid.label([x, y, 0])).starts_with("house_") || !rock(grid, below(p)) {
            continue;
        }
        let id = base(id);
        if id == "basement" || id.starts_with("house_") && id.ends_with("_basement") {
            lots.push((id != "basement", p));
        }
    }
    rng.shuffle(&mut lots);
    let Some((_, p)) = lots.into_iter().min_by_key(|&(custom, _)| custom) else {
        return false;
    };
    grid.put(p, "basement_hidden_lab_stairs".into());
    grid.put(below(p), core.into());
    laboratory(grid, rng, row, below(p));
    true
}

/// A fixed or uniform amount scales directly. A chance gives at most one
/// placement and a Poisson rule scales the mean, as in BN int_distribution.
pub(super) fn sample(dist: &Value, scale: i32, rng: &mut Rng) -> i32 {
    if let Some(n) = dist.as_i64() {
        return (n as i32).saturating_mul(scale);
    }
    if let (Some(lo), Some(hi)) = (dist[0].as_i64(), dist[1].as_i64()) {
        return rng.int(
            (lo as i32).saturating_mul(scale),
            (hi as i32).saturating_mul(scale),
        );
    }
    if let Some(p) = dist["chance"].as_f64() {
        return i32::from(rng.float(0.0, 1.0) <= p * f64::from(scale));
    }
    if let Some(mean) = dist["poisson"].as_f64() {
        // The installed mine and lab rules have means from 2 to 16. The
        // sum of independent Poisson draws is Poisson with the summed mean.
        let mut remaining = (mean * f64::from(scale)).min(f64::from(10 * SIZE * SIZE));
        let mut count = 0;
        while remaining > 0.0 {
            let chunk = remaining.min(10.0);
            let limit = (-chunk).exp();
            let mut product = rng.float(0.0, 1.0);
            while product > limit {
                count += 1;
                product *= rng.float(0.0, 1.0);
            }
            remaining -= chunk;
        }
        return count;
    }
    i32::MAX
}

pub(super) fn choose(weights: &[i32], rng: &mut Rng) -> Option<usize> {
    let total = weights.iter().map(|&n| n.max(0) as usize).sum::<usize>();
    if total == 0 {
        return None;
    }
    let mut slot = rng.index(total);
    weights.iter().position(|&n| {
        let weight = n.max(0) as usize;
        if slot < weight {
            return true;
        }
        slot -= weight;
        false
    })
}

const SIDES: [&str; 4] = ["north", "east", "south", "west"];

struct Part<'a> {
    offset: Tile,
    id: &'a str,
    joins: [Option<&'a str>; 4],
}

impl<'a> Part<'a> {
    fn read(row: &'a Value, id: &str, offset: Tile) -> Option<Self> {
        let part = &row["overmaps"][id];
        let joins = SIDES.map(|dir| part[dir]["type"].as_str());
        Some(Self {
            offset,
            id: part["overmap"].as_str()?,
            joins,
        })
    }

    fn at(&self, origin: Tile) -> Tile {
        std::array::from_fn(|i| self.offset[i] + origin[i])
    }
}

/// The escape entrance and its cells form one north-facing pair. Each
/// downward staircase likewise owns the core directly below it.
struct Rule<'a> {
    parts: Vec<Part<'a>>,
    remaining: i32,
    weight: i32,
    z: &'a Value,
}

impl<'a> Rule<'a> {
    fn read(row: &'a Value, rule: &'a Value, size: i32, rng: &mut Rng) -> Option<Self> {
        let parts = if let Some(id) = rule["overmap"].as_str() {
            vec![Part::read(row, id, [0; 3])?]
        } else {
            rule["chunk"]
                .as_array()?
                .iter()
                .map(|part| {
                    let pos = &part["pos"];
                    let offset = [
                        pos[0].as_i64()? as i32,
                        pos[1].as_i64()? as i32,
                        pos[2].as_i64()? as i32,
                    ];
                    Part::read(row, part["overmap"].as_str()?, offset)
                })
                .collect::<Option<Vec<_>>>()?
        };
        let scale = if rule["scale"] == "size" { size } else { 1 };
        (!parts.is_empty()).then(|| Self {
            parts,
            remaining: sample(&rule["max"], scale, rng),
            weight: rule["weight"].as_i64().map_or(i32::MAX, |n| n as i32),
            z: &rule["z"],
        })
    }

    fn allows_level(&self, z: i32, bottom: i32) -> bool {
        let z = i64::from(z);
        match self.z {
            Value::Null => true,
            Value::Number(n) => n.as_i64() == Some(z),
            Value::String(s) => s == "bottom" && z <= i64::from(bottom),
            Value::Array(a) if a.len() == 2 => {
                a[0].as_i64().is_some_and(|min| min <= z)
                    && a[1].as_i64().is_some_and(|max| max >= z)
            }
            _ => false,
        }
    }
}

struct Lab {
    bottom: i32,
    rooms: BTreeSet<Tile>,
    blocked: BTreeSet<Tile>,
    frontier: Vec<Tile>,
}

impl Lab {
    fn weight(&self, grid: &Grid, at: Tile, rule: &Rule<'_>) -> i32 {
        if rule.remaining <= 0 || !rule.allows_level(at[2], self.bottom) {
            return 0;
        }
        for part in &rule.parts {
            let p = part.at(at);
            if self.blocked.contains(&p) || !rock(grid, p) {
                return 0;
            }
            for (dir, join) in part.joins.iter().enumerate() {
                if *join == Some("reject") && self.rooms.contains(&adjacent(p, dir)) {
                    return 0;
                }
            }
        }
        rule.remaining.min(rule.weight)
    }

    fn add(&mut self, grid: &mut Grid, part: &Part<'_>, at: Tile) {
        let p = part.at(at);
        grid.put(p, part.id.into());
        self.bottom = self.bottom.min(p[2]);
        self.rooms.insert(p);
        for (dir, join) in part.joins.iter().enumerate() {
            let next = adjacent(p, dir);
            match *join {
                Some("reject") => {
                    self.blocked.insert(next);
                }
                Some("optional") if rock(grid, next) => self.frontier.push(next),
                _ => {}
            }
        }
    }
}

fn laboratory(grid: &mut Grid, rng: &mut Rng, row: &Value, root: Tile) {
    let Some(phases) = row["phases"].as_array() else {
        return;
    };
    let size = sample(&row["shared"]["size"], 1, rng);
    let mut lab = Lab {
        bottom: root[2],
        rooms: BTreeSet::from([root]),
        blocked: BTreeSet::new(),
        frontier: (0..4).map(|d| adjacent(root, d)).collect(),
    };
    // Ice Lab's first phase joins the core to its surface staircase. The
    // root of lab_basement is already that core.
    for phase in phases.iter().skip(usize::from(row["root"] == "surface")) {
        let mut rules: Vec<_> = phase
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|rule| Rule::read(row, rule, size, rng))
            .collect();
        let mut postponed = Vec::new();
        while !lab.frontier.is_empty() && rules.iter().any(|r| r.remaining > 0) {
            let i = rng.index(lab.frontier.len());
            let at = lab.frontier.swap_remove(i);
            if !rock(grid, at) || lab.blocked.contains(&at) {
                continue;
            }
            let weights: Vec<_> = rules.iter().map(|r| lab.weight(grid, at, r)).collect();
            let Some(i) = choose(&weights, rng) else {
                postponed.push(at);
                continue;
            };
            let rule = &mut rules[i];
            rule.remaining -= 1;
            for part in &rule.parts {
                lab.add(grid, part, at);
            }
        }
        lab.frontier.extend(postponed);
    }
}

/// Each mine piece has a mandatory entry and a single continuation. A
/// descent joins the next floor before any more horizontal pieces are drawn.
fn mine(grid: &mut Grid, rng: &mut Rng, row: &Value, mut at: Tile) {
    let Some(phase) = row["phases"][0].as_array() else {
        return;
    };
    let kinds = ["straight_tunnel", "corner", "stairs_down"];
    let mut left = kinds.map(|kind| {
        phase
            .iter()
            .find(|rule| rule["overmap"] == kind)
            .map_or(0, |rule| sample(&rule["max"], 1, rng))
    });
    let mut heading = None;
    while rock(grid, at) {
        let Some(dir) = heading else {
            let exits: Vec<_> = (0..4).filter(|&d| rock(grid, adjacent(at, d))).collect();
            let part = if exits.is_empty() {
                "fallback"
            } else {
                "stairs_up"
            };
            let Some(tile) = terrain(row, part) else {
                break;
            };
            grid.put(at, tile.into());
            if exits.is_empty() {
                break;
            }
            let dir = exits[rng.index(exits.len())];
            at = adjacent(at, dir);
            heading = Some(dir);
            continue;
        };
        let turns: Vec<_> = [(dir + 1) % 4, (dir + 3) % 4]
            .into_iter()
            .filter(|&d| rock(grid, adjacent(at, d)))
            .collect();
        let weights = [
            if rock(grid, adjacent(at, dir)) {
                left[0]
            } else {
                0
            },
            if !turns.is_empty() { left[1] } else { 0 },
            if rock(grid, below(at)) { left[2] } else { 0 },
        ];
        let Some(i) = choose(&weights, rng) else {
            if let Some(id) = terrain(row, "finale") {
                grid.put(at, id.into());
            }
            break;
        };
        let Some(tile) = terrain(row, kinds[i]) else {
            break;
        };
        grid.put(at, tile.into());
        left[i] -= 1;
        heading = match i {
            0 => Some(dir),
            1 => Some(turns[rng.index(turns.len())]),
            _ => None,
        };
        at = heading.map_or_else(|| below(at), |d| adjacent(at, d));
    }
}

/// Expand the `Slime Pit` mutable special from `below(root)` (`#471`),
/// placing a `slimepit` chamber directly below the entrance slope plus
/// bounded neighboring slime chambers from `phases[1]`.
fn slime_pit(grid: &mut Grid, rng: &mut Rng, row: &Value, start: Tile) {
    if !rock(grid, start) {
        return;
    }
    let Some(chamber) = terrain(row, "slimepit") else {
        return;
    };
    grid.put(start, chamber.into());
    let size = sample(&row["shared"]["size"], 1, rng);
    let mut rooms = row["phases"][1]
        .as_array()
        .and_then(|phase| phase.iter().find(|r| r["overmap"] == "slimepit"))
        .map_or(0, |rule| sample(&rule["max"], size, rng));
    let mut frontier: Vec<Tile> = (0..4).map(|d| adjacent(start, d)).collect();
    while !frontier.is_empty() && rooms > 0 {
        let i = rng.index(frontier.len());
        let at = frontier.swap_remove(i);
        if !rock(grid, at) {
            continue;
        }
        grid.put(at, chamber.into());
        rooms -= 1;
        for d in 0..4 {
            let next = adjacent(at, d);
            if rock(grid, next) {
                frontier.push(next);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::checkout::data;
    use serde_json::json;

    /// Follow corridors and the descending stairs from each real BN plan.
    /// Even the deepest start must belong to the connected layout.
    #[test]
    fn laboratories_and_mines_reach_their_lower_floors() {
        let sites = &data().geography().unwrap().sites;
        let mut cells = 0;
        for seed in [42, 1, 66] {
            let mut grid = Grid::new(seed, [0, 0]);
            let mut rng = Rng::new(seed as u32);
            for (name, at) in [
                ("Lab", [30, 30]),
                ("Ice Lab", [140, 140]),
                ("Mine Entrance", [90, 90]),
            ] {
                sites.plan(name).unwrap().put(&mut grid, at, 0);
            }
            generate(&mut grid, &mut rng, sites);
            for id in [
                "lab",
                "lab_finale",
                "ice_lab",
                "ice_lab_finale",
                "mine_finale",
            ] {
                assert!(
                    grid.tiles.values().any(|t| t == id),
                    "missing {id} for {seed}"
                );
            }

            let mut todo = vec![[30, 30, 0], [140, 140, 0], [90, 90, -2]];
            let mut seen = BTreeSet::new();
            while let Some(p) = todo.pop() {
                if !seen.insert(p) {
                    continue;
                }
                let next = match grid.label(p) {
                    "lab_stairs" => Some("lab_core"),
                    "ice_lab_stairs" => Some("ice_lab_core"),
                    "mine_down" => Some("mine"),
                    "lab_escape_cells" => {
                        cells += 1;
                        assert!((-10..=-4).contains(&p[2]));
                        assert_eq!(grid.label(adjacent(p, 2)), "lab_escape_entrance");
                        None
                    }
                    _ => None,
                };
                if let Some(expected) = next {
                    assert_eq!(grid.label(below(p)), expected);
                    todo.push(below(p));
                }
                for d in 0..4 {
                    let q = adjacent(p, d);
                    if grid.tiles.contains_key(&q) {
                        todo.push(q);
                    }
                }
            }
            for (&p, id) in &grid.tiles {
                if id.starts_with("lab")
                    || id.starts_with("ice_lab")
                    || matches!(id.as_str(), "mine" | "mine_down" | "mine_finale")
                {
                    assert!(seen.contains(&p), "isolated {id} at {p:?} for {seed}");
                }
            }
            let layout = grid.tiles.clone();
            generate(&mut grid, &mut rng, sites);
            assert_eq!(
                grid.tiles, layout,
                "a repeat pass changed a completed floor"
            );
        }
        assert!(cells > 0);
    }

    /// A late special has to grow its own variable floors immediately.
    /// An unrelated core in the same overmap must stay untouched.
    #[test]
    fn a_missing_mine_start_expands_only_the_new_plan() {
        use super::super::{specials, City, Land};
        let sites = &data().geography().unwrap().sites;
        let mut grid = Grid::new(42, [0, 0]);
        grid.cities.push(City {
            at: [90, 90],
            size: 8,
        });
        grid.set([90, 90], Land::Road);
        grid.put([1, 1, -1], "lab_core".into());
        let target = |name: &str| {
            serde_json::from_value::<TerrainTarget>(json!({"name":name,"matching":"EXACT"}))
                .unwrap()
        };
        let plan = sites.plan("Mine Entrance").unwrap();
        assert!(can_generate(plan, &target("mine_finale"), sites));
        assert!(!can_generate(plan, &target("lab_finale"), sites));
        for (plan, id) in [
            ("Lab", "lab_finale"),
            ("Ice Lab", "ice_lab_finale"),
            ("Lab", "lab_escape_cells"),
        ] {
            assert!(can_generate(sites.plan(plan).unwrap(), &target(id), sites));
        }
        assert!(specials::place(&mut grid, &mut Rng::new(42), plan, sites));
        assert!(grid.tiles.values().any(|t| t == "mine_finale"));
        assert_eq!(
            grid.tiles.values().filter(|t| t.starts_with("lab")).count(),
            1
        );
    }

    /// Select a house with a free lower floor for the hidden staircase.
    /// A neighboring house over an existing sewer must keep its old basement.
    #[test]
    fn a_hidden_lab_preserves_occupied_lower_floors() {
        let sites = &data().geography().unwrap().sites;
        let mut grid = Grid::new(42, [0, 0]);
        let mut rng = Rng::new(42);
        sites.plan("house_31").unwrap().put(&mut grid, [30, 30], 0);
        grid.put([30, 30, -2], "sewer_ew".into());
        assert!(!hidden_lab(&mut grid, &mut rng, sites));
        sites.plan("house_32").unwrap().put(&mut grid, [60, 60], 1);
        assert!(hidden_lab(&mut grid, &mut rng, sites));
        assert_eq!(grid.label([30, 30, -1]), "basement");
        assert_eq!(grid.label([30, 30, -2]), "sewer_ew");
        assert_eq!(grid.label([60, 60, -1]), "basement_hidden_lab_stairs");
        assert_eq!(grid.label([60, 60, -2]), "lab_core");
        assert!(grid.tiles.values().any(|t| t == "lab"));
    }

    /// `Slime Pit` expands to a `slimepit` floor beneath `slimepit_down` when
    /// `codex_w2_b1` (`W_CODEX_MAPGEN_W2_B1`) is enabled (`#471`), while
    /// pre-gate overmaps keep `empty_rock`.
    #[test]
    fn codex_471_slime_pit_expands_b1_only_when_gated() {
        let sites = &data().geography().unwrap().sites;
        let mut old_grid = Grid::new(42, [0, 0]);
        sites
            .plan("Slime Pit")
            .unwrap()
            .put(&mut old_grid, [50, 50], 0);
        generate(&mut old_grid, &mut Rng::new(42), sites);
        assert_eq!(old_grid.label([50, 50, -1]), "empty_rock");

        let mut new_grid = Grid::new(42, [0, 0]);
        new_grid.codex_w2_b1 = true;
        sites
            .plan("Slime Pit")
            .unwrap()
            .put(&mut new_grid, [50, 50], 0);
        generate(&mut new_grid, &mut Rng::new(42), sites);
        assert_eq!(new_grid.label([50, 50, -1]), "slimepit");
    }
}
