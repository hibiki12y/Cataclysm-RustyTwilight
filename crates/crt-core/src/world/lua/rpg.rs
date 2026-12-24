//! Starting items, physical access, XP and five-minute recovery are tied to
//! the same approved player session. The immutable survivor stays unchanged.
use super::World;
use crate::mods::{LuaMenu, RpgProgress, Session};
use anyhow::{ensure, Context, Result};
impl World<'_> {
    pub fn lua_rpg(&self) -> Option<&RpgProgress> {
        self.lua_session.as_ref()?.rpg.as_ref()
    }
    pub(in crate::world) fn rpg_bonus(&self, index: usize) -> u8 {
        self.lua_rpg().map_or(0, |r| r.bonus[index])
    }
    pub fn damaged_soul_remaining(&self) -> u64 {
        self.lua_rpg()
            .and_then(|r| r.damaged_soul_until)
            .unwrap_or(0)
            .saturating_sub(self.elapsed_moves)
    }
    pub(in crate::world) fn rpg_attribute(&self, base: u8, index: usize) -> u8 {
        let value = base.saturating_add(self.rpg_bonus(index));
        if self.damaged_soul_remaining() > 0 {
            value.saturating_sub(4).max(1)
        } else {
            value
        }
    }
    pub(in crate::world) fn refresh_soul(&mut self) {
        if let Some(session) = self.lua_session.as_mut() {
            session.finish_soul(self.elapsed_moves);
        }
        let damaged = self.damaged_soul_remaining() > 0;
        if let Some(t) = self.training.as_mut() {
            t.damaged_soul = damaged;
        }
    }
    pub(super) fn start_rpg(&mut self) -> Result<()> {
        if !self.lua_session.as_ref().is_some_and(Session::has_rpg) {
            return Ok(());
        }
        ensure!(
            self.settlement_enabled(),
            "RPG interface requires a campaign"
        );
        let item = self
            .map
            .catalog()
            .item_kind("system_interface")
            .context("missing system interface")?;
        ensure!(
            self.item_definition(item).is_some_and(
                |d| d.use_actions.contains("RPG_SYSTEM_MENU") && d.flags.contains("PSEUDO")
            ),
            "invalid system interface"
        );
        let next = self
            .items
            .last_id
            .checked_add(1)
            .context("item id overflow")?;
        let id = self
            .instances()
            .find(|i| i.kind == item && i.position.is_none())
            .map_or(next, |i| i.id);
        let mut session = self.lua_session.take().expect("RPG session");
        let variables = self.lua_import.as_ref().map(|s| s.variables().clone());
        if session.init_rpg(self, Some(id), next, variables.as_ref())? {
            ensure!(
                self.give_starting_item(item)? == next,
                "invalid issued interface"
            );
        }
        self.lua_session = Some(session);
        Ok(())
    }
    pub(super) fn restore_rpg(&mut self) -> Result<()> {
        if !self.lua_session.as_ref().is_some_and(Session::has_rpg) {
            return Ok(());
        }
        let mut session = self.lua_session.take().expect("RPG session");
        let issued = session
            .rpg
            .as_ref()
            .context("missing issued interface")?
            .interface;
        session.init_rpg(self, None, 0, None)?;
        ensure!(
            session
                .rpg
                .as_ref()
                .context("missing RPG progress")?
                .interface
                == issued
                && issued <= self.items.last_id,
            "changed issued interface"
        );
        let kind = self.instance(issued).map(|it| it.kind).or_else(|| {
            self.zones
                .parked
                .values()
                .find_map(|z| z.ground.parked_kind(issued))
        });
        ensure!(
            kind.map_or(true, |k| self.item_id(k) == "system_interface"),
            "invalid issued interface"
        );
        self.lua_session = Some(session);
        self.refresh_soul();
        Ok(())
    }
    pub(super) fn lua_rpg_use(&mut self, id: u64, choices: &[i32]) -> Result<Option<LuaMenu>> {
        ensure!(
            self.instance(id)
                .is_some_and(|item| item.position.is_none()),
            "carry the system interface"
        );
        let mut next = self.clone();
        next.clamp_mana();
        let result = next
            .lua_session
            .as_mut()
            .context("RPG disabled")?
            .rpg_use(self, choices)?;
        if result.is_some() {
            return Ok(result);
        }
        if next.lua_rpg() != self.lua_rpg() {
            if self.damaged_soul_remaining() == 0 && next.damaged_soul_remaining() > 0 {
                if let Some(h) = next.injuries() {
                    let pain = 2.min(100u16.saturating_sub(h.pain()));
                    next.spell_pain(-i64::from(pain));
                }
                next.refresh_soul();
            }
            next.clamp_mana();
            next.running = false;
            next.reset_aim();
            next.invalidate_visibility();
            let payer = if self.lua_rpg().is_some_and(|r| r.shared_kills.is_some()) {
                &*self
            } else {
                &next
            };
            next.advance_activity(payer.elapsed_cost(100))?;
        }
        *self = next;
        Ok(None)
    }
    pub(in crate::world) fn lua_rpg_clock(&mut self, start: u64) {
        const PERIOD: u64 = 300 * crate::MOVES_PER_TURN as u64;
        let ticks = self.elapsed_moves / PERIOD - start / PERIOD;
        if ticks == 0 {
            return;
        }
        let maximum = self.stamina_max();
        let seed = self.civilian_seed();
        let Some(mut session) = self.lua_session.take() else {
            return;
        };
        for tick in start / PERIOD + 1..=self.elapsed_moves / PERIOD {
            let thirst = self.needs.as_ref().map_or(0, |n| n.thirst);
            let changes = match session.rpg_tick(thirst, seed, tick) {
                Ok(Some(changes)) => changes,
                Ok(None) => break,
                Err(e) => {
                    session.report_error(e);
                    break;
                }
            };
            if let Some(s) = &mut self.survivor {
                s.stamina = s.stamina.saturating_add(changes.stamina).min(maximum);
            }
            if let Some(n) = self.needs.as_mut().filter(|n| n.death.is_none()) {
                n.thirst += changes.relief;
                if changes.health > 0 && n.health < 100 {
                    let r = session.rpg.as_mut().expect("RPG timer");
                    let total = r.health_fraction + changes.health;
                    n.health += i32::from(total / 100);
                    r.health_fraction = if n.health >= 100 { 0 } else { total % 100 };
                }
            }
            if changes.power_j > 0 {
                self.change_implant_power(i64::from(changes.power_j));
            }
            if changes.radiation > 0 {
                self.reduce_radiation(changes.radiation);
            }
        }
        self.lua_session = Some(session);
    }
}

