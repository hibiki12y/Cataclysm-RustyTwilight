//! Monster examine menu hooks (`on_try_monster_interaction`,
//! `on_monster_get_examine_menu_entries`, `on_monster_examine_menu_entry`),
//! matching BN `src/monexamine.cpp`.
//!
//! Strictly gated via `Hook::since(..., gates::ROBOT_MENU_HOOKS)` in `events.rs`.
//! Errors in any hook leave `Session::storage` and world state unchanged.

use super::{checked, skills::line, Session};
use anyhow::{ensure, Context, Result};
use mlua::{Function, Lua, Table, Value};

const MAX_ENTRIES_PER_MOD: usize = 32;
const MAX_ENTRY_ID: usize = 128;

/// Snapshot of a real `Monster` exposed to monster examine Lua hooks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MonsterRef {
    pub id: String,
    pub name: String,
    pub hp: u16,
    pub max_hp: u16,
    pub x: i32,
    pub y: i32,
    pub friendly: bool,
    pub attitude: String,
}

/// One custom examine menu row returned by `on_monster_get_examine_menu_entries`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExamineEntry {
    pub mod_id: String,
    pub id: String,
    pub text: String,
    pub hotkey: Option<char>,
}

/// Result of running `on_monster_examine_menu_entry` for a chosen row.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ExamineOutcome {
    /// BN moves spent via `avatar:mod_moves(-n)`.
    pub moves: u32,
    pub messages: Vec<String>,
}

fn callbacks<'a>(lua: &'a Lua, name: &str) -> mlua::Result<Vec<Function<'a>>> {
    let Some(list) = super::registry::run_list(lua, name)? else {
        return Ok(vec![]);
    };
    list.sequence_values().collect()
}

fn make_params<'a>(lua: &'a Lua, monster: &MonsterRef) -> mlua::Result<Table<'a>> {
    let params = lua.create_table()?;
    let avatar = lua.create_table()?;
    lua.set_named_registry_value("crt.examine_moves", 0_u32)?;
    avatar.raw_set(
        "mod_moves",
        lua.create_function(|lua, (_, delta): (Table, i32)| {
            if delta < 0 {
                let cur: u32 = lua.named_registry_value("crt.examine_moves")?;
                let next = cur.saturating_add(delta.unsigned_abs());
                lua.set_named_registry_value("crt.examine_moves", next)?;
            }
            Ok(())
        })?,
    )?;
    let mon = lua.create_table()?;
    mon.raw_set("id", monster.id.as_str())?;
    mon.raw_set("name", monster.name.as_str())?;
    mon.raw_set("hp", monster.hp)?;
    mon.raw_set("max_hp", monster.max_hp)?;
    mon.raw_set("x", monster.x)?;
    mon.raw_set("y", monster.y)?;
    mon.raw_set("friendly", monster.friendly)?;
    mon.raw_set("attitude", monster.attitude.as_str())?;
    params.raw_set("avatar", avatar)?;
    params.raw_set("monster", mon)?;
    params.raw_set("results", lua.create_table()?)?;
    Ok(params)
}

fn read_entries(mod_id: &str, value: Value<'_>) -> Result<Vec<ExamineEntry>> {
    let Value::Table(table) = value else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    let len = table.raw_len();
    for idx in 1..=len {
        if out.len() >= MAX_ENTRIES_PER_MOD {
            break;
        }
        let Ok(Value::Table(row)) = table.raw_get::<_, Value>(idx) else {
            continue;
        };
        let Ok(id) = row.raw_get::<_, String>("menu_id") else {
            continue;
        };
        let Ok(text) = row.raw_get::<_, String>("menu_label") else {
            continue;
        };
        if id.is_empty() || id.len() > MAX_ENTRY_ID || id.chars().any(char::is_control) {
            continue;
        }
        let Ok(text) = line(text) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        let hotkey = row
            .raw_get::<_, Option<String>>("hotkey")
            .ok()
            .flatten()
            .and_then(|s| s.chars().next());
        out.push(ExamineEntry {
            mod_id: mod_id.to_owned(),
            id,
            text,
            hotkey,
        });
    }
    Ok(out)
}

impl Session {
    fn skips_examine_mod(p: &super::Program) -> bool {
        p.house_remote() || p.civilians() || p.rpg() || p.ebook() || p.device_mod()
    }

