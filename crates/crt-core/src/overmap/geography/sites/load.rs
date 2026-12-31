//! Resolve data in layer order. Terrain flags can be inherited from an
//! abstract ID, and a region can refer to buildings declared later.
use super::{Cell, Connection, Facing, Land, Plan, Resolved, DIRECTIONS, LINES};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub(in crate::overmap::geography) struct LandscapeRules {
    pub(in crate::overmap::geography) default_oter: String,
    pub(in crate::overmap::geography) river_scale: f64,
    pub(in crate::overmap::geography) noise_threshold_lake: f32,
    pub(in crate::overmap::geography) lake_size_min: i32,
    pub(in crate::overmap::geography) lake_depth: i32,
    pub(in crate::overmap::geography) noise_threshold_forest: f32,
    pub(in crate::overmap::geography) noise_threshold_forest_thick: f32,
    pub(in crate::overmap::geography) noise_threshold_swamp_adjacent_water: f32,
    pub(in crate::overmap::geography) noise_threshold_swamp_isolated: f32,
    pub(in crate::overmap::geography) floodplain_min: i32,
    pub(in crate::overmap::geography) floodplain_max: i32,
}

impl Default for LandscapeRules {
    fn default() -> Self {
        Self {
            default_oter: "field".to_owned(),
            river_scale: 1.0,
            noise_threshold_lake: 0.25,
            lake_size_min: 20,
            lake_depth: -5,
            noise_threshold_forest: 0.2,
            noise_threshold_forest_thick: 0.25,
            noise_threshold_swamp_adjacent_water: 0.3,
            noise_threshold_swamp_isolated: 0.6,
            floodplain_min: 3,
            floodplain_max: 15,
        }
    }
}

type Rows = BTreeMap<String, Value>;

const POOLS: [&str; 6] = [
    "houses",
    "urban_houses",
    "parks",
    "shops",
    "urban_shops",
    "finales",
];

#[derive(Debug, Default)]
pub(super) struct Source {
    buildings: Rows,
    order: Vec<String>,
    terrains: Rows,
    locations: Rows,
    city: BTreeMap<String, i32>,
    pub(super) isolated: Value,
    weights: BTreeMap<String, BTreeMap<String, u32>>,
    blacklist: BTreeSet<String>,
    whitelist: BTreeSet<String>,
    limit_to_whitelist: bool,
    landscape: LandscapeRules,
}

fn values(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn strings(v: &Value) -> impl Iterator<Item = &str> {
    v.as_str()
        .into_iter()
        .chain(values(v).filter_map(Value::as_str))
}

fn number(v: &Value) -> Option<i32> {
    v.as_i64()?.try_into().ok()
}

fn point(v: &Value) -> Option<[i32; 3]> {
    let [x, y, z] = v.as_array()?.as_slice() else {
        return None;
    };
    Some([number(x)?, number(y)?, number(z)?])
}

fn interval(v: &Value, fallback: [i32; 2]) -> [i32; 2] {
    let (Some(lo), Some(hi)) = (number(&v[0]), number(&v[1])) else {
        return fallback;
    };
    [lo, if hi < lo { i32::MAX } else { hi }]
}

/// Preserve the previous definition of a self-copy. This includes the
/// common mod override that changes only a special's occurrence interval.
fn insert(table: &mut Rows, id: &str, mut row: Value) {
    if row["copy-from"].as_str() == Some(id) {
        if let Some(old) = table.remove(id) {
            let previous = format!("\0{}:{id}", table.len());
            row["copy-from"] = Value::String(previous.clone());
            table.insert(previous, old);
        }
    }
    table.insert(id.to_owned(), row);
}

/// Walk child-to-parent without depending on declaration order. A bad
/// optional reference must not discard unrelated definitions.
fn lineage<'a>(rows: &'a Rows, id: &str) -> Vec<&'a Value> {
    let mut chain = Vec::<&Value>::new();
    let mut next = rows.get(id);
    while let Some(row) = next {
        if chain.iter().any(|&prior| std::ptr::eq::<Value>(prior, row)) {
            break;
        }
        chain.push(row);
        next = row["copy-from"]
            .as_str()
            .and_then(|parent| rows.get(parent));
    }
    chain
}

fn field<'a>(rows: &[&'a Value], key: &str) -> &'a Value {
    rows.iter().find_map(|r| r.get(key)).unwrap_or(&Value::Null)
}

