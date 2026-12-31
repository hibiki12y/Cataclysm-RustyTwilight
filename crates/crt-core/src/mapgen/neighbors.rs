//! What lies around the section that a map record draws, and the conditions on nested maps
//! that ask for it (`jmapgen_nested` in `src/mapgen/mapgen.cpp`). `Neighbors` stores world
//! directions; [`Neighbors::rotated`] maps them into the frame of a rotated record, as in BN
//! (`mapgendata::mapgendata`: `t_nesw[dir] = omap.ter(over + displace(dir).rotate(rotation))`).

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{Map, Value};

use super::weights::{weighted_ids, Weighted};

/// The eight directions in BN's `t_nesw` order, then above and below.
const DIRECTIONS: [&str; 10] = [
    "north",
    "east",
    "south",
    "west",
    "north_east",
    "south_east",
    "south_west",
    "north_west",
    "above",
    "below",
];

/// The place of each direction in a grid of sections, in the order of [`DIRECTIONS`].
const STEPS: [(i32, i32); 8] = [
    (0, -1),
    (1, 0),
    (0, 1),
    (-1, 0),
    (1, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
];

/// The overmap terrain around one section. An unknown neighbor matches no condition, so a
/// nested map with a condition then draws its `else_chunks`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Neighbors {
    terrain: [Option<String>; 10],
    /// The overmap connections of the four cardinal neighbors that lead back here.
    connections: [BTreeSet<String>; 4],
}

impl Neighbors {
    /// Name the terrain toward `direction`, a BN name such as `north_east` or `above`.
    /// An unknown name changes nothing.
    pub fn set(&mut self, direction: &str, id: impl Into<String>) {
        if let Some(at) = DIRECTIONS.iter().position(|&d| d == direction) {
            self.terrain[at] = Some(id.into());
        }
    }

    pub fn with(mut self, direction: &str, id: impl Into<String>) -> Self {
        self.set(direction, id);
        self
    }

    /// The neighbor toward a cardinal direction has the connection and it leads back here.
    pub fn connect(&mut self, direction: &str, connection: impl Into<String>) {
        if let Some(at) = DIRECTIONS[..4].iter().position(|&d| d == direction) {
            self.connections[at].insert(connection.into());
        }
    }

    /// Rotate cardinal and diagonal neighbors into the frame of an unrotated
    /// map record that will later be turned clockwise by `turns` quarter-turns.
    pub(super) fn rotated(&self, turns: u16) -> Self {
        let turns = usize::from(turns % 4);
        if turns == 0 {
            return self.clone();
        }
        let mut out = self.clone();
        for i in 0..4 {
            out.terrain[i] = self.terrain[(i + turns) % 4].clone();
            out.terrain[4 + i] = self.terrain[4 + (i + turns) % 4].clone();
            out.connections[i] = self.connections[(i + turns) % 4].clone();
        }
        out
    }

    /// The terrain toward an index of BN's `t_nesw`.
    pub(super) fn toward(&self, index: usize) -> Option<&str> {
        self.terrain.get(index)?.as_deref()
    }

    /// The neighbors of one section of a grid of `om_terrain` ids. The grid itself names
    /// its members; `outer` answers for the sections beyond it.
    pub(super) fn in_grid(&self, grid: &BTreeMap<(i32, i32), &str>, at: (i32, i32)) -> Self {
        let mut around = self.clone();
        for (index, (dx, dy)) in STEPS.into_iter().enumerate() {
            if let Some(id) = grid.get(&(at.0 + dx, at.1 + dy)) {
                around.terrain[index] = Some((*id).to_owned());
            }
        }
        around
    }
}

/// One id or a list, as BN's `get_tags` reads it.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(super) enum Tags {
    One(String),
    Many(Vec<String>),
}

impl Tags {
    fn values(&self) -> &[String] {
        match self {
            Self::One(id) => std::slice::from_ref(id),
            Self::Many(ids) => ids,
        }
    }
}

pub(super) type Directed = BTreeMap<String, Tags>;

/// The three checks of BN. All named directions must match one of their entries.
#[cfg(test)]
pub(super) fn matches(
    around: &Neighbors,
    terrain: Option<&Directed>,
    connections: Option<&Directed>,
    joins: Option<&Directed>,
) -> bool {
    matches_with(around, terrain, connections, joins, false)
}

