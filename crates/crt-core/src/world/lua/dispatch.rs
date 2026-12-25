//! Where the rules meet the hook bus.
use super::{Subject, World};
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
    /// O(1) check whether any active, wave-enabled mod listens to `name`.
    #[inline]
    pub(in crate::world) fn lua_hears(&self, name: &str) -> bool {
        self.lua_session
            .as_ref()
            .is_some_and(|session| session.hears_name(name))
    }
    /// Ask two independent hooks sequentially on one shared `Bus` so each mod
    /// spins up its VM and captures `Storage` at most once per step.
    pub(in crate::world) fn lua_ask_pair_for(
        &mut self,
        subject: Subject,
        first: Event<'_>,
        second: Event<'_>,
        stop: Stop,
    ) -> Result<bool> {
        self.lua_run(subject, |session, live| {
            let result = session.ask_pair_live(first, second, stop, live);
            if result.is_err() {
                if let Some(live) = live {
                    live.fail();
                }
            }
            result
        })
        .unwrap_or(Ok(true))
    }
    /// Ask the hooks for permission or values. Without a session or a hook
    /// the answer is the default: allowed, and nothing else.
    #[allow(dead_code)]
    pub(in crate::world) fn lua_ask(&mut self, event: Event<'_>, stop: Stop) -> Result<Reply> {
        self.lua_ask_for(Subject::default(), event, stop)
    }
    /// Ask the hooks with an explicit event subject for live object handles.
    pub(in crate::world) fn lua_ask_for(
        &mut self,
        subject: Subject,
        event: Event<'_>,
        stop: Stop,
    ) -> Result<Reply> {
        self.lua_run(subject, |session, live| {
            let result = session.ask_live(event, stop, live);
            if result.is_err() {
                if let Some(live) = live {
                    live.fail();
                }
            }
            result
        })
        .unwrap_or_else(|| Ok(Reply::default()))
    }
    /// Report something that already happened. An error becomes one message.
    #[allow(dead_code)]
    pub(in crate::world) fn lua_notify(&mut self, event: Event<'_>) {
        self.lua_notify_for(Subject::default(), event);
    }
    /// Report something that already happened with an explicit event subject.
    pub(in crate::world) fn lua_notify_for(&mut self, subject: Subject, event: Event<'_>) {
        self.lua_run(subject, |session, live| {
            if let Err(e) = session.ask_live(event, Stop::Never, live) {
                if let Some(live) = live {
                    live.fail();
                }
                session.report_error(e);
            }
        });
    }
    /// Hooks that mods registered and this campaign does not call, by mod.
    pub fn lua_waiting_hooks(&self) -> Vec<(&str, Vec<&str>)> {
        self.lua_session
            .as_ref()
            .map_or_else(Vec::new, |session| session.waiting())
    }
}
