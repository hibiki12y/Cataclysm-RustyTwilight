//! Where the rules meet the hook bus.
use super::World;
use crate::mods::{Calls, Event, Reply, Stop};
use crate::world::gates;
use anyhow::Result;

impl World<'_> {
    /// The hooks that the rules of this campaign call, and in which order.
    pub(super) fn lua_calls(&self) -> Calls {
        Calls::new(self.in_wave(gates::LUA_HOOK_BUS_REGISTRY), |wave| {
            self.in_wave(wave)
        })
    }
    /// Ask the hooks for permission or values. Without a session or a hook
    /// the answer is the default: allowed, and nothing else.
    #[allow(dead_code)]
    pub(in crate::world) fn lua_ask(&mut self, event: Event<'_>, stop: Stop) -> Result<Reply> {
        match &mut self.lua_session {
            Some(session) => session.ask(event, stop),
            None => Ok(Reply::default()),
        }
    }
    /// Report something that already happened. An error becomes one message.
    #[allow(dead_code)]
    pub(in crate::world) fn lua_notify(&mut self, event: Event<'_>) {
        if let Some(session) = &mut self.lua_session {
            if let Err(e) = session.ask(event, Stop::Never) {
                session.report_error(e);
            }
        }
    }
    /// Hooks that mods registered and this campaign does not call, by mod.
    pub fn lua_waiting_hooks(&self) -> Vec<(&str, Vec<&str>)> {
        self.lua_session
            .as_ref()
            .map_or_else(Vec::new, |session| session.waiting())
    }
}
