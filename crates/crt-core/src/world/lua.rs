//! Bind Lua only to successful world transitions. Generated vehicles are
//! replaced on a candidate fleet and validated by the normal placement code.
mod ai;
mod api;
mod appearance;
mod callbacks;
mod character;
mod civilians;
mod creature;
mod devices;
mod dispatch;
mod drones;
mod examine;
mod rpg;
mod tables;
mod world;
use super::World;
use crate::mods::{Event, LuaRuntime, Session, Storage};
use anyhow::{ensure, Result};
pub(super) use api::Subject;
pub(super) use creature::ask_evolve;

impl World<'_> {
    pub(super) fn lua_weather(&mut self, id: &str) {
        let power = self.bionic_power_j();
        let capacity = self.bionic_capacity_j();
        let installed = self.installed_bionics().next().is_some();
        if let Some(session) = &mut self.lua_session {
            match session.weather_update(id, installed, power, capacity) {
                Ok(new_power) => self.apply_lua_charge(new_power),
                Err(e) => session.report_error(e),
            }
        }
        self.lua_weather_changed(id);
    }
    pub fn lua_messages(&self) -> impl Iterator<Item = &str> {
        self.lua_session
            .iter()
            .flat_map(|s| s.messages().iter().map(String::as_str))
    }
    /// Add a Lua diagnostic line (such as a failed mapgen function) if a
    /// session is active.
    pub fn add_lua_notice(&mut self, text: String) {
        if let Some(session) = &mut self.lua_session {
            session.notice(text);
        }
    }
    pub(super) fn start_lua_session(
        &mut self,
        runtime: &LuaRuntime,
        restoring: bool,
    ) -> Result<()> {
        let Some(session) = Session::new(runtime, self.lua_calls())? else {
            return Ok(());
        };
        ensure!(
            !session.accepts(Event::Map(&[])) || self.fleet.is_some(),
            "vehicle map hook requires enabled vehicles"
        );
        ensure!(
            session.skills.is_empty() || self.training.is_some(),
            "Lua skill callbacks require a campaign with training"
        );
        ensure!(
            !session.has_dialogue() || self.community_enabled(),
            "Lua dialogue requires a campaign with NPCs"
        );
        ensure!(
            !session.has_haircut() || self.mutations_enabled(),
            "Lua haircut tools require a campaign with mutations"
        );
        let mut next = self.clone();
        let mut session = session;
        let zone = next.active_zone().to_owned();
        session.populate_civilians(&mut next, &zone, self.civilian_seed(), 0)?;
        session.bind_remotes(next.active_zone(), &next, 0)?;
        next.lua_session = Some(session);
        next.start_callback_kit()?;
        next.start_rpg()?;
        let imported = next.lua_import.is_some();
        next.settle_lua_import();
        next.lua_trait_baseline();
        if !imported && !restoring {
            next.lua_gain_starting_traits();
        }
        next.lua_actors(false)?;
        let ids = next
            .vehicles()
            .filter(|v| v.zone == next.active_zone())
            .map(|v| v.id)
            .collect::<Vec<_>>();
        if !ids.is_empty() {
            next.replace_generated_vehicles_at_start(&ids)?;
        }
        *self = next;
        Ok(())
    }
    pub(super) fn restore_lua_session(&mut self, saved: Option<&Storage>) -> Result<()> {
        match (&mut self.lua_session, saved) {
            (None, None) => Ok(()),
            (Some(session), None) if !session.has_storage() => {
                self.lua_trait_baseline();
                Ok(())
            }
            (Some(session), Some(data)) => {
                session.load(data, self.elapsed_moves / 100)?;
                self.validate_lua_devices()?;
                self.validate_drone_history(data)?;
                self.restore_rpg()?;
                self.lua_trait_baseline();
                self.lua_actors(true)
            }
            _ => anyhow::bail!("changed Lua storage modules"),
        }
    }
    /// The RPG mod took its character variables. All saved mod tables stay
    /// unrun/unrestored and are named in messages.
    fn settle_lua_import(&mut self) {
        let Some(mut state) = self.lua_import.take() else {
            return;
        };
        state.clear_variables();
        self.lua_import = (!state.is_empty()).then_some(state);
        let notices = self.lua_import_notices();
        if let Some(session) = self.lua_session.as_mut() {
            for line in notices {
                session.notice(line);
            }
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
    pub(super) fn lua_entering_zone(&self, id: &str, new: &World) -> Result<Option<Session>> {
        let Some(mut session) = self.lua_session.clone() else {
            return Ok(None);
        };
        session.bind_remotes(id, new, self.items.last_id)?;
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
    /// The map hook on the start zone, whose cars may have their loot
    /// already. BN's replace_vehicle removes the old vehicle with its cargo
    /// and the new one is filled. Lua starts before the first turn, so all
    /// cargo of a map that CRT made is generated loot.
    fn replace_generated_vehicles_at_start(&mut self, ids: &[u32]) -> Result<()> {
        let restock = self.in_wave(crate::world::gates::VEH_LOOT) && self.map.native.is_none();
        let replaced = self.lua_map_hook(ids, restock)?;
        if restock {
            self.stock_vehicles(&replaced, self.civilian_seed())?;
        }
        Ok(())
    }
    /// Returns the vehicles that the hook replaced.
    pub(super) fn lua_map_hook(&mut self, ids: &[u32], discard_cargo: bool) -> Result<Vec<u32>> {
        let event = Event::Map(ids);
        if !self.lua_session.as_ref().is_some_and(|s| s.accepts(event)) {
            return Ok(vec![]);
        }
        ensure!(
            self.fleet.is_some(),
            "vehicle map hook requires enabled vehicles"
        );
        let mut next = self.clone();
        let mut edits = next
            .lua_session
            .as_mut()
            .expect("active hook")
            .emit(event)?;
        // Other vehicles have numbers after its decks, so it stays.
        edits.retain(|&id, _| !next.vehicle(id).is_some_and(Vehicle::has_decks));
        next.replace_generated_vehicles(&edits, discard_cargo)?;
        *self = next;
        Ok(edits.keys().copied().collect())
    }
}

impl World<'_> {
    pub fn lua_skills(&self) -> &[String] {
        self.lua_session.as_ref().map_or(&[], |s| &s.skills)
    }
    /// Reads must be pure, including sidebar callbacks and confirmation prompts.
    pub fn lua_skill_info(&self, id: &str) -> Result<crate::mods::SkillDisplay> {
        use anyhow::Context;
        self.lua_session
            .clone()
            .context("Lua disabled")?
            .skill_display(self.training().context("training disabled")?, id, false)
    }
    /// The caller explicitly confirms the purchase shown by lua_skill_info.
    pub fn lua_raise_skill(&mut self, id: &str) -> Result<()> {
        use anyhow::Context;
        ensure!(self.hp > 0, "the survivor is dead");
        let preview = self.lua_skill_info(id)?;
        ensure!(
            preview.handled && preview.question.is_some(),
            "skill has no purchase offer"
        );
        let mut next = self.lua_session.clone().context("Lua disabled")?;
        let t = self.training.as_mut().context("training disabled")?;
        let display = next.skill_display(t, id, true)?;
        ensure!(
            display.question == preview.question && display.level == preview.level,
            "Lua skill offer changed"
        );
        ensure!(
            t.skills.len() < 4096 || t.skills.contains_key(id),
            "too many skills"
        );
        let level = display.level + 1;
        let equivalent = t.required(id) - t.practice.get(id).copied().unwrap_or(0);
        t.experience = t
            .experience
            .checked_add(u64::from(equivalent))
            .context("skill XP overflow")?;
        t.skills.insert(id.into(), level);
        t.practice.remove(id);
        t.update_recovery(id);
        if id == "melee" {
            self.survivor.as_mut().expect("training survivor").melee = level;
        }
        self.lua_session = Some(next);
        Ok(())
    }
}

impl World<'_> {
    pub fn has_lua_dialogue(&self) -> bool {
        self.lua_session.as_ref().is_some_and(Session::has_dialogue)
    }
    pub fn lua_start_menu(&self) -> Option<&crate::mods::LuaMenu> {
        self.lua_session.as_ref()?.startup_menu()
    }
    pub fn lua_choose_start(&mut self, id: i32) -> Result<()> {
        use anyhow::Context;
        self.lua_session
            .as_mut()
            .context("Lua disabled")?
            .choose(id)
    }
    pub fn lua_open_dialogue(
        &mut self,
        id: u32,
        answer: Option<bool>,
    ) -> Result<Option<crate::mods::LuaConversation>> {
        let topic = self.npc_topic(id)?.to_owned();
        self.lua_dialogue(id, &topic, answer, "on_dialogue_start")
    }
    pub fn lua_dialogue_option(&mut self, id: u32, topic: &str) -> Result<Option<String>> {
        Ok(self
            .lua_dialogue(id, topic, None, "on_dialogue_option")?
            .and_then(|r| r.topic))
    }
    pub fn lua_close_dialogue(&mut self, id: u32) -> Result<()> {
        let mut next = self.clone();
        next.lua_dialogue(id, "TALK_DONE", None, "on_dialogue_end")?;
        next.rpg_dialogue_end(id)?;
        *self = next;
        Ok(())
    }
    fn lua_dialogue(
        &mut self,
        id: u32,
        topic: &str,
        answer: Option<bool>,
        event: &str,
    ) -> Result<Option<crate::mods::LuaConversation>> {
        self.npc_topic(id)?;
        let name = self.npc(id).expect("nearby").name.clone();
        let Some(mut session) = self.lua_session.clone() else {
            return Ok(None);
        };
        let result = session.npc_event(&name, topic, answer, event)?;
        if let Some(redirect) = result.as_ref().and_then(|r| r.topic.as_deref()) {
            ensure!(
                self.dialogue_line(redirect).is_some(),
                "unsupported Lua dialogue topic"
            );
        }
        self.lua_session = Some(session);
        Ok(result)
    }
}