/// Like [`matches`], optionally inferring `subway_tunnel` connections from
/// neighboring subway terrain IDs whose exits point back here (`#462`).
pub(super) fn matches_with(
    around: &Neighbors,
    terrain: Option<&Directed>,
    connections: Option<&Directed>,
    joins: Option<&Directed>,
    infer_subway: bool,
) -> bool {
    let named = |rules: Option<&Directed>, test: &dyn Fn(usize, &str) -> bool| {
        rules.into_iter().flatten().all(|(direction, tags)| {
            // BN reads only its own direction names and skips an empty list.
            let at = DIRECTIONS.iter().position(|&d| d == direction);
            let known =
                at.is_some() || direction.starts_with("above_") || direction.starts_with("below_");
            !known
                || tags.values().is_empty()
                || at.is_some_and(|at| tags.values().iter().any(|tag| test(at, tag)))
        })
    };
    // `ot_match_type::contains`: the id of the neighbor holds the text.
    named(terrain, &|at, tag| {
        around.toward(at).is_some_and(|id| id.contains(tag))
    }) && named(connections, &|at, tag| {
        around
            .connections
            .get(at)
            .is_some_and(|set| set.contains(tag))
            || (infer_subway
                && at < 4
                && tag == "subway_tunnel"
                && around
                    .toward(at)
                    .and_then(super::MapLibrary::subway_exits)
                    .is_some_and(|exits| exits[(at + 2) % 4]))
    })
    // A join belongs to a mutable special. CRT builds none, so no join is there.
    && named(joins, &|_, _| false)
}

/// The neighbors of the sections of one map: those of its grid and those outside.
#[derive(Debug)]
pub(super) struct Around<'a> {
    outer: &'a Neighbors,
    /// The `om_terrain` id of each section of the record.
    grid: BTreeMap<(i32, i32), &'a str>,
}

impl<'a> Around<'a> {
    pub(super) fn new(outer: &'a Neighbors, grid: BTreeMap<(i32, i32), &'a str>) -> Self {
        Self { outer, grid }
    }

    pub(super) fn section(&self, at: (i32, i32)) -> Neighbors {
        self.outer.in_grid(&self.grid, at)
    }
}

/// The `neighbors`, `connections`, `joins` and `else_chunks` of one nested placement.
#[derive(Debug, Default)]
pub(super) struct Condition {
    neighbors: Option<Directed>,
    connections: Option<Directed>,
    joins: Option<Directed>,
    otherwise: Option<Weighted<String>>,
}

impl Condition {
    /// Take the condition out of a placement. None means that it cannot be read; the inner
    /// None that there is none. A placement with only `else_chunks` gets empty `chunks`.
    pub(super) fn take(rule: &mut Map<String, Value>) -> Option<Option<Self>> {
        const KEYS: [&str; 4] = ["neighbors", "connections", "joins", "else_chunks"];
        if !KEYS.iter().any(|&key| rule.contains_key(key)) {
            return Some(None);
        }
        let mut directed = |key| match rule.remove(key) {
            Some(value) => serde_json::from_value(value).ok().map(Some),
            None => Some(None),
        };
        let neighbors = directed("neighbors")?;
        let connections = directed("connections")?;
        let joins = directed("joins")?;
        let otherwise = match rule.remove("else_chunks") {
            Some(mut chunks) => {
                if let Some(list) = chunks.as_array_mut() {
                    list.retain(|c| !matches!(c.as_array(), Some(p) if p.len() == 2 && p[1] == 0));
                }
                if chunks.as_array().is_some_and(Vec::is_empty) {
                    None
                } else {
                    Some(weighted_ids(chunks).ok()?)
                }
            }
            None => None,
        };
        rule.entry("chunks")
            .or_insert_with(|| serde_json::json!(["null"]));
        Some(Some(Self {
            neighbors,
            connections,
            joins,
            otherwise,
        }))
    }

    pub(super) fn otherwise(&self) -> Option<impl Iterator<Item = &String>> {
        self.otherwise.as_ref().map(Weighted::values)
    }

