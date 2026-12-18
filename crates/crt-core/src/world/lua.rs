//! Bind Lua only to successful world transitions. Generated vehicles are
//! replaced on a candidate fleet and validated by the normal placement code.
use super::World;
use crate::mods::{Event, LuaRuntime, Session, Storage};
use anyhow::{ensure, Result};

impl World<'_> {
    pub fn lua_messages(&self) -> impl Iterator<Item = &str> {
        self.lua_session
            .iter()
            .flat_map(|s| s.messages().iter().map(String::as_str))
    }
    pub(super) fn start_lua_session(&mut self, runtime: &LuaRuntime) -> Result<()> {
        let Some(session) = Session::new(runtime)? else {
            return Ok(());
        };
        ensure!(
            !session.accepts(Event::Map(&[])) || self.fleet.is_some(),
            "vehicle map hook requires enabled vehicles"
        );
        let mut next = self.clone();
        next.lua_session = Some(session);
        next.lua_actors(false)?;
        let ids = next
            .vehicles()
            .filter(|v| v.zone == next.active_zone())
            .map(|v| v.id)
            .collect::<Vec<_>>();
        if !ids.is_empty() {
            next.lua_mapgen(&ids)?;
        }
        *self = next;
        Ok(())
    }
    pub(super) fn restore_lua_session(&mut self, saved: Option<&Storage>) -> Result<()> {
        match (&mut self.lua_session, saved) {
            (None, None) => Ok(()),
            (Some(session), Some(data)) => {
                session.load(data)?;
                self.lua_actors(true)
            }
            _ => anyhow::bail!("changed Lua storage modules"),
        }
    }
    fn lua_actors(&mut self, loaded: bool) -> Result<()> {
        let Some(session) = &mut self.lua_session else {
            return Ok(());
        };
        for actor in &self.zombies {
            session.emit(Event::Monster(actor.kind.id(), loaded))?;
        }
        let zone = self.active_zone().to_owned();
        let names: Vec<_> = self
            .npcs()
            .filter(|n| n.alive() && n.zone == zone)
            .map(|n| n.name.clone())
            .collect();
        for name in names {
            self.lua_actor_event(Event::Npc(&name, loaded))?;
        }
        Ok(())
    }
    pub(super) fn lua_entering_zone(&self, new: &World) -> Result<Option<Session>> {
        let Some(mut session) = self.lua_session.clone() else {
            return Ok(None);
        };
        for actor in &new.zombies {
            session.emit(Event::Monster(actor.kind.id(), false))?;
        }
        Ok(Some(session))
    }
    pub(super) fn lua_actor_event(&mut self, event: Event<'_>) -> Result<()> {
        if let Some(session) = self.lua_session.as_mut() {
            session.emit(event)?;
        }
        Ok(())
    }
    pub(super) fn lua_mapgen(&mut self, ids: &[u32]) -> Result<()> {
        let event = Event::Map(ids);
        if !self.lua_session.as_ref().is_some_and(|s| s.accepts(event)) {
            return Ok(());
        }
        ensure!(
            self.fleet.is_some(),
            "vehicle map hook requires enabled vehicles"
        );
        let mut next = self.clone();
        let edits = next
            .lua_session
            .as_mut()
            .expect("active hook")
            .emit(event)?;
        next.replace_generated_vehicles(&edits)?;
        *self = next;
        Ok(())
    }
}