impl World<'_> {
    /// Older campaigns recorded an avatar-only RPG menu and kill stream.
    pub fn use_legacy_rpg(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0,
            "RPG rules require an unmodified start"
        );
        if let Some(r) = self.lua_session.as_mut().and_then(|s| s.rpg.as_mut()) {
            r.shared_kills = None;
            r.trait_rules = None;
            r.traits = None;
            r.level_scaling = None;
        }
        Ok(())
    }

    /// Keep the prestige menu and party XP without changing existing costs.
    pub fn use_legacy_rpg_traits(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0,
            "RPG rules require an unmodified start"
        );
        if let Some(r) = self.lua_session.as_mut().and_then(|s| s.rpg.as_mut()) {
            r.trait_rules = None;
            r.traits = None;
            r.level_scaling = None;
        }
        Ok(())
    }

    /// The first class mutation rules had no selectable RPG traits.
    pub fn use_legacy_rpg_trait_selection(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0,
            "RPG rules require an unmodified start"
        );
        if let Some(r) = self.lua_session.as_mut().and_then(|s| s.rpg.as_mut()) {
            r.traits = None;
            r.level_scaling = None;
            r.trait_rules = Some(self.map.catalog().rpg_trait_rules()?);
        }
        Ok(())
    }

    /// Keep the original menu and full level bonuses in older campaigns.
    pub fn use_legacy_rpg_scaling(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0,
            "RPG rules require an unmodified start"
        );
        if let Some(r) = self.lua_session.as_mut().and_then(|s| s.rpg.as_mut()) {
            r.level_scaling = None;
        }
        Ok(())
    }

    pub(in crate::world) fn rpg_dialogue_end(&mut self, id: u32) -> Result<()> {
        let Some(session) = self.lua_session.as_ref().filter(|s| s.has_rpg()) else {
            return Ok(());
        };
        let n = self.npc(id).context("missing RPG contact")?;
        let has = n.rpg.is_some_and(|p| p.interface.is_some())
            || n.gear.iter().flat_map(|g| g.ids()).any(|item| {
                self.cargo_item(item)
                    .is_some_and(|i| self.item_id(i.kind) == "system_interface")
            });
        if let Some(mut grant) = session.rpg_grant(n, has)? {
            let kind = self
                .map
                .catalog()
                .item_kind("system_interface")
                .context("missing system interface")?;
            let item = self.insert_items(kind, 1, None)?;
            self.store_cargo(item)?;
            grant.interface = Some(item);
            self.npc_mut(id).rpg = Some(grant);
        }
        Ok(())
    }
    pub(in crate::world) fn lua_rpg_kill(&mut self, hp: u16, killer: Option<u32>) {
        if !self
            .lua_rpg()
            .is_some_and(|r| killer.is_none() || r.shared_kills.is_some())
        {
            return;
        }
        let mut session = self.lua_session.take().expect("RPG enabled");
        match session.rpg_kill(self, hp, killer) {
            Ok(changes) => {
                if changes.heal > 0 && self.injuries.is_some() && self.hp > 0 {
                    self.heal_parts(changes.heal, true);
                }
                for (id, progress) in changes.party {
                    self.npc_mut(id).rpg = Some(progress);
                }
            }
            Err(e) => session.report_error(e),
        }
        self.lua_session = Some(session);
    }
}
