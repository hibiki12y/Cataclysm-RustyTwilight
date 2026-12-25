//! Replay a two-step item menu without retaining closures or a live VM.
//! The script can only replace a cosmetic trait of the selected type.
use super::{checked, skills::line, LuaMenu, Program, Session};
use crate::Catalog;
use anyhow::{ensure, Context};
use mlua::{
    AnyUserData, Error, Function, Lua, Result, Table, UserData, UserDataFields, UserDataMethods,
};
use std::collections::BTreeSet;

pub(crate) const HAIRCUT: &str = "CHANGE_HAIRSTYLE_ACTION";
pub(in crate::catalog::mods::lua) fn item_actions(lua: &Lua) -> anyhow::Result<BTreeSet<String>> {
    let t: Table = checked(lua.named_registry_value("crt.iuse"))?;
    let mut result = BTreeSet::new();
    for pair in t.pairs::<String, Function>() {
        let (id, _) = checked(pair)?;
        ensure!(
            id == HAIRCUT
                || id == super::rpg::ACTION
                || super::drones::ACTIONS.contains(&id.as_str())
                || id == super::ebook::ACTION
                || id == super::remote::ACTION
                || super::devices::device_mod(&id).is_some(),
            "unsupported Lua item action: {id}"
        );
        result.insert(id);
    }
    Ok(result)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::catalog::mods::lua) struct Appearance {
    id: String,
    kind: String,
    name: String,
}
pub(in crate::catalog::mods::lua) fn appearance(
    data: &Catalog,
    programs: &[Program],
) -> anyhow::Result<Vec<Appearance>> {
    let count = programs.iter().filter(|p| p.iuse.contains(HAIRCUT)).count();
    if count == 0 {
        return Ok(vec![]);
    }
    ensure!(count == 1, "conflicting Lua haircut handlers");
    let traits = data.character_catalog()?.traits;
    let mut out = vec![];
    for m in data
        .mutations()
        .filter(|m| !m.valid && !m.purifiable && !m.supported() && m.types.len() == 1)
    {
        let kind = m.types.first().expect("one type");
        if !matches!(kind.as_str(), "hair_color" | "hair_style") {
            continue;
        }
        let name = traits
            .get(&m.id)
            .context("missing appearance name")?
            .name
            .clone();
        out.push(Appearance {
            id: m.id.clone(),
            kind: kind.clone(),
            name: checked(line(name))?,
        });
    }
    ensure!(
        (1..=128).contains(&out.len()),
        "invalid number of cosmetic traits"
    );
    Ok(out)
}
impl UserData for Appearance {
    fn add_fields<'lua, F: UserDataFields<'lua, Self>>(f: &mut F) {
        f.add_field_method_get("id", |_, m| Ok(m.clone()));
    }
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("str", |_, v, ()| Ok(v.id.clone()));
        m.add_method("obj", |_, v, ()| Ok(v.clone()));
        m.add_method("name", |_, v, ()| Ok(v.name.clone()));
        m.add_method("mutation_types", |lua, v, ()| {
            lua.create_sequence_from([v.kind.as_str()])
        });
    }
}
#[derive(Clone, Default)]
pub(super) struct List(pub(super) LuaMenu);
impl UserData for List {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method_mut("title", |_, l, name: String| {
            l.0.title = line(name)?;
            Ok(())
        });
        m.add_method_mut("add", |_, l, (n, name): (i32, String)| {
            if l.0.options.len() >= 128 || n != l.0.options.len() as i32 + 1 {
                return Err(Error::runtime("invalid item menu index"));
            }
            l.0.options.insert(n, (line(name)?, String::new()));
            Ok(())
        });
        m.add_method("query", |lua, l, ()| {
            let asked: Table = lua.named_registry_value("crt.asked")?;
            let answers: Table = lua.named_registry_value("crt.answers")?;
            if asked.raw_len() >= 3 || l.0.title.is_empty() || l.0.options.is_empty() {
                return Err(Error::runtime("invalid item menu"));
            }
            asked.raw_push(l.clone())?;
            let answer = answers
                .raw_get::<_, Option<i32>>(asked.raw_len())?
                .unwrap_or(-1);
            if answer != -1 && !l.0.options.contains_key(&answer) {
                return Err(Error::runtime("invalid item selection"));
            }
            Ok(answer)
        });
    }
}
struct Activity;
impl UserData for Activity {}
#[derive(Default)]
struct User {
    existing: Vec<Appearance>,
    removed: Option<Appearance>,
    selected: Option<Appearance>,
    assigned: bool,
}
impl UserData for User {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_mutations", |lua, u, _: bool| {
            lua.create_sequence_from(u.existing.iter().cloned())
        });
        m.add_method_mut("unset_mutation", |_, u, entry: AnyUserData| {
            let old = entry.borrow::<Appearance>()?.clone();
            if u.removed.is_some() || !u.existing.contains(&old) {
                return Err(Error::runtime("invalid cosmetic removal"));
            }
            u.removed = Some(old);
            Ok(())
        });
        m.add_method_mut("set_mutation", |_, u, entry: AnyUserData| {
            let new = entry.borrow::<Appearance>()?.clone();
            if u.selected.is_some()
                || u.existing.contains(&new)
                || u.removed.as_ref() != u.existing.iter().find(|m| m.kind == new.kind)
            {
                return Err(Error::runtime("invalid cosmetic replacement"));
            }
            u.selected = Some(new);
            Ok(())
        });
        m.add_method_mut(
            "assign_activity",
            |_, u, (act, moves, index, pos, name): (AnyUserData, i32, i32, i32, String)| {
                act.borrow::<Activity>()?;
                if u.selected.is_none()
                    || u.assigned
                    || (moves, index, pos) != (18_000, -1, -1)
                    || !name.is_empty()
                {
                    return Err(Error::runtime("invalid haircut activity"));
                }
                u.assigned = true;
                Ok(())
            },
        );
    }
}
pub(super) fn install_menu(lua: &Lua, choices: &[i32]) -> Result<()> {
    lua.set_named_registry_value(
        "crt.answers",
        lua.create_sequence_from(choices.iter().copied())?,
    )?;
    lua.set_named_registry_value("crt.asked", lua.create_table()?)?;
    let globals = lua.globals();
    let locale = lua.create_table()?;
    locale.raw_set("gettext", lua.create_function(|_, s: String| line(s))?)?;
    globals.raw_set("locale", locale)?;
    let list = lua.create_table()?;
    list.raw_set("new", lua.create_function(|_, ()| Ok(List::default()))?)?;
    globals.raw_set("UiList", list)?;
    Ok(())
}
fn install(lua: &Lua, choices: &[i32], entries: &[Appearance]) -> Result<()> {
    install_menu(lua, choices)?;
    let globals = lua.globals();
    let raw = lua.create_table()?;
    lua.set_named_registry_value(
        "crt.cosmetics",
        lua.create_sequence_from(entries.iter().cloned())?,
    )?;
    raw.raw_set(
        "get_all",
        lua.create_function(|lua, ()| lua.named_registry_value::<Table>("crt.cosmetics"))?,
    )?;
    globals.raw_set("MutationBranchRaw", raw)?;
    let activity = lua.create_table()?;
    activity.raw_set(
        "new",
        lua.create_function(|_, id: String| {
            if id != "ACT_HAIRCUT" {
                return Err(Error::runtime("unsupported Lua activity"));
            }
            Ok(Activity)
        })?,
    )?;
    globals.raw_set("ActivityTypeId", activity)
}
pub(crate) struct ItemResult {
    pub(crate) menu: LuaMenu,
    pub(crate) selected: Option<(String, String)>,
}
impl Session {
    pub(crate) fn haircut(
        &mut self,
        active: &[&str],
        choices: &[i32],
    ) -> anyhow::Result<ItemResult> {
        ensure!(
            choices.len() <= 2 && choices.iter().all(|n| *n > 0),
            "invalid Lua item choices"
        );
        let p = self
            .programs
            .iter()
            .find(|p| p.iuse.contains(HAIRCUT))
            .context("no authorized haircut handler")?;
        let lua = p.start()?;
        self.storage.apply(&p.id, &lua)?;
        checked(install(&lua, choices, &self.appearance))?;
        let log: Table = checked(lua.named_registry_value("crt.log"))?;
        checked(super::clear_list(&log))?;
        let actions: Table = checked(lua.named_registry_value("crt.iuse"))?;
        let callback: Function = checked(actions.raw_get(HAIRCUT))?;
        let user = checked(
            lua.create_userdata(User {
                existing: self
                    .appearance
                    .iter()
                    .filter(|m| active.contains(&m.id.as_str()))
                    .cloned()
                    .collect(),
                ..Default::default()
            }),
        )?;
        let params = checked(lua.create_table())?;
        checked(params.raw_set("user", user.clone()))?;
        let result: i32 = checked(callback.call(params))?;
        let asked: Table = checked(lua.named_registry_value("crt.asked"))?;
        ensure!(
            asked.raw_len() == (choices.len() + 1).min(2),
            "missing Lua item menu"
        );
        let last: AnyUserData = checked(asked.raw_get(asked.raw_len()))?;
        let mut menu = checked(last.borrow::<List>())?.0.clone();
        menu.id = p.id.clone();
        let state = checked(user.borrow::<User>())?;
        let selected = if let Some(new) = &state.selected {
            ensure!(
                choices.len() == 2
                    && state.assigned
                    && result == 1
                    && self.appearance.contains(new)
                    && matches!(
                        (choices[0], new.kind.as_str()),
                        (1, "hair_style") | (2, "hair_color")
                    )
                    && menu
                        .options
                        .get(&choices[1])
                        .is_some_and(|(label, _)| label == &new.name),
                "unauthorized Lua appearance update"
            );
            Some((new.kind.clone(), new.id.clone()))
        } else {
            ensure!(
                result == 0 && state.removed.is_none() && !state.assigned,
                "unexpected Lua item result"
            );
            None
        };
        if choices.len() == 2 {
            if selected.is_some() {
                self.storage.capture(&p.id, &lua)?;
            }
            let name = p.id.clone();
            for msg in checked(log.sequence_values::<String>().collect::<Result<Vec<_>>>())? {
                self.message(format!("{name}: {msg}"));
            }
        }
        Ok(ItemResult { menu, selected })
    }
}
