//! The caller selects one live skill. The script computes XP and prices.
//! A preview is disposable and even a confirmed purchase may only advance
//! the selected skill by one level after the script asks for confirmation.
use super::{checked, dispatch, Session};
use crate::character::Training;
use anyhow::{ensure, Context};
use mlua::{AnyUserData, Error, Function, Lua, Result, Table, UserData, UserDataMethods};

#[derive(Default, Debug, serde::Serialize)]
pub struct SkillDisplay {
    pub id: String,
    pub level: u8,
    pub info: String,
    pub question: Option<String>,
    pub popup: Option<String>,
    pub widget: Vec<String>,
    pub handled: bool,
}

pub(super) fn text(s: String) -> Result<String> {
    if s.len() > 2048 || s.chars().any(|c| c.is_control() && c != '\n') {
        Err(Error::runtime("invalid Lua display text"))
    } else {
        Ok(s)
    }
}

pub(super) fn line(s: String) -> Result<String> {
    let value = text(s)?;
    if value.contains('\n') || value.trim().is_empty() {
        Err(Error::runtime("invalid single-line Lua label"))
    } else {
        Ok(value)
    }
}

pub(in crate::catalog::mods::lua) fn prepare_ui(lua: &Lua) -> Result<()> {
    let non_empty = |name: &str| -> Result<bool> {
        Ok(super::registry::run_list(lua, name)?.is_some_and(|t| t.raw_len() > 0))
    };
    let has_skills = non_empty("on_character_display_skill_action")?;
    let has_info = non_empty("on_character_display_skill_info")?;
    let has_start = non_empty("on_game_started")?;
    if has_start {
        super::dialogue::install(lua)?;
    }
    let actions: Table = lua.named_registry_value("crt.iuse")?;
    let tablet = actions.contains_key(super::ebook::ACTION)?;
    if tablet {
        super::ebook::install_types(lua)?;
    }
    if !has_skills
        && !tablet
        && !has_info
        && !has_start
        && !actions.contains_key("teleporter_controller_use")?
        && !actions.contains_key(super::remote::ACTION)?
    {
        return Ok(());
    }
    let globals = lua.globals();
    let locale = lua.create_table()?;
    locale.raw_set("gettext", lua.create_function(|_, s: String| text(s))?)?;
    globals.raw_set("locale", locale)?;
    // A single in-memory adapter, never a lookup on the host filesystem.
    let ui = lua.create_table()?;
    ui.raw_set(
        "popup",
        lua.create_function(|lua, s: String| lua.set_named_registry_value("crt.popup", text(s)?))?,
    )?;
    ui.raw_set(
        "query_yn",
        lua.create_function(|lua, s: String| {
            if lua
                .named_registry_value::<Option<String>>("crt.question")?
                .is_some()
            {
                return Err(Error::runtime("multiple Lua confirmation prompts"));
            }
            lua.set_named_registry_value("crt.question", text(s)?)?;
            lua.named_registry_value::<bool>("crt.confirm")
        })?,
    )?;
    lua.set_named_registry_value("crt.ui", ui)?;
    globals.raw_set(
        "require",
        lua.create_function(|lua, id: String| {
            if id != "lib.ui" {
                return Err(Error::runtime("unsupported Lua module"));
            }
            lua.named_registry_value::<Table>("crt.ui")
        })?,
    )?;
    if !has_skills && !has_info {
        return Ok(());
    }
    let skill = lua.create_table()?;
    skill.raw_set(
        "new",
        lua.create_function(|_, s: String| Ok(Skill(text(s)?)))?,
    )?;
    globals.raw_set("SkillId", skill)?;
    let sidebar = lua.create_table()?;
    sidebar.raw_set(
        "register_widget",
        lua.create_function(|lua, w: Table| {
            if lua
                .named_registry_value::<Option<Function>>("crt.draw")?
                .is_some()
            {
                return Err(Error::runtime(
                    "only one Lua sidebar widget is supported per mod",
                ));
            }
            let draw: Function = w.raw_get("draw")?;
            lua.set_named_registry_value("crt.draw", draw)
        })?,
    )?;
    globals.raw_set("sidebar", sidebar)
}
pub(super) fn get_value(lua: &Lua, key: &str) -> Result<String> {
    let values: Table = lua.named_registry_value("crt.values")?;
    Ok(values
        .raw_get::<_, Option<String>>(key)?
        .unwrap_or_default())
}
struct Skill(String);
impl UserData for Skill {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("str", |_, s, ()| Ok(s.0.clone()));
        m.add_method("is_valid", |lua, s, ()| {
            let skills: Table = lua.named_registry_value("crt.skills")?;
            skills.contains_key(s.0.as_str())
        });
    }
}
struct Character {
    selected: String,
    level: u8,
    raised: bool,
}
impl UserData for Character {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("is_avatar", |_, _, ()| Ok(true));
        m.add_method("get_value", |lua, _, s: String| get_value(lua, &s));
        m.add_method("get_skill_level", |lua, _, id: AnyUserData| {
            let skills: Table = lua.named_registry_value("crt.skills")?;
            skills.raw_get::<_, u8>(id.borrow::<Skill>()?.0.as_str())
        });
        m.add_method_mut(
            "set_skill_level",
            |lua, c, (id, level): (AnyUserData, u8)| {
                let approved: bool = lua.named_registry_value("crt.confirm")?;
                let question: Option<String> = lua.named_registry_value("crt.question")?;
                if !approved
                    || question.is_none()
                    || c.raised
                    || level > 10
                    || level != c.level + 1
                    || id.borrow::<Skill>()?.0 != c.selected
                {
                    return Err(Error::runtime("invalid Lua skill change"));
                }
                c.raised = true;
                let skills: Table = lua.named_registry_value("crt.skills")?;
                skills.raw_set(c.selected.as_str(), level)
            },
        );
    }
}
struct Output {
    display: SkillDisplay,
    raised: bool,
    messages: Vec<String>,
}
fn call(lua: &Lua, ids: &[String], training: &Training, id: &str, confirm: bool) -> Result<Output> {
    let log: Table = lua.named_registry_value("crt.log")?;
    super::clear_list(&log)?;
    let levels = lua.create_table_from(ids.iter().map(|k| (k.as_str(), training.level(k))))?;
    lua.set_named_registry_value("crt.skills", levels)?;
    lua.set_named_registry_value("crt.confirm", false)?;
    let level = training.level(id);
    let user = lua.create_userdata(Character {
        selected: id.into(),
        level,
        raised: false,
    })?;
    lua.set_named_registry_value("crt.avatar", user.clone())?;
    let api: Table = lua.globals().raw_get("gapi")?;
    api.raw_set(
        "get_avatar",
        lua.create_function(|lua, ()| lua.named_registry_value::<AnyUserData>("crt.avatar"))?,
    )?;
    let params = lua.create_table()?;
    params.raw_set("character", user.clone())?;
    params.raw_set("skill", Skill(id.into()))?;
    let results = lua.create_table()?;
    params.raw_set("results", results.clone())?;
    dispatch(lua, "on_character_display_skill_info", params.clone())?;
    let info = text(
        results
            .raw_get::<_, Option<String>>("text")?
            .unwrap_or_default(),
    )?;
    let mut widget = vec![];
    if let Some(draw) = lua.named_registry_value::<Option<Function>>("crt.draw")? {
        let rows: Table = draw.call(())?;
        for row in rows.sequence_values::<Table>() {
            if widget.len() >= 8 {
                return Err(Error::runtime("too many Lua widget rows"));
            }
            widget.push(line(row?.raw_get("text")?)?);
        }
    }
    lua.set_named_registry_value("crt.confirm", confirm)?;
    dispatch(lua, "on_character_display_skill_action", params)?;
    let display = SkillDisplay {
        id: id.into(),
        level,
        info,
        widget,
        question: lua.named_registry_value("crt.question")?,
        popup: lua.named_registry_value("crt.popup")?,
        handled: results
            .raw_get::<_, Option<bool>>("handled")?
            .unwrap_or(false),
    };
    let raised = user.borrow::<Character>()?.raised;
    let messages = log.sequence_values().collect::<Result<_>>()?;
    Ok(Output {
        display,
        raised,
        messages,
    })
}

