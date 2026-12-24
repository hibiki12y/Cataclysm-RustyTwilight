//! BN `game.mapgen_functions` and the hook `on_make_mapgen_factory_list`.
//!
//! CRT runs no Lua mapgen: a mapgen function gets neither BN's `mapgendata`
//! nor its map. The list of the functions of all mods is made once, when the
//! session starts, and names what their scripts need and CRT lacks.

use super::{dispatch, registry::Calls, Program};
use crate::catalog::mods::lua::checked;
use anyhow::{Context, Result};
use mlua::{Error, Lua, MetaMethod, Table, UserData, UserDataMethods, Value, Variadic};
use std::collections::BTreeSet;

const HOOK: &str = "on_make_mapgen_factory_list";
/// The longest list of names on one message line.
const LINE: usize = 400;

/// The methods of BN's `mapgendata` (`src/catalua_bindings_mapgen.cpp`).
const DATA: &[&str] = &[
    "above",
    "below",
    "east",
    "fill_groundcover",
    "generate",
    "get_nesw",
    "get_rot_suffix",
    "get_rotation",
    "id",
    "neast",
    "nest",
    "north",
    "nwest",
    "seast",
    "set_dir",
    "south",
    "swest",
    "west",
    "zlevel",
];

/// The methods of BN's `MapgenConstructor` (`src/catalua_bindings_map.cpp`)
/// that CRT has on no map. `get_vehicles` and `replace_vehicle` are not here:
/// `on_mapgen_postprocess` has them.
const MAP: &[&str] = &[
    "add_field_at",
    "add_item",
    "clear_items_at",
    "create_corpse_at",
    "create_item_at",
    "destroy",
    "draw_fill_background",
    "erase_furn_var_at",
    "erase_ter_var_at",
    "get_furn_at",
    "get_furn_var_at",
    "get_furn_vars_table_at",
    "get_items_at",
    "get_items_in_radius",
    "get_map_size",
    "get_map_size_in_submaps",
    "get_temperature",
    "get_ter_at",
    "get_ter_var_at",
    "get_ter_vars_table_at",
    "get_trap_at",
    "has_flag_at",
    "has_furn_flag_at",
    "has_furn_var_at",
    "has_ter_flag_at",
    "has_ter_var_at",
    "make_rubble",
    "place_items",
    "place_npc",
    "place_spawns",
    "points_in_radius",
    "remove_field_at",
    "remove_trap_at",
    "rotate",
    "set_furn_at",
    "set_furn_var_at",
    "set_temperature",
    "set_ter_at",
    "set_ter_var_at",
    "set_trap_at",
];

/// BN's `params.results`, the mapgen ids in use.
struct Ids(BTreeSet<String>);
impl UserData for Ids {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::Len, |_, ids, ()| Ok(ids.0.len()));
        // BN scripts call `insert(position, id)`; a set ignores the position.
        m.add_method_mut("insert", |_, ids, args: Variadic<Value>| {
            match args.last() {
                Some(Value::String(id)) if ids.0.len() < 4096 => {
                    let id = id.to_str()?;
                    if id.len() > 128 {
                        return Err(Error::runtime("invalid mapgen id"));
                    }
                    ids.0.insert(id.to_owned());
                    Ok(())
                }
                _ => Err(Error::runtime("invalid mapgen id")),
            }
        });
    }
}

/// Make the list of mapgen functions and return the lines for the player.
/// An older campaign does not hear the hook and gets no line.
pub(super) fn factory_list(programs: &[Program], calls: &Calls) -> Vec<String> {
    let mut lines = vec![];
    if !calls.hears(HOOK) {
        return lines;
    }
    let mut ids = BTreeSet::new();
    for program in programs.iter().filter(|p| !p.trap_module()) {
        if let Err(e) = read(program, &mut ids, &mut lines) {
            let text: String = format!("{e:#}")
                .chars()
                .take(512)
                .filter(|c| !c.is_control())
                .collect();
            lines.push(format!("Lua: {text}"));
        }
    }
    lines
}