    /// The list to place from: `chunks` if the condition holds, else `else_chunks`.
    pub(super) fn select<'a>(
        &'a self,
        around: &Neighbors,
        chunks: &'a Weighted<String>,
        infer_subway: bool,
    ) -> Option<&'a Weighted<String>> {
        let holds = matches_with(
            around,
            self.neighbors.as_ref(),
            self.connections.as_ref(),
            self.joins.as_ref(),
            infer_subway,
        );
        if holds {
            Some(chunks)
        } else {
            self.otherwise.as_ref()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(text: &str) -> Directed {
        serde_json::from_str(text).unwrap()
    }

    /// What: every named direction must match one entry as a part of the neighbor's id. Why:
    /// BN's `neighbor_oter_check` uses `ot_match_type::contains` and joins the directions with
    /// "and". How: a lab to the north and a road to the east, then each way to fail.
    #[test]
    fn all_named_directions_must_match() {
        let around = Neighbors::default()
            .with("north", "lab_stairs_north")
            .with("east", "road_ns");
        let test = |text| matches(&around, Some(&rules(text)), None, None);
        assert!(test(r#"{"north":"lab"}"#));
        assert!(test(r#"{"north":["anthill","lab"],"east":"road"}"#));
        assert!(!test(r#"{"north":"lab","east":"lab"}"#));
        // An unknown neighbor never matches, an unknown key is not BN's and is skipped.
        assert!(!test(r#"{"south":"lab"}"#));
        assert!(!test(r#"{"above_north":"lab"}"#));
        assert!(test(r#"{"//":"a comment"}"#));
        assert!(matches(&Neighbors::default(), None, None, None));
    }

    /// Checks: `Neighbors::rotated` maps world directions into the frame of an
    /// unrotated map record turned clockwise by `turns` quarter-turns, while
    /// preserving `above` and `below`.
    #[test]
    fn rotated_maps_world_directions_into_record_frame() {
        let mut around = Neighbors::default()
            .with("north", "n")
            .with("east", "e")
            .with("south", "s")
            .with("west", "w")
            .with("north_east", "ne")
            .with("south_east", "se")
            .with("south_west", "sw")
            .with("north_west", "nw")
            .with("above", "up")
            .with("below", "dn");
        around.connect("south", "road");
        let r3 = around.rotated(3);
        assert_eq!(r3.toward(0), Some("w"));
        assert_eq!(r3.toward(1), Some("n"));
        assert_eq!(r3.toward(2), Some("e"));
        assert_eq!(r3.toward(3), Some("s"));
        assert_eq!(r3.toward(4), Some("nw"));
        assert_eq!(r3.toward(8), Some("up"));
        assert_eq!(r3.toward(9), Some("dn"));
        assert!(r3.connections[3].contains("road"));
        assert!(!r3.connections[2].contains("road"));
    }

    /// What: a connection needs the neighbor to lead back, a join never exists here. Why: BN
    /// asks `connection->has` and `has_connection(opposite)`. How: one connection to the west.
    #[test]
    fn connections_need_the_way_back() {
        let mut around = Neighbors::default();
        around.connect("west", "subway_tunnel");
        let test = |text| matches(&around, None, Some(&rules(text)), None);
        assert!(test(r#"{"west":"subway_tunnel"}"#));
        assert!(!test(r#"{"east":"subway_tunnel"}"#));
        let joins = rules(r#"{"west":"tunnel"}"#);
        assert!(!matches(&around, None, None, Some(&joins)));
    }

    /// What: the members of a grid are each other's neighbors and the rest comes from the
    /// outside. Why: CRT paints a whole `om_terrain` grid at once, BN one section at a time.
    /// How: a 2×1 grid with an outer neighbor to the north.
    #[test]
    fn a_grid_names_its_own_members() {
        let grid = BTreeMap::from([((0, 0), "motel_1"), ((1, 0), "motel_2")]);
        let outer = Neighbors::default().with("north", "road_ns");
        let left = outer.in_grid(&grid, (0, 0));
        assert_eq!(left.toward(1), Some("motel_2"));
        assert_eq!(left.toward(0), Some("road_ns"));
        assert_eq!(outer.in_grid(&grid, (1, 0)).toward(3), Some("motel_1"));
    }
}