impl Session {
    pub(crate) fn skill_display(
        &mut self,
        training: &Training,
        id: &str,
        confirm: bool,
    ) -> anyhow::Result<SkillDisplay> {
        ensure!(self.skills.iter().any(|s| s == id), "unknown Lua skill");
        let mut output = None;
        for p in self.programs.iter().filter(|p| {
            p.hooks.contains("on_character_display_skill_action")
                || p.hooks.contains("on_character_display_skill_info")
        }) {
            let lua = p.start()?;
            self.storage.apply(&p.id, &lua)?;
            self.storage.apply_character(&lua)?;
            let result = checked(call(&lua, &self.skills, training, id, confirm))
                .with_context(|| format!("{} skill callback", p.id))?;
            if !result.display.handled && !result.raised && result.display.info.is_empty() {
                continue;
            }
            ensure!(output.is_none(), "conflicting Lua skill handlers");
            if confirm {
                ensure!(
                    result.display.handled && result.raised,
                    "Lua skill purchase declined"
                );
                self.storage.capture(&p.id, &lua)?;
            }
            output = Some((p.id.clone(), result));
        }
        if !confirm && output.is_none() {
            return Ok(SkillDisplay {
                id: id.into(),
                level: training.level(id),
                ..Default::default()
            });
        }
        let (mod_id, result) = output.context("skill not handled by Lua")?;
        if confirm {
            for msg in result.messages {
                self.message(format!("{mod_id}: {msg}"));
            }
        }
        Ok(result.display)
    }
}
