//! Isolated BN itrap callbacks. Each invocation gets a read-only projection
//! and one bounded write set. No World, mods, hooks or file loader enter Lua.
use super::{checked, storage::Tripoint, Program, Session};
use crate::Point;
use anyhow::{Context, Result};
use mlua::{AnyUserData, ChunkMode, Error, Function, Lua, Table, UserData, UserDataMethods, Value};

const IDS: [&str; 3] = ["tr_sprinkler", "tr_manhack_hatch", "tr_tesla_wire"];

impl Program {
    pub(in crate::catalog::mods::lua) fn trap_module(&self) -> bool {
        self.id == "bn" && self.scripts.first().is_some_and(|s| s.0 == "lua/traps.lua")
    }
}

pub(in crate::catalog::mods::lua) fn start(lua: &Lua, source: &str) -> mlua::Result<()> {
    let g = lua.globals();
    let game = lua.create_table()?;
    let handlers = lua.create_table()?;
    game.raw_set("itrap_functions", handlers.clone())?;
    g.raw_set("game", game)?;
    for name in [
        "ItypeId",
        "MonsterTypeId",
        "BodyPartTypeId",
        "BodyPartTypeIntId",
        "FieldTypeIntId",
        "FieldTypeId",
        "locale",
        "TimeDuration",
    ] {
        let t = lua.create_table()?;
        let key = match name {
            "locale" => "gettext",
            "TimeDuration" => "from_turns",
            _ => "new",
        };
        t.raw_set(key, lua.create_function(|_, v: Value| Ok(v))?)?;
        g.raw_set(name, t)?;
    }
    lua.load(source)
        .set_mode(ChunkMode::Text)
        .set_name("bn/lua/traps.lua")
        .exec()?;
    for pair in handlers.clone().pairs::<String, Table>() {
        let (id, _) = pair?;
        require(IDS.contains(&id.as_str()))?;
    }
    for id in IDS {
        let entry: Table = handlers.raw_get(id)?;
        let _: Function = entry.raw_get("on_trigger")?;
        require(
            entry
                .raw_get::<_, Option<Function>>("can_trigger")?
                .is_some()
                == (id == IDS[0]),
        )?;
    }
    lua.set_named_registry_value("crt.traps", handlers)
}

fn require(value: bool) -> mlua::Result<()> {
    if value {
        Ok(())
    } else {
        Err(Error::runtime("invalid Lua trap operation"))
    }
}

pub(crate) struct TrapCall<'a> {
    pub id: &'a str,
    pub position: Point,
    pub name: &'a str,
    pub power: u64,
    pub fluid: Option<(&'a str, u16)>,
    pub room: bool,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum TrapResponse {
    Inactive,
    Empty,
    Shock,
    Release,
    Spray(u16),
}

/// Both the distribution grid and the victim are virtual. A callback can
/// only spend once, then deliver one matching torso hit to this victim.
struct Circuit {
    center: Tripoint,
    name: String,
    power: u64,
    paid: bool,
    hit: bool,
}
struct Damage(bool);
impl UserData for Damage {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method_mut("add_damage", |_, d, args: (String, i32, i32, i32, i32)| {
            require(!d.0 && args == ("electric".into(), 30, 0, 0, 1))?;
            d.0 = true;
            Ok(())
        });
    }
}
impl UserData for Circuit {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("grid_at", |lua, c, at: AnyUserData| {
            require(*at.borrow::<Tripoint>()? == c.center)?;
            lua.named_registry_value::<AnyUserData>("crt.trap_grid")
        });
        m.add_method("is_valid", |_, c, ()| Ok(c.power > 0));
        m.add_method("get_resource", |_, c, ()| Ok(c.power));
        m.add_method_mut("mod_resource", |_, c, delta: i32| {
            require(delta == -100 && c.power >= 100 && !c.paid)?;
            c.paid = true;
            c.power -= 100;
            Ok(())
        });
        m.add_method_mut(
            "deal_damage",
            |_, c, (source, part, damage): (Value, String, AnyUserData)| {
                require(
                    source.is_nil()
                        && part == "torso"
                        && c.paid
                        && !c.hit
                        && damage.borrow::<Damage>()?.0,
                )?;
                c.hit = true;
                Ok(())
            },
        );
        m.add_method("disp_name", |_, c, _: (bool, bool)| Ok(c.name.clone()));
    }
}