fn names(rows: &[&Value], key: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for row in rows.iter().rev() {
        if let Some(list) = row.get(key) {
            out = strings(list).map(str::to_owned).collect();
        }
        out.extend(strings(&row["extend"][key]).map(str::to_owned));
        for name in strings(&row["delete"][key]) {
            out.remove(name);
        }
    }
    out
}

impl Source {
    pub(super) fn add(&mut self, row: &Value) {
        match row["type"].as_str() {
            Some("region_settings") if row["id"] == "default" => self.region(row),
            Some("region_overlay")
                if strings(&row["regions"]).any(|r| matches!(r, "all" | "default")) =>
            {
                self.region(row);
            }
            Some("overmap_terrain") => {
                // Omit mapgen payloads, text and symbols. A single row can
                // supply the same inherited flags to hundreds of OMT IDs.
                let mut flags = Value::Object(Default::default());
                for key in [
                    "copy-from",
                    "flags",
                    "extend",
                    "delete",
                    "abstract",
                    "spawns",
                ] {
                    if let Some(v) = row.get(key) {
                        flags[key] = v.clone();
                    }
                }
                for id in strings(&row["id"]).chain(strings(&row["abstract"])) {
                    insert(&mut self.terrains, id, flags.clone());
                }
            }
            Some("overmap_location") => {
                for id in strings(&row["id"]).chain(strings(&row["abstract"])) {
                    insert(&mut self.locations, id, row.clone());
                }
            }
            Some("city_building" | "overmap_special") => {
                for id in strings(&row["id"]).chain(strings(&row["abstract"])) {
                    if !self.buildings.contains_key(id) {
                        self.order.push(id.to_owned());
                    }
                    insert(&mut self.buildings, id, row.clone());
                }
            }
            _ => {}
        }
    }

