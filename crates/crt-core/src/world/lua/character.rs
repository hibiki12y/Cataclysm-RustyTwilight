//! World-side dispatch for BN's character hooks (`L01:character`).
use super::{Subject, World};
use crate::mods::{
    CharacterEvent, ConsumeOverrides, ConsumeParams, CraftResultParams, Event, MoveParams,
};
use crate::world::Item;
use crate::Point;

impl World<'_> {
    #[inline]
    pub(in crate::world) fn lua_hears_effect_tick(&self) -> bool {
        self.lua_hears("on_character_effect")
    }

    #[inline]
    pub(in crate::world) fn lua_hears_effect_removed(&self) -> bool {
        self.lua_hears("on_character_effect_removed")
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
        if !self.lua_hears("on_character_get_consume_values") {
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
        let wants_get = self.lua_hears("on_character_get_consume_values");
        let wants_try = self.lua_hears("on_character_try_consume");
        if !wants_get && !wants_try {
            return Some(ConsumeOverrides::default());
        }
        let base = if wants_get {
            self.lua_get_consume_values(kind, nutrition, thirst, fun, fun_max)
        } else {
            ConsumeOverrides::default()
        };
        if !wants_try {
            return Some(base);
        }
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
        if !self.lua_hears("on_character_consume") {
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
        if !self.lua_hears("on_character_try_wear") {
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
        let subject = Subject::item(id);
        match self.lua_ask_for(subject, Event::Character(event), event.stop()) {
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
        if !self.lua_hears("on_character_try_takeoff") {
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
        let subject = Subject::item(id);
        match self.lua_ask_for(subject, Event::Character(event), event.stop()) {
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
        if !self.lua_hears("on_character_item_wear") {
            return;
        }
        let Some((item_id, item_name)) = self.instance_labels(id) else {
            return;
        };
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        self.lua_notify_for(
            Subject::item(id),
            Event::Character(CharacterEvent::ItemWear {
                item_id: &item_id,
                item_name: &item_name,
            }),
        );
    }

    /// Notify `on_character_item_takeoff`.
    pub(in crate::world) fn lua_on_item_takeoff(&mut self, id: u64) {
        if !self.lua_hears("on_character_item_takeoff") {
            return;
        }
        let Some((item_id, item_name)) = self.instance_labels(id) else {
            return;
        };
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        self.lua_notify_for(
            Subject::item(id),
            Event::Character(CharacterEvent::ItemTakeoff {
                item_id: &item_id,
                item_name: &item_name,
            }),
        );
    }

    /// Notify `on_character_wield`.
    pub(in crate::world) fn lua_on_wield(&mut self, id: u64) {
        if !self.lua_hears("on_character_wield") {
            return;
        }
        let Some((item_id, item_name)) = self.instance_labels(id) else {
            return;
        };
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        self.lua_notify_for(
            Subject::item(id),
            Event::Character(CharacterEvent::Wield {
                item_id: &item_id,
                item_name: &item_name,
            }),
        );
    }

    /// Notify `on_character_unwield`.
    pub(in crate::world) fn lua_on_unwield(&mut self, id: u64) {
        if !self.lua_hears("on_character_unwield") {
            return;
        }
        let Some((item_id, item_name)) = self.instance_labels(id) else {
            return;
        };
        let (item_id, item_name) = (item_id.to_owned(), item_name.to_owned());
        self.lua_notify_for(
            Subject::item(id),
            Event::Character(CharacterEvent::Unwield {
                item_id: &item_id,
                item_name: &item_name,
            }),
        );
    }

    /// Notify `on_character_wake_up`.
    pub(in crate::world) fn lua_on_wake_up(&mut self) {
        if !self.lua_hears("on_character_wake_up") {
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
        if !self.lua_hears("on_player_try_move") && !self.lua_hears("on_character_try_move") {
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
        self.lua_ask_pair_for(
            Subject::default(),
            Event::Character(p_ev),
            Event::Character(c_ev),
            p_ev.stop(),
        )
    }

    /// Ask `on_npc_try_move` and `on_character_try_move`. Returns `false` if blocked.
    pub(in crate::world) fn lua_try_move_npc(&mut self, id: u32, from: Point, to: Point) -> bool {
        if !self.lua_hears("on_npc_try_move") && !self.lua_hears("on_character_try_move") {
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
        self.lua_ask_pair_for(
            Subject::npc(id),
            Event::Character(n_ev),
            Event::Character(c_ev),
            n_ev.stop(),
        )
    }

    /// Notify `on_character_effect_added`.
    pub(in crate::world) fn lua_on_effect_added(&mut self, id: &str, part: &str, intensity: u16) {
        if !self.lua_hears("on_character_effect_added") {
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
        if !self.lua_hears_effect_tick() {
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
        if !self.lua_hears("on_character_effect_removed") {
            return;
        }
        self.lua_notify(Event::Character(CharacterEvent::EffectRemoved {
            id,
            part,
            intensity,
        }));
    }

    /// Notify `on_craft_result`, then the recipe's own `on_craft`.
    pub(in crate::world) fn lua_on_craft_result(
        &mut self,
        item_id: &str,
        item_name: &str,
        recipe_id: &str,
        batch_size: u16,
        hot_result: bool,
        dehydrated_result: bool,
    ) {
        let data = CraftResultParams {
            item_id,
            item_name,
            recipe_id,
            batch_size,
            hot_result,
            dehydrated_result,
            crafting_menu: false,
        };
        if self.lua_hears("on_craft_result") {
            self.lua_notify(Event::Character(CharacterEvent::CraftResult(data)));
        }
        self.lua_recipe_crafted(data);
    }

    /// Notify `on_construction_complete`.
    pub(in crate::world) fn lua_on_construction_complete(
        &mut self,
        pos: Point,
        construction: &str,
    ) {
        if !self.lua_hears("on_construction_complete") {
            return;
        }
        self.lua_notify(Event::Character(CharacterEvent::ConstructionComplete {
            pos: self.tripoint(pos),
            construction,
        }));
    }

    /// Notify `on_construction_fail`.
    pub(in crate::world) fn lua_on_construction_fail(&mut self, pos: Point, construction: &str) {
        if !self.lua_hears("on_construction_fail") {
            return;
        }
        self.lua_notify(Event::Character(CharacterEvent::ConstructionFail {
            pos: self.tripoint(pos),
            construction,
        }));
    }

    /// Notify `on_control_npc`.
    pub(in crate::world) fn lua_on_control_npc(&mut self, npc_name: &str) {
        if !self.lua_hears("on_control_npc") {
            return;
        }
        self.lua_notify(Event::Character(CharacterEvent::ControlNpc { npc_name }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mods::Session;
    use crate::world::{Dose, Outcome, Survivor, Wave};
    use crate::{Direction, MapSpec};

    fn attach_script(world: &mut World<'_>, script: &str) {
        let calls = world.lua_calls();
        world.lua_session = Session::for_test("world_char_test", script, calls);
    }

    fn campaign_world() -> World<'static> {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(
            serde_json::json!({"rows":["...","...","..."],"fill_ter":"t_floor"}),
        )
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w
    }

    /// Real `World` integration test:
    /// - `on_character_get_consume_values` returning `{ nutrition = 999 }` for a raw food applies full `999` kcal (not `749`).
    /// - `p.char:set_value`/`get_value` works and persists across hooks even with empty `runtime.skills`.
    /// - `on_character_try_consume` returning `false` cancels consumption without removing a portion.
    #[test]
    fn world_consume_override_block_and_avatar_values() {
        let mut w = campaign_world();
        attach_script(
            &mut w,
            r#"
            game.add_hook('on_character_get_consume_values', function(p)
                p.char:set_value('seen_food', p.item:typeId():str())
                return { nutrition = 999, thirst = -4 }
            end)
            game.add_hook('on_character_try_consume', function(p)
                gdebug.log_info('try:' .. p.char:get_value('seen_food') .. ':' .. p.nutrition)
                if p.char:get_value('block_meal') == '1' then
                    return false
                end
                return true
            end)
            game.add_hook('on_character_consume', function(p)
                gdebug.log_info('ate:' .. p.char:get_value('seen_food') .. ':' .. p.nutrition .. ':' .. p.thirst)
            end)
            "#,
        );
        let pos = w.player.neighbor(Direction::North).unwrap();
        let raw_kind = w.map.catalog().item_kind("meat").unwrap();
        let id = w.place_single_by_id(pos, "meat").unwrap();
        assert!(w.food(id).unwrap().stats.raw, "expected raw food");
        let before_kcal = w.needs().unwrap().stomach_kcal;
        let ok = w.consume_food(id, true);
        assert_eq!(ok, Ok(raw_kind));
        let after_kcal = w.needs().unwrap().stomach_kcal;
        assert_eq!(after_kcal - before_kcal, 999);
        let msgs: Vec<&str> = w.lua_messages().collect();
        assert_eq!(
            msgs,
            [
                "world_char_test: try:meat:999",
                "world_char_test: ate:meat:999:-4",
            ]
        );

        // Now verify returning false blocks consumption without removing a portion.
        let mut w2 = campaign_world();
        attach_script(
            &mut w2,
            r#"
            game.add_hook('on_character_try_consume', function() return false end)
            "#,
        );
        let pos2 = w2.player.neighbor(crate::Direction::North).unwrap();
        let id2 = w2.place_single_by_id(pos2, "apple").unwrap();
        let before_portions = w2.food(id2).unwrap().portions;
        assert_eq!(w2.consume_food(id2, true), Err(Outcome::Blocked));
        assert_eq!(w2.food(id2).unwrap().portions, before_portions);
    }

    /// Real `World` integration test:
    /// - Zero-listener campaigns do not trigger `lua_hears_effect_tick()`.
    /// - Natural effect expiration in `retire_ailments()` fires `on_character_effect_removed`.
    #[test]
    fn world_effect_removed_on_natural_expiry_and_zero_listener_skip() {
        let mut w = campaign_world();
        attach_script(
            &mut w,
            r#"
            game.add_hook('on_character_effect_removed', function(p)
                gdebug.log_info('removed:' .. p.effect:get_id():str())
            end)
            "#,
        );
        assert!(!w.lua_hears_effect_tick());
        assert!(w.lua_hears_effect_removed());
        let id = "drunk";
        w.take_dose(Dose {
            id,
            part: None,
            seconds: 10,
            intensity: 1,
        })
        .unwrap();
        w.elapsed_moves += 20 * u64::from(crate::world::MOVES_PER_TURN);
        w.retire_ailments();
        let msgs: Vec<&str> = w.lua_messages().collect();
        assert_eq!(msgs, ["world_char_test: removed:drunk"]);
    }

    /// What: verifies an error in one move hook (`on_player_try_move` or
    /// `on_character_try_move`) preserves the sibling hook's veto, commits the
    /// healthy hook's storage, and logs the failing hook's error.
    /// Why: batching both hooks onto one `Bus` must not regress BN's independent
    /// error/veto handling compared to separate `lua_ask_for` calls.
    /// How: runs both error orderings (first vetoes + second throws; first
    /// throws + second vetoes) and checks blocked result, error message, and
    /// committed `lua_storage`.
    #[test]
    fn player_move_error_preserves_sibling_veto_and_commits_healthy_hook() {
        let mut a = campaign_world();
        attach_script(
            &mut a,
            r#"
            local store = game.mod_storage[game.current_mod]
            store.ran = 0
            game.add_hook('on_player_try_move', function()
                store.ran = 1
                return false
            end)
            game.add_hook('on_character_try_move', function()
                error('char boom')
            end)
            "#,
        );
        assert!(!a.lua_try_move_player(Point { x: 1, y: 1 }, Point { x: 2, y: 1 }, false));
        assert!(
            a.lua_messages().any(|m| m.contains("char boom")),
            "{:?}",
            a.lua_messages().collect::<Vec<_>>()
        );
        let saved_a = serde_json::to_value(a.snapshot().unwrap()).unwrap();
        assert_eq!(
            saved_a["lua_storage"]["world_char_test"]["ran"]["integer"],
            1
        );

        let mut b = campaign_world();
        attach_script(
            &mut b,
            r#"
            local store = game.mod_storage[game.current_mod]
            store.ran = 0
            game.add_hook('on_player_try_move', function()
                error('player boom')
            end)
            game.add_hook('on_character_try_move', function()
                store.ran = 2
                return false
            end)
            "#,
        );
        assert!(!b.lua_try_move_player(Point { x: 1, y: 1 }, Point { x: 2, y: 1 }, false));
        assert!(
            b.lua_messages().any(|m| m.contains("player boom")),
            "{:?}",
            b.lua_messages().collect::<Vec<_>>()
        );
        let saved_b = serde_json::to_value(b.snapshot().unwrap()).unwrap();
        assert_eq!(
            saved_b["lua_storage"]["world_char_test"]["ran"]["integer"],
            2
        );
    }
}
