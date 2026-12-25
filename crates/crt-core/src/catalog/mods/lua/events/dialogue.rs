//! Rebuild menu-selected callbacks in a fresh VM for each interaction.
//! Only the numeric choice is persistent. No Lua functions are serialized.
use super::{checked, dispatch, skills::line, Session};
use anyhow::{ensure, Context};
use mlua::{AnyUserData, Error, Function, Lua, Result, Table, UserData, UserDataMethods};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize)]
pub struct LuaMenu {
    pub id: String,
    pub title: String,
    pub options: BTreeMap<i32, (String, String)>,
}
impl LuaMenu {
    pub(super) fn validate(&self, id: i32) -> anyhow::Result<()> {
        ensure!(
            id == -1 || self.options.contains_key(&id),
            "invalid Lua choice"
        );
        Ok(())
    }
}
impl UserData for LuaMenu {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method_mut("title", |_, menu, title: String| {
            menu.title = line(title)?;
            Ok(())
        });
        m.add_method_mut(
            "add_w_desc",
            |_, menu, (id, label, desc): (i32, String, String)| {
                if !(1..=9).contains(&id) || menu.options.contains_key(&id) {
                    return Err(Error::runtime("invalid Lua menu option"));
                }
                menu.options.insert(id, (line(label)?, line(desc)?));
                Ok(())
            },
        );
        m.add_method("query", |lua, menu, ()| {
            if menu.title.is_empty()
                || menu.options.is_empty()
                || lua
                    .named_registry_value::<Option<AnyUserData>>("crt.menu")?
                    .is_some()
            {
                return Err(Error::runtime("invalid or repeated Lua startup menu"));
            }
            lua.set_named_registry_value("crt.menu", menu.clone())?;
            lua.named_registry_value::<i32>("crt.choice")
        });
    }
}
pub(super) fn install(lua: &Lua) -> Result<()> {
    let list = lua.create_table()?;
    list.raw_set("new", lua.create_function(|_, ()| Ok(LuaMenu::default()))?)?;
    lua.globals().raw_set("UiList", list)
}
pub(super) fn startup(lua: &Lua, id: &str, choice: Option<i32>) -> anyhow::Result<LuaMenu> {
    checked(lua.set_named_registry_value("crt.choice", choice.unwrap_or(-1)))?;
    checked(dispatch(
        lua,
        "on_game_started",
        checked(lua.create_table())?,
    ))?;
    let data: AnyUserData = checked(lua.named_registry_value("crt.menu"))
        .context("only menu-based Lua startup is supported")?;
    let mut menu = checked(data.borrow::<LuaMenu>())?.clone();
    menu.id = id.into();
    Ok(menu)
}
#[derive(Debug, Clone, Eq, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LuaConversation {
    pub question: Option<String>,
    pub forced: bool,
    pub allowed: bool,
    pub topic: Option<String>,
}
fn callbacks<'a>(lua: &'a Lua, name: &str) -> Result<Vec<Function<'a>>> {
    let Some(list) = super::registry::run_list(lua, name)? else {
        return Ok(vec![]);
    };
    list.sequence_values().collect()
}
fn call(
    lua: &Lua,
    name: &str,
    topic: &str,
    answer: Option<bool>,
    event: &str,
) -> Result<LuaConversation> {
    let npc = lua.create_table()?;
    npc.raw_set("name", name)?;
    npc.raw_set(
        "talk_to_u",
        lua.create_function(|lua, _: Table| lua.set_named_registry_value("crt.forced", true))?,
    )?;
    lua.set_named_registry_value("crt.confirm", answer.unwrap_or(false))?;
    lua.set_named_registry_value("crt.forced", false)?;
    let params = lua.create_table()?;
    params.raw_set("npc", npc)?;
    params.raw_set("next_topic", topic)?;
    let mut out = LuaConversation {
        allowed: true,
        ..Default::default()
    };
    if event == "on_dialogue_start" {
        for f in callbacks(lua, "on_try_npc_interaction")? {
            if !f.call::<_, bool>(params.clone())? {
                out.allowed = false;
                break;
            }
        }
        out.forced = lua.named_registry_value("crt.forced")?;
        if answer.is_none() {
            out.question = lua
                .named_registry_value::<Option<String>>("crt.question")?
                .map(line)
                .transpose()?;
        }
        if !out.allowed && !out.forced {
            return Ok(out);
        }
        if !out.forced {
            dispatch(lua, "on_npc_interaction", params.clone())?;
        }
    }
    for f in callbacks(lua, event)? {
        params.raw_set("prev", out.topic.as_deref())?;
        if let Some(s) = f.call::<_, Option<String>>(params.clone())? {
            if !s.starts_with("TALK_")
                || s.len() > 128
                || !s.bytes().all(|c| c == b'_' || c.is_ascii_alphanumeric())
            {
                return Err(Error::runtime("invalid Lua dialogue topic"));
            }
            out.topic = Some(s);
        }
    }
    Ok(out)
}
impl Session {
    pub(crate) fn has_dialogue(&self) -> bool {
        self.menu.is_some()
    }
    pub(crate) fn startup_menu(&self) -> Option<&LuaMenu> {
        self.menu
            .as_ref()
            .filter(|_| self.storage.choice().ok() == Some(None))
    }
    pub(crate) fn choose(&mut self, id: i32) -> anyhow::Result<()> {
        let menu = self.startup_menu().context("no pending Lua menu")?;
        menu.validate(id)?;
        let p = self
            .programs
            .iter()
            .find(|p| p.id == menu.id)
            .context("missing startup program")?;
        let lua = p.start()?;
        let mut storage = self.storage.clone();
        storage.apply(&p.id, &lua)?;
        let log: Table = checked(lua.named_registry_value("crt.log"))?;
        checked(super::clear_list(&log))?;
        startup(&lua, &p.id, Some(id))?;
        storage.capture(&p.id, &lua)?;
        storage.set_choice(Some(id))?;
        let messages = checked(log.sequence_values::<String>().collect::<Result<Vec<_>>>())?;
        let name = p.id.clone();
        for message in messages {
            self.message(format!("{name}: {message}"));
        }
        self.storage = storage;
        Ok(())
    }
    pub(crate) fn npc_event(
        &mut self,
        name: &str,
        topic: &str,
        answer: Option<bool>,
        event: &str,
    ) -> anyhow::Result<Option<LuaConversation>> {
        let Some(menu) = self.menu.as_ref() else {
            return Ok(None);
        };
        let choice = self
            .storage
            .choice()?
            .context("choose a Lua startup option first")?;
        if choice == -1 {
            return Ok(None);
        }
        let p = self
            .programs
            .iter()
            .find(|p| p.id == menu.id)
            .context("missing startup program")?;
        let lua = p.start()?;
        startup(&lua, &p.id, Some(choice))?;
        self.storage.apply(&p.id, &lua)?;
        let log: Table = checked(lua.named_registry_value("crt.log"))?;
        checked(super::clear_list(&log))?;
        let result = checked(call(&lua, name, topic, answer, event))?;
        let lines = checked(log.sequence_values::<String>().collect::<Result<Vec<_>>>())?;
        let mut next = self.storage.clone();
        next.capture(&p.id, &lua)?;
        if result.question.is_none() {
            let id = p.id.clone();
            self.storage = next;
            for msg in lines {
                self.message(format!("{id}: {msg}"));
            }
        }
        Ok(Some(result))
    }
}