    fn region(&mut self, row: &Value) {
        if let Some(oter) = row["default_oter"].as_str().filter(|s| !s.is_empty()) {
            self.landscape.default_oter = oter.to_owned();
        }
        if let Some(scale) = row["river_scale"]
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0)
        {
            self.landscape.river_scale = scale;
        }
        let non_neg_f32 = |obj: &serde_json::Map<String, Value>, key: &str, dst: &mut f32| {
            if let Some(n) = obj
                .get(key)
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite() && *n >= 0.0)
            {
                *dst = n as f32;
            }
        };
        if let Some(lake) = row["overmap_lake_settings"].as_object() {
            non_neg_f32(
                lake,
                "noise_threshold_lake",
                &mut self.landscape.noise_threshold_lake,
            );
            if let Some(n) = lake
                .get("lake_size_min")
                .and_then(number)
                .filter(|n| *n >= 0)
            {
                self.landscape.lake_size_min = n;
            }
            if let Some(n) = lake
                .get("lake_depth")
                .and_then(number)
                .filter(|n| (-10..=-1).contains(n))
            {
                self.landscape.lake_depth = n;
            }
        }
        if let Some(forest) = row["overmap_forest_settings"].as_object() {
            non_neg_f32(
                forest,
                "noise_threshold_forest",
                &mut self.landscape.noise_threshold_forest,
            );
            non_neg_f32(
                forest,
                "noise_threshold_forest_thick",
                &mut self.landscape.noise_threshold_forest_thick,
            );
            non_neg_f32(
                forest,
                "noise_threshold_swamp_adjacent_water",
                &mut self.landscape.noise_threshold_swamp_adjacent_water,
            );
            non_neg_f32(
                forest,
                "noise_threshold_swamp_isolated",
                &mut self.landscape.noise_threshold_swamp_isolated,
            );
            if let Some(n) = forest
                .get("river_floodplain_buffer_distance_min")
                .and_then(number)
                .filter(|n| *n >= 0)
            {
                self.landscape.floodplain_min = n;
            }
            if let Some(n) = forest
                .get("river_floodplain_buffer_distance_max")
                .and_then(number)
                .filter(|n| *n >= 0)
            {
                self.landscape.floodplain_max = n;
            }
        }
        if let Some(settings) = row["isolated_city"].as_object() {
            for (key, value) in settings {
                self.isolated[key] = value.clone();
            }
        }
        if let Some(city) = row["city"].as_object() {
            for (key, value) in city {
                if let Some(n) = number(value) {
                    self.city.insert(key.clone(), n);
                } else if POOLS.contains(&key.as_str()) {
                    let pool = self.weights.entry(key.clone()).or_default();
                    for (id, weight) in value.as_object().into_iter().flatten() {
                        if let Some(n) = number(weight) {
                            pool.insert(id.clone(), n.max(0) as u32);
                        }
                    }
                }
            }
        }
        let flags = &row["overmap_feature_flag_settings"];
        if flags["clear_blacklist"] == true {
            self.blacklist.clear();
        }
        if let Some(clear) = flags["clear_whitelist"].as_bool() {
            self.limit_to_whitelist = clear;
            if clear {
                self.whitelist.clear();
            }
        }
        self.blacklist
            .extend(strings(&flags["blacklist"]).map(str::to_owned));
        self.whitelist
            .extend(strings(&flags["whitelist"]).map(str::to_owned));
    }

    pub(super) fn special_data(&self, id: &str) -> Option<&Value> {
        lineage(&self.buildings, id)
            .into_iter()
            .find(|row| row.get("overmaps").is_some())
    }

    pub(super) fn city_param(&self, key: &str) -> i32 {
        self.city.get(key).copied().unwrap_or(match key {
            "city_size" | "city_spacing" => -1,
            "shop_radius" | "park_radius" => 30,
            "shop_sigma" | "apartment_sigma" => 20,
            "apartment_radius" => 80,
            "park_sigma" => 70,
            _ => 0,
        })
    }

    pub(super) fn resolve(&self) -> Resolved {
        let mut out = Resolved {
            landscape: Arc::new(self.landscape.clone()),
            ..Resolved::default()
        };
        let flags = self
            .terrains
            .keys()
            .filter(|id| !id.starts_with('\0'))
            .map(|id| {
                let rows = lineage(&self.terrains, id);
                let spawns = field(&rows, "spawns");
                if spawns.is_object() {
                    if let Ok(population) = serde_json::from_value(spawns.clone()) {
                        out.populations.insert(id.clone(), population);
                    }
                }
                let flags = names(&rows, "flags");
                if flags.contains("LINEAR") {
                    out.linear.insert(id.clone());
                }
                (id.as_str(), flags)
            })
            .collect::<BTreeMap<_, _>>();
        let resolve_locations = |field_oter: &str| {
            let terrain = [
                (Land::Field, field_oter),
                (Land::Forest, "forest"),
                (Land::Thick, "forest_thick"),
                (Land::Swamp, "forest_water"),
                (Land::Lake, "lake_surface"),
                (Land::Shore, "lake_shore"),
                (Land::River, "river_center"),
                (Land::River, "river"),
                (Land::Bridge, "bridge"),
                (Land::Road, "road"),
                (Land::Trail, "forest_trail"),
            ];
            let mut map = BTreeMap::new();
            for id in self.locations.keys().filter(|id| !id.starts_with('\0')) {
                let rows = lineage(&self.locations, id);
                let allowed = names(&rows, "terrains");
                let wanted = names(&rows, "flags");
                let lands = terrain
                    .into_iter()
                    .filter_map(|(land, name)| {
                        (allowed.contains(name)
                            || flags.get(name).is_some_and(|f| !wanted.is_disjoint(f)))
                        .then_some(land)
                    })
                    .collect();
                map.insert(id.clone(), lands);
            }
            map
        };
        out.locations = resolve_locations(self.landscape.default_oter.as_str());
        if self.landscape.default_oter != "field" {
            out.legacy_locations = Some(resolve_locations("field"));
        }
        for id in &self.order {
            let rows = lineage(&self.buildings, id);
            if rows[0].get("abstract").is_some() {
                continue;
            }
            let Some(mut plan) = self.assemble(id, &mut Vec::new()) else {
                continue;
            };
            for cell in &mut plan.cells {
                cell.facing = facing(&cell.id, &flags);
            }
            let dimensions = field(&rows, "dimensions");
            let primary =
                values(dimensions).next().is_none() || strings(dimensions).any(str::is_empty);
            if rows[0]["type"] == "overmap_special"
                && plan.occurrences[1] > 0
                && primary
                && plan.flags.is_disjoint(&self.blacklist)
                && ((!self.limit_to_whitelist && self.whitelist.is_empty())
                    || !plan.flags.is_disjoint(&self.whitelist))
            {
                out.specials.push(id.clone());
                out.starts.insert(id.clone());
            }
            out.plans.insert(id.clone(), plan);
        }
        for (name, entries) in &self.weights {
            let mut pool = super::Pool::default();
            let mut total = 0_u32;
            for (id, &weight) in entries {
                if weight == 0 {
                    continue;
                }
                if !out.plans.contains_key(id) {
                    let Some(terrain) = flags.get(id.as_str()) else {
                        continue;
                    };
                    if self.terrains[id].get("abstract").is_some() {
                        continue;
                    }
                    let mut plan = empty(id, true);
                    let (tile, facing) = if terrain.contains("NO_ROTATE") {
                        (id.clone(), Facing::Fixed)
                    } else if terrain.contains("LINEAR") {
                        (format!("{id}_isolated"), Facing::Line(0))
                    } else {
                        (format!("{id}_north"), Facing::Cardinal(0))
                    };
                    plan.cells.push(Cell {
                        at: [0; 3],
                        id: tile,
                        locations: vec!["land".into(), "swamp".into()],
                        facing,
                    });
                    out.plans.insert(id.clone(), plan);
                }
                let Some(end) = total.checked_add(weight) else {
                    continue;
                };
                // A pool cannot re-enable a blacklisted, disabled, or
                // other-dimension special that its region also names.
                if !self
                    .buildings
                    .get(id)
                    .is_some_and(|r| r["type"] == "overmap_special")
                {
                    out.starts.insert(id.clone());
                }
                total = end;
                pool.0.push((end, id.clone()));
            }
            if total > 0 {
                out.pools.insert(name.clone(), pool);
            }
        }
        out
    }

    /// A nested special's offsets are relative to its own origin. Compose
    /// them before rotation so every part uses the parent's orientation.
    fn assemble<'a>(&'a self, id: &'a str, path: &mut Vec<&'a str>) -> Option<Plan> {
        let rows = lineage(&self.buildings, id);
        let mut plan = read(id, &rows)?;
        path.push(id);
        for nested in values(field(&rows, "place_nested")) {
            let Some(child_id) = nested["special"].as_str() else {
                continue;
            };
            let Some(offset) = point(&nested["point"]) else {
                continue;
            };
            if path.contains(&child_id) || path.len() > 32 {
                continue;
            }
            if let Some(mut child) = self.assemble(child_id, path) {
                let shift = |p: &mut [i32; 3]| {
                    for (v, d) in p.iter_mut().zip(offset) {
                        *v += d;
                    }
                };
                for cell in child
                    .cells
                    .iter_mut()
                    .chain(child.checks.iter_mut().flatten())
                {
                    shift(&mut cell.at);
                }
                if plan.checks.is_some() || child.checks.is_some() {
                    plan.checks
                        .get_or_insert_with(|| plan.cells.clone())
                        .extend_from_slice(child.requirements());
                }
                for conn in &mut child.connections {
                    shift(&mut conn.at);
                    if let Some(from) = &mut conn.from {
                        shift(from);
                    }
                }
                plan.cells.extend(child.cells);
                plan.connections.extend(child.connections);
            }
        }
        path.pop();
        Some(plan)
    }
}

