//! World-side dispatch for BN's character hooks (`L01:character`).
use super::World;
use crate::mods::{
    CharacterEvent, ConsumeOverrides, ConsumeParams, CraftResultParams, Event, MoveParams,
};
use crate::world::{gates, Item};
use crate::Point;

impl World<'_> {
    #[inline]
    fn char_hooks_active(&self) -> bool {
        self.lua_session.is_some() && self.in_wave(gates::LUA_CHARACTER_HOOKS)
    }

    fn item_labels(&self, kind: Item) -> (&str, &str) {
        match self.item_definition(kind) {
            Some(def) => (def.id.as_str(), def.name.as_str()),
            None => (self.item_id(kind), self.item_id(kind)),
        }
    }

    fn instance_labels(&self, id: u64) -> Option<(&str, &str)> {
        let kind = self.instance(id)?.kind;
        Some(self.item_labels(kind))
    }

    fn tripoint(&self, pos: Point) -> (i32, i32, i32) {
        (
            i32::from(pos.x),
            i32::from(pos.y),
            i32::from(self.map.elevation()),
        )
    }

    fn movement_mode_name(&self) -> &'static str {
        if self.is_running() {
            "run"
        } else {
            "walk"
        }
    }

    /// Ask `on_character_get_consume_values` for overrides.
    pub(in crate::world) fn lua_get_consume_values(
        &mut self,
        kind: Item,
        nutrition: i32,
        thirst: i32,
        fun: i32,
        fun_max: i32,
    ) -> ConsumeOverrides {
        if !self.char_hooks_active() {
            return ConsumeOverrides::default();
        }
        let (item_id, item_name) = self.item_labels(kind);
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        let event = CharacterEvent::GetConsumeValues(ConsumeParams {
            item_id: &item_id,
            item_name: &item_name,
            nutrition,
            thirst,
            fun,
            fun_max,
        });
        match self.lua_ask(Event::Character(event), event.stop()) {
            Ok(reply) => ConsumeOverrides::from_reply(&reply),
            Err(e) => {
                if let Some(session) = &mut self.lua_session {
                    session.report_error(e);
                }
                ConsumeOverrides::default()
            }
        }
    }

    /// Ask `on_character_try_consume`. Returns `None` if a hook cancelled the meal.
    pub(in crate::world) fn lua_try_consume(
        &mut self,
        kind: Item,
        nutrition: i32,
        thirst: i32,
        fun: i32,
        fun_max: i32,
    ) -> Option<ConsumeOverrides> {
        if !self.char_hooks_active() {
            return Some(ConsumeOverrides::default());
        }
        let base = self.lua_get_consume_values(kind, nutrition, thirst, fun, fun_max);
        let (item_id, item_name) = self.item_labels(kind);
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        let params = base.apply_to(ConsumeParams {
            item_id: &item_id,
            item_name: &item_name,
            nutrition,
            thirst,
            fun,
            fun_max,
        });
        let event = CharacterEvent::TryConsume(params);
        match self.lua_ask(Event::Character(event), event.stop()) {
            Ok(reply) if !reply.allowed => None,
            Ok(reply) => Some(base.merge(ConsumeOverrides::from_reply(&reply))),
            Err(e) => {
                if let Some(session) = &mut self.lua_session {
                    session.report_error(e);
                }
                Some(base)
            }
        }
    }

    /// Notify `on_character_consume` after a meal completes.
    pub(in crate::world) fn lua_on_consume(
        &mut self,
        kind: Item,
        nutrition: i32,
        thirst: i32,
        fun: i32,
        fun_max: i32,
    ) {
        if !self.char_hooks_active() {
            return;
        }
        let (item_id, item_name) = self.item_labels(kind);
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        self.lua_notify(Event::Character(CharacterEvent::Consume(ConsumeParams {
            item_id: &item_id,
            item_name: &item_name,
            nutrition,
            thirst,
            fun,
            fun_max,
        })));
    }

    /// Ask `on_character_try_wear`. Returns `false` if blocked.
    pub(in crate::world) fn lua_try_wear(&mut self, id: u64) -> bool {
        if !self.char_hooks_active() {
            return true;
        }
        let Some((item_id, item_name)) = self.instance_labels(id) else {
            return true;
        };
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        let event = CharacterEvent::TryWear {
            item_id: &item_id,
            item_name: &item_name,
        };
        match self.lua_ask(Event::Character(event), event.stop()) {
            Ok(reply) => reply.allowed,
            Err(e) => {
                if let Some(session) = &mut self.lua_session {
                    session.report_error(e);
                }
                true
            }
        }
    }

    /// Ask `on_character_try_takeoff`. Returns `false` if blocked.
    pub(in crate::world) fn lua_try_takeoff(&mut self, id: u64) -> bool {
        if !self.char_hooks_active() {
            return true;
        }
        let Some((item_id, item_name)) = self.instance_labels(id) else {
            return true;
        };
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        let event = CharacterEvent::TryTakeoff {
            item_id: &item_id,
            item_name: &item_name,
        };
        match self.lua_ask(Event::Character(event), event.stop()) {
            Ok(reply) => reply.allowed,
            Err(e) => {
                if let Some(session) = &mut self.lua_session {
                    session.report_error(e);
                }
                true
            }
        }
    }

    /// Notify `on_character_item_wear`.
    pub(in crate::world) fn lua_on_item_wear(&mut self, id: u64) {
        if !self.char_hooks_active() {
            return;
        }
        let Some((item_id, item_name)) = self.instance_labels(id) else {
            return;
        };
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        self.lua_notify(Event::Character(CharacterEvent::ItemWear {
            item_id: &item_id,
            item_name: &item_name,
        }));
    }

    /// Notify `on_character_item_takeoff`.
    pub(in crate::world) fn lua_on_item_takeoff(&mut self, id: u64) {
        if !self.char_hooks_active() {
            return;
        }
        let Some((item_id, item_name)) = self.instance_labels(id) else {
            return;
        };
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        self.lua_notify(Event::Character(CharacterEvent::ItemTakeoff {
            item_id: &item_id,
            item_name: &item_name,
        }));
    }

    /// Notify `on_character_wield`.
    pub(in crate::world) fn lua_on_wield(&mut self, id: u64) {
        if !self.char_hooks_active() {
            return;
        }
        let Some((item_id, item_name)) = self.instance_labels(id) else {
            return;
        };
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        self.lua_notify(Event::Character(CharacterEvent::Wield {
            item_id: &item_id,
            item_name: &item_name,
        }));
    }

    /// Notify `on_character_unwield`.
    pub(in crate::world) fn lua_on_unwield(&mut self, id: u64) {
        if !self.char_hooks_active() {
            return;
        }
        let Some((item_id, item_name)) = self.instance_labels(id) else {
            return;
        };
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        self.lua_notify(Event::Character(CharacterEvent::Unwield {
            item_id: &item_id,
            item_name: &item_name,
        }));
    }

    /// Notify `on_character_wake_up`.
    pub(in crate::world) fn lua_on_wake_up(&mut self) {
        if !self.char_hooks_active() {
            return;
        }
        self.lua_notify(Event::Character(CharacterEvent::WakeUp));
    }

    /// Ask `on_player_try_move` and `on_character_try_move`. Returns `false` if blocked.
    pub(in crate::world) fn lua_try_move_player(
        &mut self,
        from: Point,
        to: Point,
        via_ramp: bool,
    ) -> bool {
        if !self.char_hooks_active() {
            return true;
        }
        let params = MoveParams {
            is_player: true,
            npc_name: None,
            from: self.tripoint(from),
            to: self.tripoint(to),
            movement_mode: self.movement_mode_name(),
            via_ramp,
            mounted: self.is_riding(),
        };
        let p_ev = CharacterEvent::PlayerTryMove(params);
        let c_ev = CharacterEvent::CharacterTryMove(params);
        let p_ok = match self.lua_ask(Event::Character(p_ev), p_ev.stop()) {
            Ok(reply) => reply.allowed,
            Err(e) => {
                if let Some(session) = &mut self.lua_session {
                    session.report_error(e);
                }
                true
            }
        };
        let c_ok = match self.lua_ask(Event::Character(c_ev), c_ev.stop()) {
            Ok(reply) => reply.allowed,
            Err(e) => {
                if let Some(session) = &mut self.lua_session {
                    session.report_error(e);
                }
                true
            }
        };
        p_ok && c_ok
    }

    /// Ask `on_npc_try_move` and `on_character_try_move`. Returns `false` if blocked.
    pub(in crate::world) fn lua_try_move_npc(&mut self, id: u32, from: Point, to: Point) -> bool {
        if !self.char_hooks_active() {
            return true;
        }
        let Some(npc_name) = self.npc(id).map(|n| n.name.clone()) else {
            return true;
        };
        let params = MoveParams {
            is_player: false,
            npc_name: Some(&npc_name),
            from: self.tripoint(from),
            to: self.tripoint(to),
            movement_mode: "walk",
            via_ramp: false,
            mounted: false,
        };
        let n_ev = CharacterEvent::NpcTryMove(params);
        let c_ev = CharacterEvent::CharacterTryMove(params);
        let n_ok = match self.lua_ask(Event::Character(n_ev), n_ev.stop()) {
            Ok(reply) => reply.allowed,
            Err(e) => {
                if let Some(session) = &mut self.lua_session {
                    session.report_error(e);
                }
                true
            }
        };
        let c_ok = match self.lua_ask(Event::Character(c_ev), c_ev.stop()) {
            Ok(reply) => reply.allowed,
            Err(e) => {
                if let Some(session) = &mut self.lua_session {
                    session.report_error(e);
                }
                true
            }
        };
        n_ok && c_ok
    }

    /// Notify `on_character_effect_added`.
    pub(in crate::world) fn lua_on_effect_added(&mut self, id: &str, part: &str, intensity: u16) {
        if !self.char_hooks_active() {
            return;
        }
        self.lua_notify(Event::Character(CharacterEvent::EffectAdded {
            id,
            part,
            intensity,
        }));
    }

    /// Notify `on_character_effect` for each active timed effect once per elapsed second.
    pub(in crate::world) fn lua_tick_effects(&mut self, second: u64) {
        if !self.char_hooks_active() {
            return;
        }
        let active: Vec<(String, String, u16)> = match &self.native_modifiers {
            Some(schedule) => schedule
                .active_rows(second)
                .map(|(id, part, intensity)| (id.to_owned(), part.to_owned(), intensity))
                .collect(),
            None => return,
        };
        for (id, part, intensity) in active {
            self.lua_notify(Event::Character(CharacterEvent::EffectTick {
                id: &id,
                part: &part,
                intensity,
            }));
        }
    }

    /// Notify `on_character_effect_removed`.
    pub(in crate::world) fn lua_on_effect_removed(&mut self, id: &str, part: &str, intensity: u16) {
        if !self.char_hooks_active() {
            return;
        }
        self.lua_notify(Event::Character(CharacterEvent::EffectRemoved {
            id,
            part,
            intensity,
        }));
    }

    /// Notify `on_craft_result`.
    pub(in crate::world) fn lua_on_craft_result(
        &mut self,
        item_id: &str,
        item_name: &str,
        recipe_id: &str,
        batch_size: u16,
        hot_result: bool,
        dehydrated_result: bool,
    ) {
        if !self.char_hooks_active() {
            return;
        }
        self.lua_notify(Event::Character(CharacterEvent::CraftResult(
            CraftResultParams {
                item_id,
                item_name,
                recipe_id,
                batch_size,
                hot_result,
                dehydrated_result,
                crafting_menu: false,
            },
        )));
    }

    /// Notify `on_construction_complete`.
    pub(in crate::world) fn lua_on_construction_complete(
        &mut self,
        pos: Point,
        construction: &str,
    ) {
        if !self.char_hooks_active() {
            return;
        }
        self.lua_notify(Event::Character(CharacterEvent::ConstructionComplete {
            pos: self.tripoint(pos),
            construction,
        }));
    }

    /// Notify `on_construction_fail`.
    pub(in crate::world) fn lua_on_construction_fail(&mut self, pos: Point, construction: &str) {
        if !self.char_hooks_active() {
            return;
        }
        self.lua_notify(Event::Character(CharacterEvent::ConstructionFail {
            pos: self.tripoint(pos),
            construction,
        }));
    }

    /// Notify `on_control_npc`.
    #[allow(dead_code)]
    pub(in crate::world) fn lua_on_control_npc(&mut self, npc_name: &str) {
        if !self.char_hooks_active() {
            return;
        }
        self.lua_notify(Event::Character(CharacterEvent::ControlNpc { npc_name }));
    }
}
