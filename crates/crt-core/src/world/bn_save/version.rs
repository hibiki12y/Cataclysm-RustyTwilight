//! Old BN saves. Every difference between a save version and the current one
//! is turned into the current form here, so the readers see one layout.
//!
//! BN's version branches (`savegame_loading_version`) and what CRT does:
//! - `< 11`: missing frames are added. BN says that it has no loader for such
//!   a save (`unserialize_master`), so CRT refuses it.
//! - `<= 20`: no error message for a missing scenario. Nothing to convert.
//! - `<= 23`: the selected missions of the survivor and of NPCs are list
//!   positions, and the missions have no `player_id`: [`save`], [`region`],
//!   [`master`].
//! - `< 25`: a vehicle gets steerable front wheels: [`submap`].
//! - `< 26`: the turn and the start of the cataclysm count 6 second turns:
//!   [`save`].
//! - `< 27`: so do the times of items: [`save`], [`region`], [`submap`].
//! - `< 29`: vehicle speeds are in other units: [`submap`].
//! - submap `< 30`: active furniture follows its tile:
//!   [`tile_follows_furniture`].
//!
//! `Character::load` and its neighbours also read members that old saves have
//! in place of the current ones: `hp_cur` arrays and positions relative to
//! the loaded area. BN takes them by their absence, and so does this module.
use super::super::gates;
use crate::{world::rules::Wave, Catalog};
use anyhow::{Context, Result};
use serde_json::{json, Map, Value};

const NEWEST: u8 = 30;
/// The oldest version for which BN has a loader.
const OLDEST: u8 = 11;
/// The oldest version that CRT read before it converted older ones.
const UNCONVERTED: u8 = 29;
/// Submaps of an overmap.
const OVERMAP: i64 = 360;

pub(super) fn oldest(wave: Option<Wave>) -> u8 {
    if wave.is_some_and(|wave| wave.reaches(gates::B_OLD_VERSIONS)) {
        OLDEST
    } else {
        UNCONVERTED
    }
}

pub(super) fn readable(wave: Option<Wave>, version: u8) -> bool {
    (oldest(wave)..=NEWEST).contains(&version)
}

/// Refuse a record that CRT cannot read, naming its version.
pub(super) fn check(version: i64, what: &str) -> Result<u8> {
    let oldest = oldest(Some(Wave::CURRENT));
    u8::try_from(version)
        .ok()
        .filter(|v| (oldest..=NEWEST).contains(v))
        .with_context(|| {
            format!("unsupported BN {what} version {version}; CRT reads {oldest} to {NEWEST}")
        })
}

/// The version of a `# version N` header line.
pub(super) fn header(line: &str, what: &str) -> Result<u8> {
    let number = line
        .trim_end()
        .strip_prefix("# version ")
        .with_context(|| format!("missing BN {what} version"))?;
    check(number.parse()?, what)
}

/// BN below submap version 30 stores wind turbines as `steady_consumer`, and
/// takes the tile of the current furniture instead.
pub(super) fn tile_follows_furniture(submap: u8) -> bool {
    submap < 30
}

fn converts() -> bool {
    oldest(Some(Wave::CURRENT)) == OLDEST
}

fn int(row: &Value, key: &str) -> Option<i64> {
    row.get(key).and_then(Value::as_i64)
}

/// A 6 second turn count as seconds.
fn seconds(row: &mut Map<String, Value>, key: &str) {
    if let Some(n) = row.get(key).and_then(Value::as_i64) {
        row.insert(key.into(), n.saturating_mul(6).into());
    }
}

/// `item::legacy_fast_forward_time`, for one item without its contents.
fn item_times(row: &mut Map<String, Value>) {
    if row.contains_key("typeid") {
        for key in ["bday", "rot", "last_rot_check"] {
            seconds(row, key);
        }
    }
}

/// Every item of a record. No other BN object with a `typeid` has these members.
fn all_item_times(value: &mut Value) {
    match value {
        Value::Array(rows) => rows.iter_mut().for_each(all_item_times),
        Value::Object(row) => {
            item_times(row);
            row.values_mut().for_each(all_item_times);
        }
        _ => {}
    }
}

