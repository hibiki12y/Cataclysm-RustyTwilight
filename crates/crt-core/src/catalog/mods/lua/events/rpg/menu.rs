//! Run the bundled main menu and one supported submenu. Translate rows
//! back to the original ids after sorting classes and filtering operations.
use super::{bindings::Player, checked, classes::rows, LuaMenu, Session, World, ACTION, ID};
use crate::mods::RpgProgress;
use anyhow::{ensure, Context};
use mlua::{AnyUserData, Error, Function, Lua, Result, Table, UserData, UserDataMethods};

#[derive(Clone, Default)]
struct List(LuaMenu);
fn label(s: String) -> Result<String> {
    let mut out = String::new();
    let mut rest = super::super::skills::line(s)?;
    while let Some(pos) = rest.find('<') {
        out.push_str(&rest[..pos]);
        let Some(end) = rest[pos..].find('>') else {
            return Err(Error::runtime("invalid RPG markup"));
        };
        let tag = &rest[pos..=pos + end];
        if tag != "</color>" && !tag.starts_with("<color_") {
            return Err(Error::runtime("unsupported RPG tag"));
        }
        rest = rest.split_off(pos + end + 1);
    }
    out.push_str(&rest);
    super::super::skills::line(out)
}
impl List {
    fn add(&mut self, n: i32, s: String, desc: String) -> Result<()> {
        if n != 1 + self.0.options.len() as i32 || n > 64 {
            return Err(Error::runtime("invalid RPG choice"));
        }
        let mut text = label(s)?;
        if let Some((name, missing)) = text.split_once(" - ") {
            let mut missing = missing.split(", ").collect::<Vec<_>>();
            missing.sort_unstable();
            text = format!("{name} - {}", missing.join(", "));
        }
        self.0
            .options
            .insert(n, (text, super::super::skills::text(desc)?));
        Ok(())
    }
    fn ask(&self, lua: &Lua) -> Result<i32> {
        let asked: Table = lua.named_registry_value("crt.asked")?;
        let answers: Table = lua.named_registry_value("crt.answers")?;
        if asked.raw_len() >= 3 {
            return Err(Error::runtime("too many RPG menus"));
        }
        let who: AnyUserData = lua.named_registry_value("crt.avatar")?;
        let player = who.borrow::<Player>()?;
        let mut options = self.0.options.iter().collect::<Vec<_>>();
        let mut title = self.0.title.clone();
        if title == "=== [SYSTEM] ===" {
            options.retain(|(_, (s, _))| {
                s == "Close"
                    || (s == "Manage Class"
                        && (player.can_abandon
                            || !rows(player.class.as_deref(), player.extended).is_empty()))
                    || s.starts_with("Assign Stats (")
                    || (!player.labels.is_empty()
                        && (s.starts_with("Assign Traits (") || s == "Manage Traits"))
            });
            if player.class.is_some() {
                options.sort_by_key(|(_, (s, _))| {
                    if s.starts_with("Assign Stats (") {
                        0
                    } else if s == "Manage Class" {
                        1
                    } else {
                        2
                    }
                });
            }
            let class = player
                .class
                .as_deref()
                .unwrap_or("None")
                .trim_start_matches("RPG_");
            title = format!(
                "[System]  Lv {}  XP {}  {}  +{}",
                player.values["rpg_level"],
                player.values["rpg_exp"],
                class,
                player.values["rpg_stat_points"]
            );
        } else if title == "=== Select Class ===" {
            let classes = rows(player.class.as_deref(), player.extended);
            let abandon = player.can_abandon && player.class.is_some();
            options.retain(|(_, (s, _))| abandon || s != "✖ Abandon class");
            let rank = |s: &str| {
                classes
                    .iter()
                    .position(|(_, name, _)| s.contains(name))
                    .unwrap_or(classes.len())
            };
            options.sort_by_key(|(_, (s, _))| rank(s));
            if options.len() != classes.len() + 1 + usize::from(abandon)
                || abandon && options[classes.len()].1 .0 != "✖ Abandon class"
                || options.last().map(|(_, (s, _))| s.as_str()) != Some("← Back")
                || options[..classes.len()]
                    .iter()
                    .enumerate()
                    .any(|(i, (_, (s, _)))| rank(s) != i)
            {
                return Err(Error::runtime("invalid RPG class list"));
            }
        } else if title.starts_with("=== Select Trait (") && !player.labels.is_empty() {
            // Lua pairs() does not promise a stable order. Resolve each label
            // to a catalog id, then map the chosen row to its native index.
            let count = player.labels.len();
            let rank = |text: &str| {
                if text.starts_with("✖ Reset Traits") {
                    return count;
                }
                if text == "← Back" {
                    return count + 1;
                }
                player
                    .labels
                    .values()
                    .position(|(name, _)| text.contains(name))
                    .unwrap_or(count + 2)
            };
            options.sort_by_key(|(_, (s, _))| rank(s));
            if options.len() != count + 2
                || options
                    .iter()
                    .enumerate()
                    .any(|(n, (_, (s, _)))| rank(s) != n)
            {
                return Err(Error::runtime("invalid RPG trait menu"));
            }
        } else if !title.starts_with("=== Assign Stat Points (") || options.len() != 5 {
            return Err(Error::runtime("unsupported RPG menu"));
        }
        let menu = LuaMenu {
            id: ID.into(),
            title,
            options: options
                .iter()
                .enumerate()
                .map(|(i, (_, entry))| (i as i32 + 1, (*entry).clone()))
                .collect(),
        };
        asked.raw_push(menu)?;
        let Some(answer) = answers.raw_get::<_, Option<usize>>(asked.raw_len())? else {
            return Ok(-1);
        };
        options
            .get(answer.wrapping_sub(1))
            .map(|(id, _)| **id)
            .ok_or_else(|| Error::runtime("invalid RPG selection"))
    }
}
impl UserData for List {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method_mut("title", |_, l, s: String| {
            l.0.title = label(s)?;
            Ok(())
        });
        m.add_method("text", |_, _, s: String| {
            if s.len() > 16384 || s.chars().any(|c| c.is_control() && c != '\n') {
                return Err(Error::runtime("invalid RPG text"));
            }
            Ok(())
        });
        m.add_method("desc_enabled", |_, _, _: bool| Ok(()));
        m.add_method_mut("add", |_, l, (n, s): (i32, String)| {
            l.add(n, s, String::new())
        });
        m.add_method_mut("add_w_desc", |_, l, (n, s, d): (i32, String, String)| {
            l.add(n, s, d)
        });
        m.add_method("query", |lua, l, ()| l.ask(lua));
    }
}
fn install(lua: &Lua, answers: &[i32]) -> Result<()> {
    let list = lua.create_table()?;
    list.raw_set("new", lua.create_function(|_, ()| Ok(List::default()))?)?;
    lua.globals().raw_set("UiList", list)?;
    lua.set_named_registry_value("crt.asked", lua.create_table()?)?;
    lua.set_named_registry_value(
        "crt.answers",
        lua.create_sequence_from(answers.iter().copied())?,
    )
}
fn selection(
    lua: &Lua,
    world: &World,
    r: &mut RpgProgress,
    choice: &[i32],
    player: &Player,
) -> anyhow::Result<()> {
    let [first, n] = *choice else {
        anyhow::bail!("missing RPG selection")
    };
    let i = usize::try_from(n - 1)?;
    let class_menu = if r.class.is_some() && r.points > 0 {
        2
    } else {
        1
    };
    if r.traits.is_some() && first == 2 + i32::from(r.points > 0) {
        return r.select_trait(lua, world, i, player);
    }
    if first == class_menu {
        let classes = rows(r.class.as_deref(), r.shared_kills.is_some());
        let can_abandon = player.can_abandon && r.class.is_some();
        ensure!(
            (!classes.is_empty() || can_abandon) && i <= classes.len() + usize::from(can_abandon),
            "invalid RPG class choice"
        );
        let abandon = can_abandon && i == classes.len();
        ensure!(player.abandoned == abandon, "invalid RPG class penalty");
        if abandon {
            ensure!(
                player.removed == r.class && player.class.is_none(),
                "invalid RPG abandonment"
            );
            r.class = None;
            r.damaged_soul_until = Some(
                world
                    .elapsed_moves()
                    .checked_add(super::SOUL_MOVES)
                    .context("RPG effect overflow")?,
            );
        } else if let Some(&(id, _, _)) = classes.get(i) {
            if r.eligible(lua, world, id)? {
                ensure!(player.removed == r.class, "invalid RPG replacement");
                r.class = Some(id.into());
            }
        }
    } else {
        ensure!(
            first == if r.class.is_some() { 1 } else { 2 } && r.points > 0 && i <= 4,
            "unavailable RPG points"
        );
        if i < 4 {
            r.assigned[i] += 1;
            r.points -= 1;
        }
    }
    r.check_projection(player)
}
impl Session {
    pub(crate) fn rpg_use(
        &mut self,
        world: &World,
        choices: &[i32],
    ) -> anyhow::Result<Option<LuaMenu>> {
        ensure!(
            choices.len() <= 2 && choices.iter().all(|&n| (1..=64).contains(&n)),
            "invalid RPG choices"
        );
        let mut r = self.rpg.clone().context("missing RPG state")?;
        let lua = self.rpg_vm(&r, Some(world), false, true)?;
        checked(install(&lua, choices))?;
        let avatar: AnyUserData = checked(lua.named_registry_value("crt.avatar"))?;
        let params = checked(lua.create_table())?;
        checked(params.raw_set("user", avatar.clone()))?;
        let actions: Table = checked(lua.named_registry_value("crt.iuse"))?;
        let f: Function = checked(actions.raw_get(ACTION))?;
        ensure!(
            checked(f.call::<_, i32>(params))? == 0,
            "unexpected RPG charge"
        );
        let menus: Table = checked(lua.named_registry_value("crt.asked"))?;
        ensure!(
            menus.raw_len() >= choices.len().max(1),
            "unexpected RPG input"
        );
        let player = checked(avatar.borrow::<Player>())?;
        if choices.len() < 2 {
            r.check_projection(&player)?;
            if menus.raw_len() == choices.len() {
                return Ok(None);
            }
            let dialog: AnyUserData = checked(menus.raw_get(choices.len() + 1))?;
            let menu = checked(dialog.borrow::<LuaMenu>())?.clone();
            return Ok(Some(menu));
        }
        selection(&lua, world, &mut r, choices, &player)?;
        drop(player);
        r.validate(&lua, world)?;
        r.refresh(&lua, &avatar)?;
        self.finish_rpg(&lua, r)?;
        Ok(None)
    }
}