fn facing(id: &str, flags: &BTreeMap<&str, BTreeSet<String>>) -> Facing {
    if flags.get(id).is_some_and(|f| f.contains("NO_ROTATE")) {
        return Facing::Fixed;
    }
    if let Some((_, dir)) = id.rsplit_once('_') {
        if let Some(n) = DIRECTIONS.iter().position(|d| *d == dir) {
            return Facing::Cardinal(n);
        }
    }
    for (mask, suffix) in LINES.iter().enumerate() {
        if let Some(prefix) = id.strip_suffix(suffix) {
            if flags.get(prefix).is_some_and(|f| f.contains("LINEAR")) {
                return Facing::Line(mask);
            }
        }
    }
    Facing::Fixed
}

fn empty(id: &str, city: bool) -> Plan {
    let mut flags = BTreeSet::new();
    if city {
        flags.insert("ELECTRIC_GRID".to_owned());
    }
    Plan {
        id: id.to_owned(),
        cells: Vec::new(),
        connections: Vec::new(),
        flags,
        occurrences: [0, 0],
        city_distance: [0, i32::MAX],
        city_sizes: [0, i32::MAX],
        rotate: true,
        absolute: None,
        origin: None,
        checks: None,
    }
}

fn read(id: &str, rows: &[&Value]) -> Option<Plan> {
    let city = rows.first()?["type"] == "city_building";
    let mut plan = empty(id, city);
    plan.flags.extend(names(rows, "flags"));
    plan.rotate = field(rows, "rotate").as_bool().unwrap_or(true);
    plan.connections = values(field(rows, "connections"))
        .filter_map(connection)
        .collect();
    if !city {
        plan.occurrences = interval(field(rows, "occurrences"), plan.occurrences);
        plan.city_sizes = interval(field(rows, "city_sizes"), plan.city_sizes);
        plan.city_distance = interval(field(rows, "city_distance"), plan.city_distance);
        let origin = field(rows, "overmap_origin");
        plan.origin = if let Some(p) = point(origin) {
            Some([p, p])
        } else if let (Some(a), Some(b)) = (point(&origin["from"]), point(&origin["to"])) {
            Some(bounds(a, b))
        } else {
            None
        };
        if plan.flags.contains("ENDGAME") {
            plan.absolute = Some([0, 0]);
        } else {
            let absolute = field(rows, "absolute_spawn_loc");
            if absolute["do_absolute_spawn_loc"] != false {
                if let (Some(x), Some(y)) = (number(&absolute["x"]), number(&absolute["y"])) {
                    plan.absolute = Some([x, y]);
                }
            }
        }
    }
    let locations = names(rows, "locations").into_iter().collect::<Vec<_>>();
    let cell = |entry: &Value, at| -> Option<Cell> {
        let own = strings(&entry["locations"])
            .map(str::to_owned)
            .collect::<Vec<_>>();
        Some(Cell {
            at,
            id: entry["overmap"].as_str()?.to_owned(),
            locations: if own.is_empty() {
                locations.clone()
            } else {
                own
            },
            facing: Facing::Fixed,
        })
    };
    let maps = field(rows, "overmaps");
    if field(rows, "subtype") == "mutable" {
        // Only the root is a fixed terrain. The placement tests cover its
        // entire reserved area, including empty space for procedural joins.
        let root = &maps[field(rows, "root").as_str()?];
        plan.cells.push(cell(root, [0; 3])?);
        for (name, [x, y]) in DIRECTIONS.into_iter().zip(super::super::DIRS) {
            let conn = &root["connections"][name];
            if let Some(kind) = conn["connection"].as_str() {
                plan.connections.push(Connection {
                    at: [x, y, 0],
                    from: Some([0; 3]),
                    kind: kind.to_owned(),
                    existing: conn["existing"] == true,
                });
            }
        }
        let mut checks = Vec::new();
        let mut check = |at, list: &Value| {
            checks.push(Cell {
                at,
                id: String::new(),
                locations: strings(list).map(str::to_owned).collect(),
                facing: Facing::Fixed,
            });
        };
        for entry in values(field(rows, "check_for_locations")) {
            check(point(&entry[0])?, &entry[1]);
        }
        for area in values(field(rows, "check_for_locations_area")) {
            let [a, b] = bounds(point(&area["from"])?, point(&area["to"])?);
            if (0..3).any(|i| a[i].abs_diff(b[i]) >= super::super::SIZE as u32)
                || a[2] < -10
                || b[2] > 10
            {
                return None;
            }
            for x in a[0]..=b[0] {
                for y in a[1]..=b[1] {
                    for z in a[2]..=b[2] {
                        check([x, y, z], &area["type"]);
                    }
                }
            }
        }
        if !checks.is_empty() {
            plan.checks = Some(checks);
        }
    } else {
        for entry in values(maps) {
            let at = point(&entry["point"])?;
            plan.cells.push(cell(entry, at)?);
        }
    }
    (!plan.cells.is_empty()).then_some(plan)
}

fn bounds(a: [i32; 3], b: [i32; 3]) -> [[i32; 3]; 2] {
    [
        std::array::from_fn(|i| a[i].min(b[i])),
        std::array::from_fn(|i| a[i].max(b[i])),
    ]
}

fn connection(entry: &Value) -> Option<Connection> {
    let kind = match entry["connection"].as_str() {
        Some(name) => name,
        None => match entry["terrain"].as_str()? {
            "sewer" => "sewer_tunnel",
            "subway" => "subway_tunnel",
            "forest_trail" => "forest_trail",
            _ => "local_road",
        },
    };
    Some(Connection {
        at: point(&entry["point"])?,
        from: point(&entry["from"]),
        kind: kind.to_owned(),
        existing: entry["existing"] == true,
    })
}