    /// Run `on_try_monster_interaction`. Returning `false`, `{ allowed = false }`,
    /// or setting `params.results.allowed = false` blocks opening the monster
    /// examine menu. Errors leave `self.storage` untouched.
    pub(crate) fn try_monster_interaction(&mut self, monster: &MonsterRef) -> Result<bool> {
        let hook = "on_try_monster_interaction";
        if !self.calls.hears(hook) {
            return Ok(true);
        }
        let mut storage = self.storage.clone();
        let mut messages = Vec::new();
        let mut allowed = true;
        for p in self.programs.iter() {
            if Self::skips_examine_mod(p) || !p.hooks.contains(hook) {
                continue;
            }
            let lua = p.start()?;
            storage.apply(&p.id, &lua)?;
            let log: Table = checked(lua.named_registry_value("crt.log"))?;
            checked(super::clear_list(&log))?;
            let params = checked(make_params(&lua, monster))?;
            for f in checked(callbacks(&lua, hook))? {
                let res: Value =
                    checked(f.call(params.clone())).with_context(|| format!("{} {hook}", p.id))?;
                let refused = match res {
                    Value::Boolean(false) => true,
                    Value::Table(ref t) => {
                        matches!(t.raw_get::<_, Option<bool>>("allowed"), Ok(Some(false)))
                    }
                    _ => false,
                } || params
                    .raw_get::<_, Table>("results")
                    .ok()
                    .and_then(|r| r.raw_get::<_, Option<bool>>("allowed").ok().flatten())
                    == Some(false);
                if refused {
                    allowed = false;
                    break;
                }
            }
            storage.capture(&p.id, &lua)?;
            let lines: Vec<String> = checked(log.sequence_values().collect())?;
            messages.extend(lines.into_iter().map(|l| format!("{}: {l}", p.id)));
            if !allowed {
                break;
            }
        }
        self.storage = storage;
        for text in messages {
            self.message(text);
        }
        Ok(allowed)
    }

    /// Run `on_monster_get_examine_menu_entries` and collect entries to append
    /// after built-in actions. Read-only: never mutates `self.storage`.
    pub(crate) fn monster_examine_entries(
        &self,
        monster: &MonsterRef,
    ) -> Result<Vec<ExamineEntry>> {
        let hook = "on_monster_get_examine_menu_entries";
        if !self.calls.hears(hook) {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for p in self.programs.iter() {
            if Self::skips_examine_mod(p) || !p.hooks.contains(hook) {
                continue;
            }
            let lua = p.start()?;
            self.storage.apply(&p.id, &lua)?;
            let params = checked(make_params(&lua, monster))?;
            for f in checked(callbacks(&lua, hook))? {
                let value: Value =
                    checked(f.call(params.clone())).with_context(|| format!("{} {hook}", p.id))?;
                out.extend(read_entries(&p.id, value)?);
            }
        }
        out.sort_by(|a, b| {
            b.text
                .cmp(&a.text)
                .then_with(|| a.id.cmp(&b.id))
                .then_with(|| a.mod_id.cmp(&b.mod_id))
        });
        Ok(out)
    }

    /// Run `on_monster_examine_menu_entry` for the selected `entry`.
    /// Errors leave `self.storage` untouched.
    pub(crate) fn run_monster_examine_entry(
        &mut self,
        monster: &MonsterRef,
        entry: &str,
    ) -> Result<ExamineOutcome> {
        let hook = "on_monster_examine_menu_entry";
        ensure!(self.calls.hears(hook), "monster examine hooks disabled");
        ensure!(
            !entry.is_empty()
                && entry.len() <= MAX_ENTRY_ID
                && !entry.chars().any(char::is_control),
            "invalid monster examine entry id"
        );
        let mut storage = self.storage.clone();
        let mut messages = Vec::new();
        let mut moves = 0_u32;
        for p in self.programs.iter() {
            if Self::skips_examine_mod(p) || !p.hooks.contains(hook) {
                continue;
            }
            let lua = p.start()?;
            storage.apply(&p.id, &lua)?;
            let log: Table = checked(lua.named_registry_value("crt.log"))?;
            checked(super::clear_list(&log))?;
            let params = checked(make_params(&lua, monster))?;
            checked(params.raw_set("entry", entry))?;
            for f in checked(callbacks(&lua, hook))? {
                checked(f.call::<_, Value>(params.clone()))
                    .with_context(|| format!("{} {hook}", p.id))?;
            }
            let spent: u32 = checked(lua.named_registry_value("crt.examine_moves"))?;
            moves = moves.saturating_add(spent);
            storage.capture(&p.id, &lua)?;
            let lines: Vec<String> = checked(log.sequence_values().collect())?;
            messages.extend(lines.into_iter().map(|l| format!("{}: {l}", p.id)));
        }
        self.storage = storage;
        for text in &messages {
            self.message(text.clone());
        }
        Ok(ExamineOutcome { moves, messages })
    }
}
