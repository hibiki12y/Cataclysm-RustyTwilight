//! Scenario-only variants for BN records whose optional placements cross
//! their declared bounds. Keep both the strict records and the original
//! weighted chunk lists intact for older worlds.
use super::{nested, Body, CodexTier, Extra, Index};
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// Only the branches leading to a repaired leaf need a second name.
fn scenario_chunk(id: &str) -> Option<String> {
    matches!(
        id,
        "NC_res_backyard_3X3"
            | "res_backyard_kayaks"
            | "convention_up_left_gunshow"
            | "convention_up_right_gunshow"
            | "convention_down_left_gunshow"
            | "convention_down_right_gunshow"
            | "radio_tower_wasp"
            | "stream_8x8_ll_01"
            | "lab_maintenance_3x3_NS_open"
            | "lab_spawn_7x7_wall_sw"
            | "lab_spawn_7x7_wall_nw"
            | "lab_spawn_7x7_sw_crossdoors_adapter"
            | "lab_spawn_7x7_nw_crossdoors_adapter"
            | "lab_spawn_7x7_crossdoors"
            | "lab_room_7x7_crossdoors"
            | "central_lab_destroyed_1x1"
            | "central_lab_layout_a_20x20"
            | "central_lab_layout_c_20x20"
            | "central_lab_mini_room_14x14"
            | "central_lab_miniboss_escaped_14x14"
            | "central_lab_reactor_meltdown_20x20"
    )
    .then(|| format!("\0scenario/{id}"))
}

fn placements<'a>(body: &'a mut Value, key: &str) -> impl Iterator<Item = &'a mut Value> {
    body.get_mut(key)
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
}

fn is_wave28_chunk(id: &str) -> bool {
    matches!(
        id,
        "convention_up_left_gunshow"
            | "convention_up_right_gunshow"
            | "convention_down_left_gunshow"
            | "convention_down_right_gunshow"
            | "radio_tower_wasp"
            | "stream_8x8_ll_01"
    )
}

fn codex_chunk(id: &str) -> Option<String> {
    matches!(
        id,
        "lab_16x1_bash" | "lab_mutagen_16x16_animal_pen" | "lab_mutagen_9x9_E"
    )
    .then(|| format!("\0codex/{id}"))
}

fn redirect_with(
    body: &mut Value,
    map: fn(&str) -> Option<String>,
    mut mark_wave28: impl FnMut(Option<&str>),
) -> bool {
    let mut redirected = false;
    let mut redirect = |key: Option<&str>, nest: &mut Value| {
        for chunk in placements(nest, "chunks") {
            let name = if chunk.is_array() {
                let Some(first) = chunk.get_mut(0) else {
                    continue;
                };
                first
            } else {
                chunk
            };
            if let Some(raw) = name.as_str() {
                if let Some(id) = map(raw) {
                    if is_wave28_chunk(raw) {
                        mark_wave28(key);
                    }
                    *name = Value::String(id);
                    redirected = true;
                }
            }
        }
    };
    for key in ["place_nested", "nested"] {
        match body.get_mut(key) {
            Some(Value::Array(rows)) => {
                for row in rows {
                    redirect(None, row);
                }
            }
            Some(Value::Object(symbols)) => {
                for (symbol, row) in symbols {
                    redirect(Some(symbol), row);
                }
            }
            _ => {}
        }
    }
    redirected
}

fn redirect_rooms_tagged(body: &mut Value) -> (bool, bool) {
    let mut wave28 = false;
    let changed = redirect_with(body, scenario_chunk, |_| wave28 = true);
    (changed, wave28)
}

/// A shared palette can supply rooms to just one floor of a building.
/// Keep the keys of the repaired rooms so other floors retain their maps.
pub(in crate::mapgen) fn redirect_palette_rooms(body: &mut Value) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    redirect_with(body, scenario_chunk, |key| {
        if let Some(key) = key {
            keys.insert(key.to_owned());
        }
    });
    keys
}

fn redirect_codex_rooms(body: &mut Value) -> bool {
    redirect_with(body, codex_chunk, |_| {})
}

/// Move the blows of `set` to the key that only a repaired chunk may have.
/// The strict reader refuses them, so that older worlds keep their ground.
fn allow_impacts(body: &mut Value) {
    let Some(set) = body.get_mut("set").and_then(Value::as_array_mut) else {
        return;
    };
    let (impacts, rest) = std::mem::take(set)
        .into_iter()
        .partition(|row| row["point"] == "bash");
    *set = rest;
    body[nested::IMPACTS] = Value::Array(impacts);
}

