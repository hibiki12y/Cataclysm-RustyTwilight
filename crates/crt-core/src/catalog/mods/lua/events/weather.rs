//! A weather event can only change the installed energy reserve. Run each
//! callback on a candidate value and commit once every handler succeeds.
use super::{
    checked, dispatch,
    registry::{Bus, Host},
    Program, Session, Stop, Storage,
};
use anyhow::{Context, Result};
use mlua::{AnyUserData, Error, Lua, Table, UserData, UserDataMethods};

#[derive(Clone, Copy)]
struct Energy(i64);
impl UserData for Energy {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("to_joule", |_, e, ()| Ok(e.0));
    }
}
struct Avatar {
    installed: bool,
    power: i64,
    capacity: i64,
}
impl UserData for Avatar {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("has_bionics", |_, a, ()| Ok(a.installed));
        m.add_method("get_power_level", |_, a, ()| Ok(Energy(a.power)));
        m.add_method("get_max_power_level", |_, a, ()| Ok(Energy(a.capacity)));
        m.add_method_mut("mod_power_level", |_, a, v: AnyUserData| {
            let delta = v.borrow::<Energy>()?.0;
            a.power = a
                .power
                .checked_add(delta)
                .filter(|n| (0..=a.capacity).contains(n))
                .ok_or_else(|| Error::runtime("Lua bionic power out of range"))?;
            Ok(())
        });
    }
}
/// The globals and parameters that a weather hook reads in this VM.
fn setup<'lua>(lua: &'lua Lua, id: &str, avatar: Avatar) -> mlua::Result<Table<'lua>> {
    let energy = lua.create_table()?;
    energy.raw_set(
        "from_joule",
        lua.create_function(|_, n: i64| Ok(Energy(n)))?,
    )?;
    lua.globals().raw_set("Energy", energy)?;
    let api: Table = lua.globals().raw_get("gapi")?;
    let user = lua.create_userdata(avatar)?;
    lua.set_named_registry_value("crt.avatar", user)?;
    api.raw_set(
        "get_avatar",
        lua.create_function(|lua, ()| lua.named_registry_value::<AnyUserData>("crt.avatar"))?,
    )?;
    let params = lua.create_table()?;
    params.raw_set("weather_id", id)?;
    Ok(params)
}
fn run(lua: &Lua, id: &str, avatar: Avatar) -> mlua::Result<(i64, Vec<String>)> {
    let log: Table = lua.named_registry_value("crt.log")?;
    super::clear_list(&log)?;
    let params = setup(lua, id, avatar)?;
    dispatch(lua, "on_weather_updated", params)?;
    let user: AnyUserData = lua.named_registry_value("crt.avatar")?;
    let power = user.borrow::<Avatar>()?.power;
    Ok((power, log.sequence_values().collect::<mlua::Result<_>>()?))
}
/// One power reserve that passes from call to call, whichever mod it is.
struct Weather<'a> {
    id: &'a str,
    installed: bool,
    power: i64,
    capacity: i64,
    storage: Storage,
    persistent: &'a [Program],
}
impl Weather<'_> {
    fn persistent(&self, program: &Program) -> bool {
        self.persistent.iter().any(|p| p.id == program.id)
    }
}
impl Host for Weather<'_> {
    fn start(&mut self, program: &Program) -> Result<Lua> {
        let lua = program.start()?;
        if self.persistent(program) {
            self.storage.apply(&program.id, &lua)?;
        }
        Ok(lua)
    }
    fn params<'lua>(&mut self, lua: &'lua Lua, _name: &str) -> mlua::Result<Table<'lua>> {
        let avatar = Avatar {
            installed: self.installed,
            power: self.power,
            capacity: self.capacity,
        };
        setup(lua, self.id, avatar)
    }
    fn after(&mut self, lua: &Lua, _name: &str) -> Result<()> {
        let user: AnyUserData = checked(lua.named_registry_value("crt.avatar"))?;
        self.power = checked(user.borrow::<Avatar>())?.power;
        Ok(())
    }
    fn before(&mut self, lua: &Lua, _switched: bool) -> Result<()> {
        // A new VM gets the reserve with its parameters.
        if let Some(user) = checked(lua.named_registry_value::<Option<AnyUserData>>("crt.avatar"))?
        {
            checked(user.borrow_mut::<Avatar>())?.power = self.power;
        }
        Ok(())
    }
}
impl Session {
    pub(crate) fn has_weather(&self) -> bool {
        !self.weather.is_empty()
    }
    pub(crate) fn weather_update(
        &mut self,
        id: &str,
        installed: bool,
        power: u64,
        capacity: u64,
    ) -> Result<u64> {
        let mut power = i64::try_from(power)?;
        let capacity = i64::try_from(capacity)?;
        if self.calls.shared() {
            let weather = self.weather.clone();
            let programs = self.programs.clone();
            let mut host = Weather {
                id,
                installed,
                power,
                capacity,
                storage: self.storage.clone(),
                persistent: &programs,
            };
            let mut bus = Bus::new(&weather);
            let name = "on_weather_updated";
            bus.run(
                name,
                "weather hook",
                Stop::Never,
                true,
                false,
                |_| true,
                &mut host,
            )?;
            let out = bus.finish();
            for (_, program, lua) in out.ran {
                if host.persistent(program) {
                    host.storage.capture(&program.id, &lua)?;
                }
            }
            self.storage = host.storage;
            for line in out.log {
                self.message(line);
            }
            return Ok(u64::try_from(host.power)?);
        }
        let mut logs = vec![];
        let mut storage = self.storage.clone();
        for program in self.weather.iter() {
            let lua = program.start()?;
            let persistent = self.programs.iter().any(|p| p.id == program.id);
            if persistent {
                storage.apply(&program.id, &lua)?;
            }
            let (next, log) = checked(run(
                &lua,
                id,
                Avatar {
                    installed,
                    power,
                    capacity,
                },
            ))
            .with_context(|| format!("{} weather hook", program.id))?;
            if persistent {
                storage.capture(&program.id, &lua)?;
            }
            logs.extend(
                log.into_iter()
                    .map(|line| format!("{}: {line}", program.id)),
            );
            power = next;
        }
        self.storage = storage;
        for line in logs {
            self.message(line);
        }
        Ok(u64::try_from(power)?)
    }
}
