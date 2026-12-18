//! The original Lua scanner writes comma-separated type ids to one tablet.
//! Never materialize a second physical book or permit arbitrary item variables.
use super::{
    checked,
    devices::{messages, DeviceEffect},
    dispatch,
    skills::{line, text},
    LuaMenu, Program, Session,
};
use crate::World;
use anyhow::{ensure, Context, Result};
use mlua::{
    AnyUserData, Error, Function, Lua, MetaMethod, Table, UserData, UserDataFields,
    UserDataMethods, Value,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const ID: &str = "tablet_ebook";
pub(super) const ACTION: &str = "LUA_EBOOK";
const CACHE: [(&str, &str, &[&str]); 2] = [
    ("activities", "ActivityTypeId", &["ACT_READ", "ACT_CRAFT"]),
    (
        "flags",
        "JsonFlagId",
        &["ETHEREAL_ITEM", "TRADER_AVOID", "MC_USED"],
    ),
];
impl Program {
    pub(super) fn ebook(&self) -> bool {
        self.iuse.contains(ACTION)
    }
}
struct Static(String);
impl UserData for Static {}
pub(in crate::catalog::mods::lua) fn install_types(lua: &Lua) -> mlua::Result<()> {
    for (_, name, keys) in CACHE {
        let t = lua.create_table()?;
        t.raw_set(
            "new",
            lua.create_function(move |_, id: String| {
                if !keys.contains(&id.as_str()) {
                    return Err(Error::runtime("unknown tablet id"));
                }
                Ok(Static(id))
            })?,
        )?;
        lua.globals().raw_set(name, t)?;
    }
    Ok(())
}
/// Only the static enum cache can be regenerated on load. Reject any
/// script attempt to store extra values, executable timers or callbacks.
pub(super) fn verify_cache(lua: &Lua) -> Result<()> {
    let storage: Table = checked(lua.named_registry_value("crt.storage"))?;
    for (group, _, keys) in CACHE {
        let t: Table = checked(storage.raw_get(group))?;
        ensure!(
            t.clone().pairs::<Value, Value>().count() == keys.len(),
            "invalid tablet cache size"
        );
        for &key in keys {
            let obj: AnyUserData = checked(t.raw_get(key))?;
            ensure!(
                checked(obj.borrow::<Static>())?.0 == key,
                "invalid tablet cache"
            );
        }
        checked(storage.raw_set(group, Value::Nil))?;
    }
    ensure!(
        storage.pairs::<Value, Value>().next().is_none(),
        "unsupported tablet state"
    );
    Ok(())
}
#[derive(Clone, Copy)]
struct Turn(u64);
impl UserData for Turn {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("to_turn", |_, t, ()| Ok(t.0));
        m.add_method("to_days", |_, t, ()| Ok(t.0 / 86400));
        m.add_meta_method(MetaMethod::Sub, |_, a, b: AnyUserData| {
            Ok(Turn(a.0.saturating_sub(b.borrow::<Turn>()?.0)))
        });
    }
}
pub(super) fn clock(lua: &Lua, now: u64) -> mlua::Result<()> {
    let api: Table = lua.globals().raw_get("gapi")?;
    api.raw_set(
        "current_turn",
        lua.create_function(move |_, ()| Ok(Turn(now)))?,
    )?;
    api.raw_set("turn_zero", lua.create_function(|_, ()| Ok(Turn(0)))?)
}
pub(super) fn load(p: &Program, now: u64) -> Result<()> {
    let lua = p.start()?;
    checked(clock(&lua, now))?;
    checked(dispatch(&lua, "on_game_load", checked(lua.create_table())?))?;
    verify_cache(&lua)
}
#[derive(Clone)]
struct Book {
    id: String,
    name: String,
}
impl UserData for Book {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("is_book", |_, _, ()| Ok(true));
        m.add_method("get_type", |_, book, ()| Ok(book.clone()));
        m.add_method("str", |_, book, ()| Ok(book.id.clone()));
        m.add_method("tname", |_, book, _: (u32, bool, i32)| {
            Ok(book.name.clone())
        });
        m.add_method("has_var", |_, _, name: String| {
            if name != "aspect" {
                return Err(Error::runtime("unknown book variable"));
            }
            Ok(false)
        });
    }
}
struct Reader(Vec<Book>);
impl UserData for Reader {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("all_items", |lua, user, nested: bool| {
            if nested {
                return Err(Error::runtime("unsupported nested scan"));
            }
            lua.create_sequence_from(user.0.iter().cloned())
        });
    }
}
struct Tablet {
    id: u64,
    name: String,
    capacity: u32,
    charges: u32,
    data: String,
}
impl UserData for Tablet {
    fn add_fields<'lua, F: UserDataFields<'lua, Self>>(f: &mut F) {
        f.add_field_method_get("charges", |_, tab| Ok(tab.charges));
    }
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("tname", |_, tab, _: (u32, bool, i32)| Ok(tab.name.clone()));
        m.add_method("ammo_capacity", |_, tab, _: bool| Ok(tab.capacity));
        m.add_method(
            "get_var_str",
            |_, tab, (key, _): (String, String)| match key.as_str() {
                "book_data" => Ok(tab.data.clone()),
                "tablet_uid" => Ok(tab.id.to_string()),
                _ => Err(Error::runtime("unknown tablet variable")),
            },
        );
        m.add_method_mut("set_var_str", |_, tab, (key, data): (String, String)| {
            if key != "book_data" || data.len() > 2048 || !data.starts_with(&tab.data) {
                return Err(Error::runtime("invalid tablet data"));
            }
            tab.data = data;
            Ok(())
        });
    }
}