/// Move `point: "bash"` entries from `set` into `CODEX_IMPACTS`, which runs
/// after rows and furniture are painted.
fn allow_codex_impacts(body: &mut Value) {
    let Some(set) = body.get_mut("set").and_then(Value::as_array_mut) else {
        return;
    };
    let (impacts, rest) = std::mem::take(set)
        .into_iter()
        .partition(|row| row["point"] == "bash");
    *set = rest;
    if !impacts.is_empty() {
        body[nested::CODEX_IMPACTS] = Value::Array(impacts);
    }
}

fn replace_row_char(
    body: &mut Value,
    x: usize,
    y: usize,
    expected: char,
    replacement: char,
) -> bool {
    let Some(row) = body
        .get("rows")
        .and_then(Value::as_array)
        .and_then(|rows| rows.get(y))
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return false;
    };
    let mut chars: Vec<char> = row.chars().collect();
    if chars.get(x).copied() != Some(expected) {
        return false;
    }
    chars[x] = replacement;
    body["rows"][y] = Value::String(chars.into_iter().collect());
    true
}

/// BN's jmapgen_objects ignores a placement whose first coordinate is
/// already beyond the grid, even when it is part of a larger sibling map.
fn omit_outside(body: &mut Value, key: &str, axis: &str, limit: u64) {
    if let Some(rows) = body.get_mut(key).and_then(Value::as_array_mut) {
        rows.retain(|row| {
            let at = &row[axis];
            !at.as_u64()
                .or_else(|| at[0].as_u64())
                .is_some_and(|n| n >= limit)
        });
    }
}

impl Index {
    pub(in crate::mapgen::library) fn add_ruled_chunk(
        &mut self,
        id: &str,
        body: Body,
        weight: u32,
    ) {
        if let Some(alias) = scenario_chunk(id) {
            let mut copy = body.value();
            match id {
                "convention_up_left_gunshow"
                | "convention_up_right_gunshow"
                | "convention_down_left_gunshow"
                | "convention_down_right_gunshow"
                    if copy["mapgensize"] == json!([19, 19]) =>
                {
                    // Spawn range ends one tile past the 19×19 room.
                    for spawn in placements(&mut copy, "place_monsters") {
                        for axis in ["x", "y"] {
                            if spawn[axis] == json!([0, 19]) {
                                spawn[axis][1] = 18.into();
                            }
                        }
                    }
                }
                "radio_tower_wasp" if copy["mapgensize"] == json!([5, 5]) => {
                    // Spawn range ends one tile past the 5×5 room.
                    for spawn in placements(&mut copy, "place_monster") {
                        for axis in ["x", "y"] {
                            if spawn[axis] == json!([0, 5]) {
                                spawn[axis][1] = 4.into();
                            }
                        }
                    }
                }
                "stream_8x8_ll_01" if copy["mapgensize"] == json!([8, 8]) => {
                    // Spawn range ends one tile past the 8×8 chunk.
                    for spawn in placements(&mut copy, "place_monster") {
                        for axis in ["x", "y"] {
                            if spawn[axis] == json!([0, 8]) {
                                spawn[axis][1] = 7.into();
                            }
                        }
                    }
                }
                "res_backyard_kayaks" if copy["mapgensize"] == json!([3, 3]) => {
                    omit_outside(&mut copy, "place_loot", "y", 3);
                    omit_outside(&mut copy, "place_vehicles", "y", 3);
                }
                "lab_maintenance_3x3_NS_open" if copy["mapgensize"] == json!([3, 3]) => {
                    // The trash roll starts inside the room but ends one tile past it.
                    for loot in placements(&mut copy, "place_loot") {
                        for axis in ["x", "y"] {
                            if loot[axis] == json!([1, 3]) {
                                loot[axis][1] = 2.into();
                            }
                        }
                    }
                }
                "lab_room_7x7_crossdoors" => {
                    // At normal density each kennel roll already produces at most
                    // one pack. Keep its chance, pack size and all three positions.
                    for spawn in placements(&mut copy, "place_monster") {
                        if spawn["one_or_none"] == true && spawn.get("repeat").is_none() {
                            if let Some(row) = spawn.as_object_mut() {
                                row.remove("one_or_none");
                            }
                        }
                    }
                }
                _ => {
                    redirect_rooms_tagged(&mut copy);
                    allow_impacts(&mut copy);
                }
            }
            self.nested.add(&alias, Body::Value(copy), weight);
        }
        if let Some(alias) = codex_chunk(id) {
            let mut copy = body.value();
            redirect_rooms_tagged(&mut copy);
            redirect_codex_rooms(&mut copy);
            allow_codex_impacts(&mut copy);
            self.nested.add(&alias, Body::Value(copy), weight);
        }
        self.nested.add(id, body, weight);
    }