/// BN before the `body` object keeps six health pools in two arrays.
fn health(actor: &mut Value) {
    const PARTS: [&str; 6] = ["head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"];
    let (Some(now), Some(max)) = (actor["hp_cur"].as_array(), actor["hp_max"].as_array()) else {
        return;
    };
    if now.len() != PARTS.len() || max.len() != PARTS.len() {
        return;
    }
    let body = PARTS
        .iter()
        .zip(now.iter().zip(max))
        .map(|(part, (now, max))| ((*part).to_owned(), json!({"hp_cur": now, "hp_max": max})))
        .collect::<Map<_, _>>();
    actor["body"] = body.into();
}

/// A creature of the loaded area without an absolute position: BN counts
/// `posx` and `posy` from the corner of that area.
fn place(actor: &mut Value, key: &str, [x, y, z]: [i64; 3]) {
    if actor.get(key).is_some() {
        return;
    }
    let (Some(dx), Some(dy)) = (int(actor, "posx"), int(actor, "posy")) else {
        return;
    };
    let z = int(actor, "posz").unwrap_or(z);
    actor[key] = json!([x.saturating_add(dx), y.saturating_add(dy), z]);
}

/// The `.sav` file of the survivor.
pub(super) fn save(root: &mut Value, version: u8) -> Result<()> {
    if !converts() || !root.is_object() {
        return Ok(());
    }
    if version < 26 {
        let root = root.as_object_mut().context("BN save body")?;
        seconds(root, "turn");
        seconds(root, "calendar_start");
    }
    if version < 27 {
        all_item_times(root);
    }
    let level = int(root, "levz").unwrap_or(0);
    let corner = int(root, "levx").zip(int(root, "levy")).map(|(x, y)| {
        let tile = |local: i64, overmap: &str| {
            int(root, overmap)
                .unwrap_or(0)
                .saturating_mul(OVERMAP)
                .saturating_add(local)
                .saturating_mul(12)
        };
        [tile(x, "om_x"), tile(y, "om_y"), level]
    });
    if let Some(player) = root.get_mut("player").filter(|p| p.is_object()) {
        if let Some(corner) = corner {
            place(player, "abs_pos", corner);
        }
        health(player);
        if version <= 23 {
            selected_mission(player);
        }
    }
    if let Some(corner) = corner {
        for list in ["active_monsters", "stair_monsters"] {
            if let Some(rows) = root.get_mut(list).and_then(Value::as_array_mut) {
                rows.iter_mut().for_each(|m| place(m, "pos_abs", corner));
            }
        }
    }
    Ok(())
}

/// BN 0.C stores a position in `active_missions`. A position outside the list
/// selects the last mission.
fn selected_mission(player: &mut Value) {
    let Some(index) = int(player, "active_mission") else {
        return;
    };
    let uid = player["active_missions"].as_array().and_then(|list| {
        usize::try_from(index)
            .ok()
            .and_then(|i| list.get(i))
            .or_else(|| list.last())
            .cloned()
    });
    player["active_mission"] = uid.unwrap_or_else(|| (-1).into());
}

/// An overmap file `o.X.Y`, which holds the NPCs.
pub(super) fn region(region: &mut Value, version: u8) {
    if !converts() {
        return;
    }
    if version < 27 {
        all_item_times(region);
    }
    let Some(npcs) = region.get_mut("npcs").and_then(Value::as_array_mut) else {
        return;
    };
    for npc in npcs.iter_mut().filter(|n| n.is_object()) {
        npc_position(npc);
        health(npc);
        if version <= 23 {
            // BN 0.C stores a position in `missions_assigned`.
            let chat = &mut npc["chatbin"];
            if let Some(index) = int(chat, "mission_selected") {
                let uid = usize::try_from(index)
                    .ok()
                    .and_then(|i| chat["missions_assigned"].get(i))
                    .cloned();
                chat["mission_selected"] = uid.unwrap_or_else(|| (-1).into());
            }
        }
    }
}

