//! A Lua callback may approve one physical action. The normal inventory,
//! equipment and bionics code remains responsible for the actual changes.
use super::World;
use crate::{
    mods::{Callback, Session},
    world::gates,
    Action, Direction, Item, Outcome, Point,
};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    fn all_item_callbacks(&self) -> bool {
        self.in_wave(gates::LUA_HOOK_BUS_ITEMS)
            && self
                .lua_session
                .as_ref()
                .is_some_and(Session::has_general_callbacks)
    }

    fn watches_item_id(&self, id: &str) -> bool {
        self.all_item_callbacks() || matches!(id, "stick_long" | "hat_hard")
    }
    pub(super) fn start_callback_kit(&mut self) -> Result<()> {
        if !self
            .lua_session
            .as_ref()
            .expect("session")
            .callback_start()?
        {
            return Ok(());
        }
        ensure!(
            self.survivor.is_some() && self.bionics_enabled(),
            "callback kit requires a campaign with bionics"
        );
        for name in ["stick_long", "hat_hard"] {
            let kind = self
                .map
                .catalog()
                .item_kind(name)
                .context("missing callback item")?;
            let (weight, volume) = self.physical_dimensions(
                self.items
                    .last_id
                    .checked_add(1)
                    .context("item id overflow")?,
                kind,
                1,
                None,
            );
            if !self.manual_pickup() || self.load().can_store(weight, volume, false) {
                self.give_starting_item(kind)?;
            } else {
                let target = std::iter::once(self.player)
                    .chain(
                        Direction::ALL
                            .into_iter()
                            .filter_map(|d| self.player.neighbor(d)),
                    )
                    .find(|&p| self.can_drop_at(p))
                    .context("cannot place callback equipment")?;
                self.insert_items(kind, 1, Some(target))?;
            }
        }
        for id in ["bio_perpetual_test", "bio_taste_blocker"] {
            self.install_test_bionic(id)?;
            self.lua_bionic_callback(id, "on_installed")?;
            self.set_bionic(id, true)?;
        }
        Ok(())
    }
    pub(in crate::world) fn lua_bionic_callback(
        &mut self,
        id: &str,
        hook: &'static str,
    ) -> Result<()> {
        let all_mods = self.all_item_callbacks();
        let Some(s) = self.lua_session.as_mut().filter(|s| s.has_callbacks()) else {
            return Ok(());
        };
        let name = match id {
            "bio_perpetual_test" => "Perpetual Generator",
            "bio_taste_blocker" => "Taste Modifier",
            _ if all_mods => id,
            _ => return Ok(()),
        };
        s.callback_in_wave(
            Callback {
                id,
                name,
                hook,
                pos: (0, 0, 0),
                damage: (0, 0),
            },
            false,
            all_mods,
        )?;
        Ok(())
    }
    fn callback_item<'a>(
        &'a self,
        kind: Item,
        hook: &'static str,
        position: Point,
    ) -> Option<Callback<'a>> {
        let def = self.item_definition(kind)?;
        if !self.watches_item_id(&def.id) {
            return None;
        }
        Some(Callback {
            id: &def.id,
            name: &def.name,
            hook,
            pos: (
                position.x.into(),
                position.y.into(),
                self.map.elevation().into(),
            ),
            damage: (0, 0),
        })
    }
    fn item_check(&self, action: Action) -> Option<Callback<'_>> {
        if !self
            .lua_session
            .as_ref()
            .is_some_and(Session::has_callbacks)
        {
            return None;
        }
        let event = match action {
            Action::ToggleInstance(id) => self.gear_change(id),
            Action::ToggleGear(kind) => self.gear_shortcut(kind),
            Action::Pickup(id) => self.pickup_preview(id),
            Action::Drop {
                id,
                count,
                position,
            } if self.drop_cost(id, count).is_ok() && self.can_drop_at(position) => {
                let it = self.instance(id)?;
                let item_id = self.item_id(it.kind);
                let wielded = self.weapon_instance() == Some(id);
                return if item_id == "stick_long"
                    || (self.all_item_callbacks() && (!it.equipped || wielded))
                {
                    self.callback_item(it.kind, "on_drop", position)
                } else if it.equipped
                    && !wielded
                    && (item_id == "hat_hard" || self.all_item_callbacks())
                {
                    self.callback_item(it.kind, "can_takeoff", position)
                } else {
                    None
                };
            }
            _ => return None,
        };
        let (kind, hook) = match event {
            Outcome::Worn(k) if self.watches_item_id(self.item_id(k)) => (k, "can_wear"),
            Outcome::Removed(k) if self.watches_item_id(self.item_id(k)) => (k, "can_takeoff"),
            Outcome::Wielded(k) if self.watches_item_id(self.item_id(k)) => (k, "can_wield"),
            Outcome::Stowed(k) if self.watches_item_id(self.item_id(k)) => (k, "can_unwield"),
            Outcome::Wielded(_)
                if self
                    .weapon()
                    .is_some_and(|k| self.watches_item_id(self.item_id(k))) =>
            {
                (self.weapon()?, "can_unwield")
            }
            _ => return None,
        };
        self.callback_item(kind, hook, self.player)
    }
    /// The second value states which answer permits the command. The BN
    /// item-state drop hook returns a veto, unlike a can_wear predicate.
    pub fn lua_item_question(&self, action: Action) -> Result<Option<(String, bool)>> {
        let Some(c) = self.item_check(action) else {
            return Ok(None);
        };
        let all_mods = self.all_item_callbacks();
        let mut s = self.lua_session.clone().expect("approved callback");
        let (q, yes) = s.callback_in_wave(c, true, all_mods)?;
        Ok(q.map(|text| (text, yes)))
    }
    pub(in crate::world) fn allow_lua_item(&mut self, action: Action) -> bool {
        let Some(c) = self.item_check(action) else {
            return true;
        };
        let answer = c.hook != "on_drop";
        let all_mods = self.all_item_callbacks();
        let mut session = self.lua_session.clone().expect("approved callback");
        let pass = match session.callback_in_wave(c, answer, all_mods) {
            Ok((_, ok)) => ok,
            Err(e) => {
                session.report_error(e);
                false
            }
        };
        self.lua_session = Some(session);
        pass
    }
    fn item_event(&mut self, kind: Item, hook: &'static str, damage: (i32, i32)) {
        if !self
            .lua_session
            .as_ref()
            .is_some_and(Session::has_callbacks)
        {
            return;
        }
        let Some(mut c) = self.callback_item(kind, hook, self.player) else {
            return;
        };
        c.damage = damage;
        let all_mods = self.all_item_callbacks();
        let mut session = self.lua_session.clone().expect("approved callback");
        if let Err(e) = session.callback_in_wave(c, false, all_mods) {
            session.report_error(e)
        }
        self.lua_session = Some(session);
    }
    pub(in crate::world) fn lua_previous_gear(&self, action: Action) -> [Option<(u64, Item)>; 2] {
        if !matches!(
            action,
            Action::ToggleInstance(_)
                | Action::ToggleGear(_)
                | Action::Drop { .. }
                | Action::Pickup(_)
        ) || !self
            .lua_session
            .as_ref()
            .is_some_and(Session::has_callbacks)
        {
            return [None, None];
        }
        let previous = |id| {
            let kind = self.instance(id)?.kind;
            self.watches_item_id(self.item_id(kind))
                .then_some((id, kind))
        };
        [
            self.weapon_instance().and_then(previous),
            self.worn_armor_ids().find_map(previous),
        ]
    }
    pub(in crate::world) fn lua_after_item(
        &mut self,
        action: Action,
        outcome: Outcome,
        previous: [Option<(u64, Item)>; 2],
    ) {
        if !self
            .lua_session
            .as_ref()
            .is_some_and(Session::has_callbacks)
        {
            return;
        }
        for (slot, entry) in previous.into_iter().enumerate() {
            let Some((id, kind)) = entry else {
                continue;
            };
            if !self.instance(id).is_some_and(|it| it.equipped) {
                self.item_event(
                    kind,
                    if self.item_id(kind) == "stick_long"
                        || (self.all_item_callbacks() && slot == 0)
                    {
                        "on_unwield"
                    } else {
                        "on_takeoff"
                    },
                    (0, 0),
                );
            }
        }
        let (kind, hook) = match outcome {
            Outcome::Wielded(k) if self.watches_item_id(self.item_id(k)) => (k, "on_wield"),
            Outcome::Worn(k) if self.watches_item_id(self.item_id(k)) => (k, "on_wear"),
            Outcome::PickedUp(k) => {
                if self.watches_item_id(self.item_id(k)) {
                    self.item_event(k, "on_pickup", (0, 0));
                }
                let Action::Pickup(id) = action else { return };
                if !self.instance(id).is_some_and(|i| i.equipped) {
                    return;
                }
                if self.weapon_instance() == Some(id) {
                    (k, "on_wield")
                } else {
                    (k, "on_wear")
                }
            }
            _ => return,
        };
        self.item_event(kind, hook, (0, 0));
    }
    pub(in crate::world) fn lua_item_ticks(&mut self, turns: u64) {
        if turns == 0
            || !self
                .lua_session
                .as_ref()
                .is_some_and(Session::has_callbacks)
        {
            return;
        }
        let Some(k) = self.map.catalog().item_kind("stick_long") else {
            return;
        };
        // This test callback has no persistent state. Earlier identical
        // messages are discarded by the 128-entry ring during long actions.
        let repeats = turns.saturating_mul(u64::from(self.count(k))).min(128);
        if repeats == 0 {
            return;
        }
        self.item_event(k, "on_tick", (0, 0));
        let session = self.lua_session.as_mut().expect("approved callback");
        session.repeat_tick(repeats);
    }
    pub(in crate::world) fn lua_durability(&mut self, kind: Item, old: u32, new: u32) {
        if old != new {
            self.item_event(kind, "on_durability_change", (old as i32, new as i32));
        }
    }

    /// The reinforcement of a weapon or garment wore off. BN goes from -1000
    /// thousandths to none.
    pub(in crate::world) fn lua_reinforcement_lost(&mut self, kind: Item) {
        if self.in_wave(crate::world::gates::ITEMS_GUN_UPKEEP_WEAPONS) {
            self.item_event(kind, "on_durability_change", (-1, 0));
        }
    }

    /// item::mod_damage reports the step past the limit before it clamps.
    pub(in crate::world) fn lua_weapon_destroyed(&mut self, kind: Item, limit: u32) {
        if self.in_wave(crate::world::gates::ITEMS_GUN_UPKEEP_WEAPONS) {
            let limit = limit as i32;
            self.item_event(kind, "on_durability_change", (limit, limit + 1));
        }
    }

    /// A part of a broken weapon went into the empty hand.
    pub(in crate::world) fn lua_part_wielded(&mut self, kind: Item) {
        if self.watches_item_id(self.item_id(kind)) {
            self.item_event(kind, "on_wield", (0, 0));
        }
    }
}