    /// Rewrite `"amount"` values exceeding `u16::MAX` to `"\0codex_amount"` (`#457`).
    fn rewrite_large_liquids(body: &mut Value) -> bool {
        let mut changed = false;
        let mut rewrite = |rule: &mut serde_json::Map<String, Value>| {
            let too_large = |v: &Value| match v {
                Value::Number(n) => n.as_u64().is_some_and(|x| x > u64::from(u16::MAX)),
                Value::Array(items) => items
                    .iter()
                    .any(|x| x.as_u64().is_some_and(|v| v > u64::from(u16::MAX))),
                _ => false,
            };
            if rule.get("amount").is_some_and(too_large) {
                if let Some(amount) = rule.remove("amount") {
                    rule.insert("\0codex_amount".into(), amount);
                    changed = true;
                }
            }
        };
        if let Some(entries) = body.get_mut("liquids").and_then(Value::as_object_mut) {
            for entry in entries.values_mut() {
                match entry {
                    Value::Object(rule) => rewrite(rule),
                    Value::Array(list) => {
                        for rule in list.iter_mut().filter_map(Value::as_object_mut) {
                            rewrite(rule);
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(list) = body.get_mut("place_liquids").and_then(Value::as_array_mut) {
            for rule in list.iter_mut().filter_map(Value::as_object_mut) {
                rewrite(rule);
            }
        }
        changed
    }

    /// Rewrite monster `"name"` fields to `"\0codex_name"` (`#458`).
    fn rewrite_monster_names(body: &mut Value) -> bool {
        let mut changed = false;
        let mut rewrite = |rule: &mut serde_json::Map<String, Value>| {
            if let Some(name) = rule.remove("name") {
                rule.insert("\0codex_name".into(), name);
                changed = true;
            }
        };
        if let Some(entries) = body.get_mut("monster").and_then(Value::as_object_mut) {
            for entry in entries.values_mut() {
                match entry {
                    Value::Object(rule) => rewrite(rule),
                    Value::Array(list) => {
                        for rule in list.iter_mut().filter_map(Value::as_object_mut) {
                            rewrite(rule);
                        }
                    }
                    _ => {}
                }
            }
        }
        for key in ["place_monster", "place_monsters"] {
            if let Some(list) = body.get_mut(key).and_then(Value::as_array_mut) {
                for rule in list.iter_mut().filter_map(Value::as_object_mut) {
                    rewrite(rule);
                }
            }
        }
        changed
    }

    /// Rewrite `"//"` comments in item placement rules to `"\0codex_comment"` (`#459`).
    fn rewrite_item_comments(body: &mut Value) -> bool {
        let mut changed = false;
        let mut rewrite = |rule: &mut serde_json::Map<String, Value>| {
            if let Some(comment) = rule.remove("//") {
                rule.insert("\0codex_comment".into(), comment);
                changed = true;
            }
        };
        if let Some(entries) = body.get_mut("items").and_then(Value::as_object_mut) {
            for entry in entries.values_mut() {
                match entry {
                    Value::Object(rule) => rewrite(rule),
                    Value::Array(list) => {
                        for rule in list.iter_mut().filter_map(Value::as_object_mut) {
                            rewrite(rule);
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(list) = body.get_mut("place_items").and_then(Value::as_array_mut) {
            for rule in list.iter_mut().filter_map(Value::as_object_mut) {
                rewrite(rule);
            }
        }
        changed
    }

    /// Repaired variants `(template, tier)` gated behind `W_CODEX_MAPGEN_FIXES`,
    /// `W_CODEX_MAPGEN_B2`, or `W_CODEX_MAPGEN_W2_B1` so earlier saves stay intact.
    pub(super) fn codex_template(
        &self,
        entry: &Extra,
        catalog: &crate::Catalog,
    ) -> Option<(nested::Template, CodexTier)> {
        if self.nested.mode() != nested::Mode::Ruled {
            return None;
        }
        let first = entry.locations.first()?.0.as_str();
        let mut body = entry.body.value();
        let mut tier = CodexTier::B1;
        let changed = match first {
            // #428: drop placements wholly outside the map grid.
            "retirement_community_27" => {
                omit_outside(&mut body, "place_monster", "y", entry.size.1.into());
                true
            }
            "p_resort_1nw" => {
                omit_outside(&mut body, "place_items", "x", entry.size.0.into());
                true
            }
            "p_resort_pm" => {
                omit_outside(&mut body, "place_signs", "y", entry.size.1.into());
                true
            }
            // #429: read symbol-keyed graffiti without unlocking it pre-gate.
            "vending_park_1" => {
                if let Some(graffiti) = body.as_object_mut()?.remove("graffiti") {
                    body["\0codex_graffiti"] = graffiti;
                    true
                } else {
                    false
                }
            }
            // #430: apply `set` `point: "bash"` damage after painting rows.
            "cabin_aban1" | "car_corner_aban1" | "dirtplaza_aban1" => {
                allow_codex_impacts(&mut body);
                true
            }
            // #431: apply `place_rubble` after painting rows and furniture.
            "cabin_1" => {
                if let Some(rubble) = body.as_object_mut()?.remove("place_rubble") {
                    body[nested::CODEX_RUBBLE] = rubble;
                    true
                } else {
                    false
                }
            }
            // #434: match `urban_35_8` down stair at (19, 2) with an up stair.
            "urban_35_4" => replace_row_char(&mut body, 19, 2, 'c', '>'),
            // #424: remove dead-end down stair on `silo_finale` bottom floor.
            "silo_finale" => replace_row_char(&mut body, 19, 22, '>', '.'),
            // #448: route mutagen lab sections to repaired bash chunks.
            "lab_2x2_MUT_tier_1_NW"
            | "lab_2x2_MUT_tier_2_NW_final_flr"
            | "lab_2x2_MUT_tier_2_SE"
            | "lab_2x2_MUT_tier_2_SW" => {
                let (r1, _) = redirect_rooms_tagged(&mut body);
                let r2 = redirect_codex_rooms(&mut body);
                r1 || r2
            }
            // #449: replace `spawn_location` switch with its weighted distribution.
            "lab_security_z0N" | "lab_security_z0S" => {
                tier = CodexTier::B2;
                let dist = if first == "lab_security_z0N" {
                    json!({ "distribution": [ [ "id_science", 1 ], [ "null", 2 ] ] })
                } else {
                    json!({ "distribution": [ [ "id_science", 2 ], [ "null", 1 ] ] })
                };
                let rule = body
                    .get_mut("item")?
                    .get_mut("s")?
                    .get_mut(0)?
                    .as_object_mut()?;
                rule.insert("item".into(), dist);
                body.as_object_mut()?.remove("parameters");
                true
            }
            // #457: accept > 65535 JP-8 liquid range on military airfield ground.
            "mil_airfield_0_0" => {
                tier = CodexTier::W2B1;
                Self::rewrite_large_liquids(&mut body)
            }
            // #458: accept named monsters on both floors of St. John's dairy farm.
            "farm_dairy_twd_1" | "farm_dairy_twd_second_floor_3" => {
                tier = CodexTier::W2B1;
                Self::rewrite_monster_names(&mut body)
            }
            // #459: ignore `"//"` comments in Collective Center bookcase item rules.
            "collective_center_6" | "collective_center_11" => {
                tier = CodexTier::W2B1;
                Self::rewrite_item_comments(&mut body)
            }
            // #474: remove dead-end down stairs above sewage pipe & concrete wall in carrier 4b.
            "aircraft_carrier_1a" => {
                tier = CodexTier::W2B1;
                let a = replace_row_char(&mut body, 42, 72, '<', ';');
                let b = replace_row_char(&mut body, 42, 73, '<', ';');
                a || b
            }
            // #486: replace cupboard at (12, 15) with down stair matching basement `urban_38_2`.
            "urban_38_4" => {
                tier = CodexTier::W2B1;
                replace_row_char(&mut body, 12, 15, 'u', '<')
            }
            _ => false,
        };
        if !changed {
            return None;
        }
        let spec = nested::Template::read_as(body, Some(entry.size), nested::Mode::Ruled)?;
        let known = super::Known::at_load(catalog);
        (spec.size() == entry.size && self.nested.supports(known, &spec)).then_some((spec, tier))
    }

    /// Only scenario_record reads special variants from the ruled index.
    pub(super) fn scenario_template(&self, entry: &Extra) -> Option<(nested::Template, bool)> {
        if self.nested.mode() != nested::Mode::Ruled {
            return None;
        }
        let mut body = entry.body.value();
        let (mut changed, wave28) = redirect_rooms_tagged(&mut body);
        if entry.locations.first()?.0 == "mall_a_19" {
            omit_outside(&mut body, "place_monster", "x", entry.size.0.into());
            changed = true;
        }
        // BN still reads the deprecated "add" before "place_item". Several
        // lots, including the car showroom, use it for ordinary appliances.
        let row = body.as_object_mut()?;
        if let Some(Value::Array(mut old)) = row.remove("add") {
            if let Some(current) = row.remove("place_item") {
                old.extend(current.as_array()?.iter().cloned());
            }
            row.insert("place_item".into(), Value::Array(old));
            changed = true;
        }
        if !changed {
            return None;
        }
        Some((
            nested::Template::read_as(body, Some(entry.size), nested::Mode::Ruled)?,
            wave28,
        ))
    }
}