/// `npc::load` without `abs_pos`: the submap, and the square within it.
fn npc_position(npc: &mut Value) {
    if npc.get("abs_pos").is_some() {
        return;
    }
    let (Some(x), Some(y)) = (int(npc, "posx"), int(npc, "posy")) else {
        return;
    };
    let sm = match npc["submap_coords"].as_array().map(Vec::as_slice) {
        Some([a, b]) => a.as_i64().zip(b.as_i64()),
        _ => int(npc, "mapx").zip(int(npc, "mapy")).map(|(mx, my)| {
            let whole = |map: i64, overmap: &str, local: i64| {
                int(npc, overmap)
                    .unwrap_or(0)
                    .saturating_mul(OVERMAP)
                    .saturating_add(map)
                    .saturating_add(local.div_euclid(12))
            };
            (whole(mx, "omx", x), whole(my, "omy", y))
        }),
    };
    let Some((sx, sy)) = sm else {
        return;
    };
    let z = int(npc, "mapz")
        .or_else(|| int(npc, "omz"))
        .or_else(|| int(npc, "posz"))
        .unwrap_or(0);
    let square = |sm: i64, local: i64| sm.saturating_mul(12).saturating_add(local.rem_euclid(12));
    npc["abs_pos"] = json!([square(sx, x), square(sy, y), z]);
}

/// `master.gsav`. BN 0.C gives no mission a `player_id`, and sets it for the
/// active missions of the survivor when it loads them.
pub(super) fn master(master: &mut Value, version: u8, player: &Value) {
    if !converts() || version > 23 {
        return;
    }
    let (Some(active), Some(rows)) = (
        player["active_missions"].as_array().cloned(),
        master
            .get_mut("active_missions")
            .and_then(Value::as_array_mut),
    ) else {
        return;
    };
    for row in rows {
        if row.is_object() && active.contains(&row["uid"]) {
            row["player_id"] = player["id"].clone();
        }
    }
}

/// One submap. `world` is the version of the save and `own` of the submap.
pub(super) fn submap(submap: &mut Value, world: u8, own: u8, data: &Catalog) -> Result<()> {
    if !converts() {
        return Ok(());
    }
    if world < 27 {
        all_item_times(submap);
    } else if own < 27 {
        // BN moves only the lying items of such a submap, not their contents.
        if let Some(stacks) = submap.get_mut("items").and_then(Value::as_array_mut) {
            stacks
                .iter_mut()
                .filter_map(Value::as_array_mut)
                .flatten()
                .filter_map(Value::as_object_mut)
                .for_each(item_times);
        }
    }
    let Some(vehicles) = submap.get_mut("vehicles").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    for vehicle in vehicles {
        if world < 29 {
            for key in ["velocity", "cruise_velocity", "vertical_velocity"] {
                if let Some(n) = int(vehicle, key) {
                    vehicle[key] = ((n as f64 * 0.44704).round() as i64).into();
                }
            }
        }
        if world < 25 {
            steerable_wheels(vehicle, data)?;
        }
    }
    Ok(())
}

/// `vehicle::add_steerable_wheels`: without a steerable or tracked part, the
/// foremost wheels that have a steerable form take it.
fn steerable_wheels(vehicle: &mut Value, data: &Catalog) -> Result<()> {
    let catalog = data.vehicle_catalog()?;
    let Some(parts) = vehicle.get_mut("parts").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    let mut axle = i64::MIN;
    let mut wheels = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let Some((id, def)) = part["id"]
            .as_str()
            .and_then(|id| Some((id, catalog.parts().get(id)?)))
        else {
            continue;
        };
        if def.flags.contains("STEERABLE") || def.flags.contains("TRACKED") {
            return Ok(());
        }
        let x = int(part, "mount_dx").unwrap_or(0);
        let steerable = format!("{id}_steerable");
        if x >= axle && def.flags.contains("WHEEL") && catalog.parts().contains_key(&steerable) {
            if x != axle {
                wheels.clear();
                axle = x;
            }
            wheels.push((index, steerable));
        }
    }
    for (index, id) in wheels {
        parts[index]["id"] = id.into();
    }
    Ok(())
}