struct Spray {
    center: Tripoint,
    acid: bool,
    drained: u16,
    cells: Vec<Tripoint>,
}
impl UserData for Spray {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("points_in_radius", |lua, s, (p, r): (AnyUserData, i32)| {
            require(*p.borrow::<Tripoint>()? == s.center && r == 1)?;
            let Tripoint(x, y, z) = s.center;
            lua.create_sequence_from(
                (x - 1..=x + 1).flat_map(|a| (y - 1..=y + 1).map(move |b| Tripoint(a, b, z))),
            )
        });
        m.add_method_mut(
            "add_field_at",
            |_, s, (p, field, n, age): (AnyUserData, String, i32, i32)| {
                let at = *p.borrow::<Tripoint>()?;
                require(
                    s.drained > 0
                        && n == 2
                        && age == 0
                        && at.2 == s.center.2
                        && at.0.abs_diff(s.center.0) <= 1
                        && at.1.abs_diff(s.center.1) <= 1
                        && !s.cells.contains(&at)
                        && field == if s.acid { "fd_acid" } else { "fd_water" },
                )?;
                s.cells.push(at);
                Ok(())
            },
        );
    }
}

fn run(lua: &Lua, call: TrapCall<'_>) -> mlua::Result<TrapResponse> {
    let p = Tripoint(i32::from(call.position.x), i32::from(call.position.y), 0);
    let g = lua.globals();
    let api: Table = g.raw_get("gapi")?;
    api.raw_set(
        "bub_to_abs",
        lua.create_function(move |_, at: AnyUserData| {
            require(*at.borrow::<Tripoint>()? == p)?;
            Ok(p)
        })?,
    )?;
    let params = lua.create_table()?;
    params.raw_set("pos", p)?;
    let grid = lua.create_userdata(Circuit {
        center: p,
        name: call.name.into(),
        power: call.power,
        paid: false,
        hit: false,
    })?;
    let spray = lua.create_userdata(Spray {
        center: p,
        acid: matches!(call.fluid, Some(("acid", _))),
        drained: 0,
        cells: vec![],
    })?;
    let bot = lua.create_table()?;
    match call.id {
        "tr_tesla_wire" => {
            params.raw_set("target", grid.clone())?;
            lua.set_named_registry_value("crt.trap_grid", grid.clone())?;
            api.raw_set(
                "get_distribution_grid_tracker",
                lua.create_function(|lua, ()| {
                    lua.named_registry_value::<AnyUserData>("crt.trap_grid")
                })?,
            )?;
            let kind = lua.create_table()?;
            kind.raw_set("DT_ELECTRIC", "electric")?;
            g.raw_set("DamageType", kind)?;
            let damage = lua.create_table()?;
            damage.raw_set("new", lua.create_function(|_, ()| Ok(Damage(false)))?)?;
            g.raw_set("DamageInstance", damage)?;
        }
        "tr_manhack_hatch" => {
            let room = call.room;
            lua.set_named_registry_value("crt.hatch", bot.clone())?;
            api.raw_set(
                "place_monster_around",
                lua.create_function(move |lua, (id, at, r): (String, AnyUserData, i32)| {
                    require(id == "mon_manhack" && *at.borrow::<Tripoint>()? == p && r == 3)?;
                    let bot: Table = lua.named_registry_value("crt.hatch")?;
                    lua.unset_named_registry_value("crt.hatch")?;
                    Ok(room.then_some(bot))
                })?,
            )?;
        }
        "tr_sprinkler" => {
            lua.set_named_registry_value("crt.spray", spray.clone())?;
            api.raw_set(
                "get_map",
                lua.create_function(|lua, ()| {
                    lua.named_registry_value::<AnyUserData>("crt.spray")
                })?,
            )?;
            let fluid = lua.create_table()?;
            let (kind, n) = call.fluid.unwrap_or(("", 0));
            let name = kind.to_owned();
            fluid.raw_set(
                "fluid_grid_liquid_charges_at",
                lua.create_function(move |_, (at, id): (AnyUserData, String)| {
                    require(*at.borrow::<Tripoint>()? == p.omt())?;
                    Ok(if id == name { n } else { 0 })
                })?,
            )?;
            let name = kind.to_owned();
            fluid.raw_set(
                "drain_fluid_grid_liquid_charges",
                lua.create_function(move |lua, (at, id, request): (AnyUserData, String, i32)| {
                    require(
                        *at.borrow::<Tripoint>()? == p.omt()
                            && id == name
                            && request == 50
                            && n > 0,
                    )?;
                    let view: AnyUserData = lua.named_registry_value("crt.spray")?;
                    let mut state = view.borrow_mut::<Spray>()?;
                    require(state.drained == 0)?;
                    state.drained = n.min(50);
                    Ok(state.drained)
                })?,
            )?;
            g.raw_set("overmapbuffer", fluid)?;
        }
        _ => return Err(Error::runtime("unknown Lua trap")),
    }
    let handlers: Table = lua.named_registry_value("crt.traps")?;
    let entry: Table = handlers.raw_get(call.id)?;
    if let Some(can) = entry.raw_get::<_, Option<Function>>("can_trigger")? {
        let enabled: Value = can.call(params.clone())?;
        require(matches!(enabled, Value::Boolean(_)) && spray.borrow::<Spray>()?.drained == 0)?;
        if matches!(enabled, Value::Boolean(false)) {
            return Ok(TrapResponse::Inactive);
        }
    }
    entry
        .raw_get::<_, Function>("on_trigger")?
        .call::<_, ()>(params)?;
    match call.id {
        "tr_tesla_wire" => {
            let c = grid.borrow::<Circuit>()?;
            require(c.hit == c.paid)?;
            Ok(if c.hit {
                TrapResponse::Shock
            } else {
                TrapResponse::Empty
            })
        }
        "tr_manhack_hatch" => {
            require(lua.named_registry_value::<Value>("crt.hatch")?.is_nil())?;
            if call.room {
                require(bot.raw_get::<_, i32>("friendly")? == -1)?;
            }
            Ok(if call.room {
                TrapResponse::Release
            } else {
                TrapResponse::Empty
            })
        }
        _ => {
            let state = spray.borrow::<Spray>()?;
            require(state.cells.len() == 9 && state.drained > 0)?;
            Ok(TrapResponse::Spray(state.drained))
        }
    }
}