#[derive(Clone, Default)]
struct List {
    menu: LuaMenu,
    help: String,
}
impl UserData for List {
    fn add_fields<'lua, F: UserDataFields<'lua, Self>>(f: &mut F) {
        f.add_field_method_get("entries", |lua, l| {
            let entries = lua.create_table()?;
            for (name, _) in l.menu.options.values() {
                let entry = lua.create_table()?;
                entry.raw_set("txt", name.as_str())?;
                entries.raw_push(entry)?;
            }
            Ok(entries)
        });
    }
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method_mut("title", |_, l, title: String| {
            l.menu.title = line(title)?;
            Ok(())
        });
        m.add_method_mut("text", |_, l, s: String| {
            l.help = text(s)?;
            Ok(())
        });
        m.add_method("desc_enabled", |_, _, _: bool| Ok(()));
        for name in ["title_color", "border_color"] {
            m.add_method(name, |_, _, _: Value| Ok(()));
        }
        m.add_method_mut(
            "add_w_desc",
            |_, l, (n, name, desc): (i32, String, String)| {
                if n != -1 || l.menu.options.len() >= 16 {
                    return Err(Error::runtime("invalid tablet menu entry"));
                }
                l.menu
                    .options
                    .insert(l.menu.options.len() as i32 + 1, (line(name)?, text(desc)?));
                Ok(())
            },
        );
        m.add_method("query", |lua, l, ()| {
            let asked: Table = lua.named_registry_value("crt.asked")?;
            let answers: Table = lua.named_registry_value("crt.answers")?;
            if asked.raw_len() >= 5 || l.menu.options.is_empty() {
                return Err(Error::runtime("too many tablet prompts"));
            }
            asked.raw_push(l.clone())?;
            if let Some(index) = answers.raw_get::<_, Option<i32>>(asked.raw_len())? {
                if !l.menu.options.contains_key(&index) {
                    return Err(Error::runtime("invalid tablet answer"));
                }
                Ok(index - 1)
            } else {
                Ok(-1)
            }
        });
    }
}
fn setup(lua: &Lua, choices: &[i32], known: BTreeMap<String, Book>) -> mlua::Result<()> {
    let globals = lua.globals();
    let ui: Table = lua.named_registry_value("crt.ui")?;
    ui.raw_set(
        "query_any_key",
        lua.create_function(|lua, s: String| lua.set_named_registry_value("crt.popup", text(s)?))?,
    )?;
    let item = lua.create_table()?;
    item.raw_set(
        "new",
        lua.create_function(move |_, key: String| {
            known
                .get(&key)
                .cloned()
                .ok_or_else(|| Error::runtime("book not on the tablet"))
        })?,
    )?;
    globals.raw_set("ItypeId", item)?;
    let api: Table = globals.raw_get("gapi")?;
    api.raw_set(
        "create_item",
        lua.create_function(|_, (obj, n): (AnyUserData, i32)| {
            if n != 1 {
                return Err(Error::runtime("invalid book preview"));
            }
            Ok(obj.borrow::<Book>()?.clone())
        })?,
    )?;
    let colors = lua.create_table()?;
    for key in [
        "c_green",
        "c_light_green",
        "c_yellow",
        "c_light_red",
        "c_red",
    ] {
        colors.raw_set(key, key)?;
    }
    globals.raw_set("Color", colors)?;
    let list = lua.create_table()?;
    list.raw_set("new", lua.create_function(|_, ()| Ok(List::default()))?)?;
    globals.raw_set("UiList", list)?;
    lua.set_named_registry_value("crt.asked", lua.create_table()?)?;
    lua.set_named_registry_value(
        "crt.answers",
        lua.create_sequence_from(choices.iter().take(2).copied())?,
    )?;
    lua.set_named_registry_value("crt.confirm", choices.get(2) == Some(&1))?;
    // Only the scanner's id-to-label map needs a stable order. It chooses
    // an arbitrary prefix on a partial charge, and Lua hash seeds vary by VM.
    lua.load(
        r#"
        local original = pairs
        ---@param t table
        pairs = function(t)
            local keys = {}
            for k,v in original(t) do
                if type(k) ~= "string" or type(v) ~= "string" then return original(t) end
                keys[#keys+1] = k
            end
            table.sort(keys)
            local n = 0
            return function()
                n = n + 1
                local k = keys[n]
                if k ~= nil then return k,t[k] end
            end
        end
    "#,
    )
    .set_mode(mlua::ChunkMode::Text)
    .exec()
}
fn book(w: &World, id: &str) -> Result<Book> {
    let def = w
        .map()
        .catalog()
        .item_definition(id)
        .context("unknown tablet book")?;
    ensure!(
        def.kind == "BOOK"
            && !id.is_empty()
            && !id.contains(',')
            && !id.chars().any(char::is_control),
        "invalid tablet book id"
    );
    Ok(Book {
        id: id.into(),
        name: checked(line(def.name.clone()))?,
    })
}
impl Session {
    pub(crate) fn tablet_books(&self, id: u64) -> Result<Vec<&str>> {
        ensure!(
            self.programs.iter().any(Program::ebook),
            "tablet mod disabled"
        );
        Ok(self
            .storage
            .libraries()?
            .get(&id)
            .map_or_else(Vec::new, |s| s.split(',').collect()))
    }
    pub(crate) fn validate_tablets(&self, w: &World, last: u64) -> Result<()> {
        for (id, books) in self.storage.libraries()? {
            ensure!(
                id <= last
                    && w.instance(id)
                        .map_or(true, |it| w.item_id(it.kind) == "eink_tablet_pc"),
                "invalid tablet id"
            );
            let mut seen = BTreeSet::new();
            for key in books.split(',') {
                book(w, key)?;
                ensure!(
                    seen.len() < 64 && seen.insert(key),
                    "duplicate or excessive tablet data"
                );
            }
        }
        Ok(())
    }
    pub(crate) fn ebook_use(
        &mut self,
        w: &World,
        id: u64,
        choices: &[i32],
    ) -> Result<DeviceEffect> {
        ensure!(
            matches!(
                choices,
                [] | [1] | [1, 1 | 2] | [1, 1, 1 | 2] | [4] | [4, 1]
            ),
            "unsupported tablet option"
        );
        let p = self
            .programs
            .iter()
            .find(|p| p.ebook())
            .context("unauthorized tablet")?;
        let old = self.tablet_books(id)?;
        let known = old
            .iter()
            .map(|&key| Ok((key.to_string(), book(w, key)?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let initial = old.join(",");
        let def = w
            .item_definition(w.instance(id).context("missing tablet")?.kind)
            .context("missing tablet data")?;
        let charges = w.tool_charges(id).context("missing tablet charge")?;
        ensure!(
            def.tool_capacity > 0 && charges <= def.tool_capacity,
            "invalid tablet capacity"
        );
        let mut carried = BTreeMap::new();
        for it in w.instances().filter(|it| it.position.is_none()) {
            if w.item_definition(it.kind).is_some_and(|d| d.kind == "BOOK") {
                let key = w.item_id(it.kind);
                carried.insert(key.to_owned(), book(w, key)?);
                ensure!(carried.len() <= 128, "too many books for one scan");
            }
        }
        let candidates = carried
            .keys()
            .filter(|key| !known.contains_key(*key))
            .cloned()
            .collect::<Vec<_>>();
        let lua = p.start()?;
        checked(clock(&lua, w.elapsed_moves() / 100))?;
        checked(setup(&lua, choices, known))?;
        let tablet = checked(lua.create_userdata(Tablet {
            id,
            name: def.name.clone(),
            capacity: def.tool_capacity,
            charges,
            data: initial.clone(),
        }))?;
        let params = checked(lua.create_table())?;
        checked(params.raw_set("user", Reader(carried.into_values().collect())))?;
        checked(params.raw_set("item", tablet.clone()))?;
        let actions: Table = checked(lua.named_registry_value("crt.iuse"))?;
        let callback: Function = checked(actions.raw_get(ACTION))?;
        let spent: u32 = checked(callback.call(params))?;
        let asked: Table = checked(lua.named_registry_value("crt.asked"))?;
        verify_cache(&lua)?;
        let data = checked(tablet.borrow::<Tablet>())?.data.clone();
        if spent > 0 {
            ensure!(
                matches!(choices, [1, 1] | [1, 1, 1]) && spent <= charges && spent % 10 == 0,
                "unexpected tablet cost"
            );
            let limit = usize::try_from(charges / 10)?;
            let count = limit.min(candidates.len());
            ensure!(
                count > 0
                    && count == spent as usize / 10
                    && (choices.len() == 3) == (count < candidates.len()),
                "tablet scan requires confirmation"
            );
            let mut expected = old.into_iter().map(str::to_owned).collect::<Vec<_>>();
            expected.extend(candidates.into_iter().take(count));
            ensure!(
                expected.len() <= 64 && expected.join(",") == data,
                "unauthorized scan result"
            );
            self.storage.save_books(id, &data)?;
        } else {
            ensure!(data == initial, "tablet changed without charge");
            if let Some(question) =
                checked(lua.named_registry_value::<Option<String>>("crt.question"))?
            {
                ensure!(charges >= 10, "tablet needs at least ten charges");
                if choices == [1, 1] {
                    return Ok(DeviceEffect::Menu(LuaMenu {
                        id: ID.into(),
                        title: question.replace('\n', " "),
                        options: BTreeMap::from([
                            (1, ("Yes".into(), String::new())),
                            (2, ("No".into(), String::new())),
                        ]),
                    }));
                }
            }
            if matches!(choices, [] | [1] | [4]) && (choices != [1] || !candidates.is_empty()) {
                let entry: AnyUserData = checked(asked.raw_get(choices.len() + 1))?;
                let list = checked(entry.borrow::<List>())?;
                let mut menu = list.menu.clone();
                menu.id = ID.into();
                if choices == [1] {
                    menu.title = list.help.lines().next().unwrap_or("Scan books").to_owned();
                }
                if choices.is_empty() {
                    menu.title = format!("{} · {} books", menu.title, old.len());
                    for n in [2, 3] {
                        if let Some((label, _)) = menu.options.get_mut(&n) {
                            label.push_str(" (unavailable)");
                        }
                    }
                }
                if choices == [4] {
                    for n in [2, 3, 4] {
                        if let Some((label, _)) = menu.options.get_mut(&n) {
                            label.push_str(" (unavailable)");
                        }
                    }
                }
                return Ok(DeviceEffect::Menu(menu));
            }
        }
        for msg in messages(&lua, ID)? {
            self.message(msg);
        }
        Ok(if spent > 0 {
            DeviceEffect::Scan(spent)
        } else {
            DeviceEffect::Cancel
        })
    }
}
