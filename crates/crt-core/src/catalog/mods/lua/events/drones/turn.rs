//! Run a single AI/attitude pair looking only one square ahead. Revalidate
//! the requested destination in the world before spending the movement credit.
use super::{api, checked, messages, validate_actor, AiState, Session, Tripoint, ID};
use crate::{Direction, Point, World};
use anyhow::{ensure, Context, Result};
use mlua::{AnyUserData, Error, Function, Lua, Table, UserData, UserDataMethods, Value};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DroneOrder {
    #[default]
    Wait,
    Move(Point),
    Attack,
    Normal,
}
struct Board(u16);
impl UserData for Board {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_map_size", |_, b, ()| Ok(b.0));
        for key in ["bub_to_abs", "abs_to_bub"] {
            m.add_method(key, |_, _, p: AnyUserData| Ok(*p.borrow::<Tripoint>()?));
        }
    }
}
struct Actor {
    pos: Tripoint,
    target: Tripoint,
    open: Vec<Tripoint>,
    hp: u16,
    max: u16,
    state: AiState,
    order: DroneOrder,
}
impl UserData for Actor {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_pos_ms", |_, a, ()| Ok(a.pos));
        m.add_method("get_hp", |_, a, ()| Ok(a.hp));
        m.add_method("get_hp_max", |_, a, ()| Ok(a.max));
        m.add_method("get_items", |lua, _, ()| lua.create_table());
        m.add_method("has_effect", |_, a, s: String| {
            Ok(s == "hit_by_player" && a.hp < a.max)
        });
        m.add_method("get_value", |_, a, k: String| {
            Ok(a.state.value(&k).unwrap_or("").to_owned())
        });
        m.add_method_mut("set_value", |_, a, (k, s): (String, String)| {
            if k.len() > 64 || s.len() > 64 || a.state.values.len() > 16 {
                return Err(Error::runtime("excess drone state"));
            }
            a.state.values.insert(k, s);
            Ok(())
        });
        m.add_method("mod_moves", |_, _, n: i32| {
            if matches!(n, -30 | -50 | -100) {
                Ok(())
            } else {
                Err(Error::runtime("invalid drone moves"))
            }
        });
        m.add_method("set_target", |_, _, v: AnyUserData| {
            v.borrow::<super::Avatar>()?;
            Ok(())
        });
        m.add_method_mut("run_normal_ai_turn", |_, a, ()| {
            a.order = DroneOrder::Normal;
            Ok(())
        });
        m.add_method_mut(
            "move_to",
            |_, a, (dest, force, attack, scale): (AnyUserData, bool, bool, f64)| {
                let p = *dest.borrow::<Tripoint>()?;
                if a.order != DroneOrder::Wait
                    || force
                    || scale != 1.0
                    || p.2 != a.pos.2
                    || p.0.abs_diff(a.pos.0).max(p.1.abs_diff(a.pos.1)) != 1
                {
                    return Err(Error::runtime("invalid drone move"));
                }
                if attack && p == a.target {
                    a.order = DroneOrder::Attack;
                    return Ok(true);
                }
                if !a.open.contains(&p) {
                    return Ok(false);
                }
                a.order = DroneOrder::Move(Point {
                    x: p.0 as u16,
                    y: p.1 as u16,
                });
                Ok(true)
            },
        );
    }
}
fn install(lua: &Lua, here: &World, now: u64, idx: usize) -> mlua::Result<()> {
    let map = here.map();
    let target = Tripoint::new(here.player(), map.elevation());
    let g = api(lua, target)?;
    lua.set_named_registry_value("crt.map", Board(map.width().max(map.height())))?;
    g.raw_set(
        "get_creature_at",
        lua.create_function(move |lua, (p, _): (AnyUserData, bool)| {
            if *p.borrow::<Tripoint>()? == target {
                lua.named_registry_value::<Value>("crt.avatar")
            } else {
                Ok(Value::Nil)
            }
        })?,
    )?;
    g.raw_set(
        "rng",
        lua.create_function(move |_, (a, b): (i32, i32)| {
            if (a, b) != (1, 4) {
                return Err(Error::runtime("unexpected dance roll"));
            }
            Ok((now / 100 + idx as u64) % 4 + 1)
        })?,
    )?;
    g.raw_set(
        "play_variant_sound",
        lua.create_function(
            |lua, (event, variant, volume, _): (String, String, u32, bool)| {
                if event != "music" || variant != "dancer" || volume != 30 {
                    return Err(Error::runtime("invalid dance sound"));
                }
                let log: Table = lua.named_registry_value("crt.log")?;
                if log.raw_len() >= 64 {
                    return Err(Error::runtime("excess dance sound"));
                }
                log.raw_push("[info] ♪ dancer ♪")
            },
        )?,
    )?;
    Ok(())
}
impl Session {
    pub(crate) fn drone_turn(
        &mut self,
        w: &World,
        i: usize,
        now: u64,
        state: AiState,
    ) -> Result<(DroneOrder, AiState)> {
        let actor = &w.monsters()[i];
        let d = actor.definition.context("missing robot")?;
        let dancer = d.id == "mon_lua_dancer";
        let (action, attitude) = if dancer {
            ("lua_ai_dance", "lua_attitude_dance")
        } else {
            ("lua_ai_debug_seek", "lua_attitude_debug_mode")
        };
        let p = self
            .programs
            .iter()
            .find(|p| p.drone_mod())
            .context("unbound robot")?;
        let lua = p.start()?;
        self.storage.apply(ID, &lua)?;
        checked(install(&lua, w, now, i))?;
        let z = w.map().elevation();
        let open = Direction::ALL
            .into_iter()
            .filter_map(|dir| actor.position.neighbor(dir))
            .filter(|&p| {
                w.map().standing_cost(p).is_some()
                    && p != w.player()
                    && w.npc_at(p).is_none()
                    && w.vehicle_at(p).is_none()
                    && w.monsters().iter().all(|m| m.position != p)
            })
            .map(|p| Tripoint::new(p, z))
            .collect();
        let bot = checked(lua.create_userdata(Actor {
            pos: Tripoint::new(actor.position, z),
            target: Tripoint::new(w.player(), z),
            open,
            hp: actor.hp,
            max: d.hp,
            state,
            order: DroneOrder::Wait,
        }))?;
        let attitudes: Table = checked(lua.named_registry_value("monster_attitude_functions"))?;
        let ai: Table = checked(lua.named_registry_value("monster_ai_functions"))?;
        let react: Function = checked(attitudes.raw_get(attitude))?;
        let run: Function = checked(ai.raw_get(action))?;
        let avatar: AnyUserData = checked(lua.named_registry_value("crt.avatar"))?;
        let attitude: String = checked(react.call((bot.clone(), avatar)))?;
        ensure!(
            checked(run.call::<_, bool>(bot.clone()))?,
            "unhandled robot turn"
        );
        let mut result = checked(bot.take::<Actor>())?;
        validate_actor(&result.state.values, action)?;
        if dancer {
            result.state.validate_dance_anchor(w.map())?;
            ensure!(
                result.order != DroneOrder::Attack
                    && (result.order != DroneOrder::Normal
                        || actor.hp < d.hp
                        || result.state.value("lua_dance_angry") == Some("1")),
                "invalid dancer action"
            );
        } else {
            let mode = match attitude.as_str() {
                "MATT_ATTACK" => "attack",
                "MATT_FOLLOW" => "follow",
                "MATT_IGNORE" => "ignore",
                _ => anyhow::bail!("invalid drone attitude"),
            };
            ensure!(
                !matches!(result.order, DroneOrder::Normal)
                    && (mode != "ignore" || result.order == DroneOrder::Wait)
                    && (result.order != DroneOrder::Attack || mode == "attack"),
                "invalid drone command"
            );
            result
                .state
                .values
                .insert("lua_ai_mode".into(), mode.into());
        }
        for msg in messages(&lua, ID)? {
            self.message(msg)
        }
        Ok((result.order, result.state))
    }
}