impl Session {
    pub(crate) fn has_trap_module(&self) -> bool {
        self.programs.iter().any(Program::trap_module)
    }
    pub(crate) fn invoke_trap(&self, call: TrapCall<'_>) -> Result<TrapResponse> {
        let program = self
            .programs
            .iter()
            .find(|p| p.trap_module())
            .context("missing trap script")?;
        let lua = program.start()?;
        checked(run(&lua, call))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::mods::lua::sandbox;

    /// Change just the power cost or the hit in BN's actual handler. Both
    /// edits must fail in the projection before the world can apply a debit.
    #[test]
    fn trap_callbacks_cannot_change_the_power_or_damage_budget() {
        let original = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/lua/traps.lua"),
        )
        .unwrap();
        for (from, to) in [
            ("tesla_power_cost = 100", "tesla_power_cost = 99"),
            ("tesla_damage = 30", "tesla_damage = 300"),
            ("grid:mod_resource(-tesla_power_cost)", ""),
        ] {
            let lua = sandbox("bn", true).unwrap();
            let script = original.replace(from, to);
            assert_ne!(script, original);
            start(&lua, &script).unwrap();
            assert!(run(
                &lua,
                TrapCall {
                    id: "tr_tesla_wire",
                    position: Point { x: 8, y: 8 },
                    name: "victim",
                    power: 100,
                    fluid: None,
                    room: false
                }
            )
            .is_err());
        }
    }

    /// The core exception must never run preload, main, finalize or a
    /// neighboring module. Verify the real package's frozen source list.
    #[test]
    fn trap_callbacks_freeze_only_the_selected_file() {
        let index = crate::mods::ModIndex::discover(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"),
        )
        .unwrap();
        let bn = &index.entries()["bn"];
        assert!(Program::read(bn, false).is_err());
        let module = Program::read(bn, true).unwrap();
        assert_eq!(module.scripts.len(), 1);
        assert_eq!(module.scripts[0].0, "lua/traps.lua");
        let lua = module.start().unwrap();
        let g = lua.globals();
        for name in ["require", "os", "io", "dofile", "loadfile"] {
            assert!(g.raw_get::<_, Value>(name).unwrap().is_nil());
        }
        let game: Table = g.raw_get("game").unwrap();
        assert!(game.raw_get::<_, Value>("add_hook").unwrap().is_nil());
    }
}