/// Add the functions and hook of one mod.
fn read(program: &Program, ids: &mut BTreeSet<String>, lines: &mut Vec<String>) -> Result<()> {
    let id = &program.id;
    let lua = program.start()?;
    let game: Table = checked(lua.globals().raw_get("game"))?;
    let functions: Table = checked(game.raw_get("mapgen_functions"))?;
    let mut names = BTreeSet::new();
    for pair in functions.pairs::<Value, Value>() {
        if let (Value::String(name), Value::Function(_)) = checked(pair)? {
            names.insert(name.to_string_lossy().chars().take(128).collect::<String>());
        }
    }
    if !names.is_empty() {
        let mut missing = BTreeSet::new();
        for (_, text) in &program.scripts {
            checked(scan(&lua, text, &mut missing))?;
        }
        list(
            lines,
            &format!("Lua: {id}: CRT does not run these mapgen functions:"),
            &names,
        );
        list(
            lines,
            &format!("Lua: {id}: mapgen API that CRT lacks:"),
            &missing,
        );
    }
    if program.hooks.contains(HOOK) {
        let log: Table = checked(lua.named_registry_value("crt.log"))?;
        for index in (1..=log.raw_len()).rev() {
            checked(log.raw_set(index, Value::Nil))?;
        }
        let params = checked(lua.create_table())?;
        let results = checked(lua.create_userdata(Ids(std::mem::take(ids))))?;
        checked(params.raw_set("results", results.clone()))?;
        let ran = checked(dispatch(&lua, HOOK, params));
        *ids = std::mem::take(&mut checked(results.borrow_mut::<Ids>())?.0);
        ran.with_context(|| format!("{id} {HOOK}"))?;
        for line in log.sequence_values::<String>() {
            lines.push(format!("{id}: {}", checked(line)?));
        }
    }
    Ok(())
}

/// Write all names after `heading`, on as many lines as they need.
fn list(lines: &mut Vec<String>, heading: &str, names: &BTreeSet<String>) {
    let mut row = String::new();
    for name in names {
        if !row.is_empty() && row.len() + name.len() > LINE {
            lines.push(format!("{heading} {row}"));
            row.clear();
        }
        if !row.is_empty() {
            row.push_str(", ");
        }
        row.push_str(name);
    }
    if !row.is_empty() {
        lines.push(format!("{heading} {row}"));
    }
}

/// The names and punctuation of a script, without comments and strings.
fn tokens(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    // The end of a long bracket `[==[ ... ]==]` that starts at `at`.
    let long = |at: usize| {
        let level = bytes[at..]
            .strip_prefix(b"[")?
            .iter()
            .take_while(|&&b| b == b'=')
            .count();
        (bytes.get(at + level + 1) == Some(&b'[')).then(|| {
            let close = format!("]{}]", "=".repeat(level));
            text[at + level + 2..]
                .find(&close)
                .map_or(bytes.len(), |n| at + level + 2 + n + close.len())
        })
    };
    let mut found = vec![];
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if bytes[i..].starts_with(b"--") {
            i = long(i + 2).unwrap_or_else(|| text[i..].find('\n').map_or(bytes.len(), |n| i + n));
        } else if let Some(end) = long(i) {
            i = end;
        } else if b == b'"' || b == b'\'' {
            i += 1;
            while i < bytes.len() && bytes[i] != b && bytes[i] != b'\n' {
                i += if bytes[i] == b'\\' { 2 } else { 1 };
            }
            i += 1;
        } else if word(b) || b == b'.' || b == b':' {
            let start = i;
            let same = |c: u8| if word(b) { word(c) } else { c == b };
            while i < bytes.len() && same(bytes[i]) {
                i += 1;
            }
            found.push(&text[start..i]);
        } else {
            if b == b'(' {
                found.push("(");
            } else if !b.is_ascii_whitespace() {
                found.push("");
            }
            i += 1;
        }
    }
    found
}

/// Add each call of `text` that a mapgen function could not make in CRT.
fn scan(lua: &Lua, text: &str, missing: &mut BTreeSet<String>) -> mlua::Result<()> {
    let tokens = tokens(text);
    for (i, call) in tokens.windows(3).enumerate() {
        let &[separator, name, "("] = call else {
            continue;
        };
        if separator == ":" {
            if DATA.contains(&name) {
                missing.insert(format!("data:{name}"));
            } else if MAP.contains(&name) {
                missing.insert(format!("map:{name}"));
            }
            continue;
        }
        let Some(root) = i.checked_sub(1).map(|i| tokens[i]) else {
            continue;
        };
        if separator != "." || (i >= 2 && tokens[i - 2] == ".") {
            continue;
        }
        if root == "map" && name == "is_ot_match" {
            missing.insert("map.is_ot_match".into());
            continue;
        }
        // BN's constructors have capital names, as its global libraries.
        let global = matches!(root, "gapi" | "gdebug" | "locale")
            || root.starts_with(|c: char| c.is_ascii_uppercase());
        if !global || tokens.windows(2).any(|w| w == ["local", root]) {
            continue;
        }
        let known = match lua.globals().raw_get::<_, Value>(root)? {
            Value::Nil => false,
            Value::Table(table) => !matches!(table.raw_get::<_, Value>(name)?, Value::Nil),
            _ => true,
        };
        if !known {
            missing.insert(format!("{root}.{name}"));
        }
    }
    Ok(())
}
