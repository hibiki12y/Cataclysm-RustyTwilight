//! Commit map, inventory and script changes on a candidate world. No
//! script receives a handle to the actual player, map or inventory.
use super::World;
use crate::{
    mods::{DeviceEffect, DeviceUse, LuaMenu, Session},
    ItemInstance, Outcome, Point,
};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    pub(super) fn validate_lua_devices(&self) -> Result<()> {
        if let Some(session) = &self.lua_session {
            session.validate_tablets(self, self.items.last_id)?;
            session.validate_remotes(self, self.items.last_id)?;
            session.check_devices(self)?;
        }
        Ok(())
    }
    /// Enable a shared directory only for campaigns that price travel
    /// across regions. Older saves retain their per-map Lua menus.
    pub fn link_lua_devices(
        &mut self,
        valley: Option<&crate::overmap::Overmap>,
        scenario: Option<Point>,
    ) -> Result<()> {
        let Some(session) = &mut self.lua_session else {
            return Ok(());
        };
        let old = session.clone();
        session.link_devices(valley, scenario);
        if let Err(error) = self.validate_lua_devices() {
            self.lua_session = Some(old);
            return Err(error);
        }
        Ok(())
    }
    /// Opt in after approving the teleporter script and linking its maps.
    /// The setting marker is mandatory when loading this campaign revision.
    pub fn enable_teleporter_controls(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves() == 0 && self.settlement_enabled(),
            "teleporter controls require a new campaign"
        );
        let mut session = self.lua_session.clone().context("Lua disabled")?;
        session.enable_teleporter_controls()?;
        self.lua_session = Some(session);
        Ok(())
    }
    pub fn has_lua_devices(&self) -> bool {
        self.settlement_enabled() && self.lua_session.as_ref().is_some_and(Session::has_devices)
    }
    /// Only book identifiers stored on this authorized physical tablet.
    pub fn lua_tablet_books(&self, id: u64) -> Result<Vec<&str>> {
        ensure!(
            self.instance(id)
                .is_some_and(|it| self.item_id(it.kind) == "eink_tablet_pc"),
            "not an e-ink tablet"
        );
        self.lua_session
            .as_ref()
            .context("Lua disabled")?
            .tablet_books(id)
    }
    pub fn lua_devices(&self) -> Vec<ItemInstance> {
        let Some(session) = self.lua_session.as_ref().filter(|_| self.has_lua_devices()) else {
            return vec![];
        };
        self.instances()
            .filter(|it| {
                (!it.equipped
                    || matches!(
                        self.item_id(it.kind),
                        "teleporter_controller" | "smart_house_remote" | "eink_tablet_pc"
                    ))
                    && it.position.map_or(true, |p| {
                        self.item_id(it.kind) != "system_interface" && self.can_access_items(p)
                    })
                    && session
                        .device_action(self.item_id(it.kind))
                        .is_some_and(|a| {
                            self.item_definition(it.kind).is_some_and(|d| {
                                // The obsolete expansion declares the action but its
                                // tools.json is empty on current BN. Require the
                                // approved mod and the original digital reader.
                                d.use_actions.contains(a)
                                    || (a == "LUA_EBOOK"
                                        && d.id == "eink_tablet_pc"
                                        && d.use_actions.contains("EINKTABLETPC")
                                        && d.flags.contains("DIGITAL_READER")
                                        && d.flags.contains("DIGITAL_STORAGE"))
                            })
                        })
            })
            .collect()
    }
    fn lua_landing(&mut self, zone: &str, dest: Point) -> Result<()> {
        ensure!(!self.is_riding(), "dismount first");
        if zone != self.active_zone() {
            self.enter_zone_at(zone, None, dest)?;
        }
        ensure!(
            self.map.standing_cost(dest).is_some()
                && self.vehicle_at(dest).is_none()
                && self.npc_in_zone(self.active_zone(), dest).is_none()
                && !self.zombies.iter().any(|m| m.position == dest)
                && self.boarded_vehicle().is_none(),
            "blocked Lua device destination"
        );
        self.player = dest;
        self.stop_haul();
        self.enter_player_web();
        self.running = false;
        self.reset_aim();
        self.refresh_senses();
        Ok(())
    }
    /// Choosing a submenu never consumes time or charges. An accepted use
    /// finishes with None and the actual script's messages in lua_messages.
    pub fn lua_use_device(&mut self, id: u64, choices: &[i32]) -> Result<Option<LuaMenu>> {
        self.lua_device_command(id, choices).map(|(menu, _)| menu)
    }

    /// The second result indicates whether replay must keep the command.
    /// BN's controller can change the world without advancing the clock.
    pub fn lua_device_command(
        &mut self,
        id: u64,
        choices: &[i32],
    ) -> Result<(Option<LuaMenu>, bool)> {
        let before = self.elapsed_moves();
        let mut changed = false;
        let menu = self.run_lua_device(id, choices, &mut changed)?;
        Ok((menu, changed || self.elapsed_moves() > before))
    }
    fn run_lua_device(
        &mut self,
        id: u64,
        choices: &[i32],
        changed: &mut bool,
    ) -> Result<Option<LuaMenu>> {
        ensure!(
            self.hp > 0 && self.boarded_vehicle().is_none(),
            "cannot operate a device now"
        );
        let tool = self
            .lua_devices()
            .into_iter()
            .find(|it| it.id == id)
            .context("device out of reach")?;
        let action = self
            .lua_session
            .as_ref()
            .and_then(|s| s.device_action(self.item_id(tool.kind)))
            .context("unauthorized Lua device")?;
        if action == "RPG_SYSTEM_MENU" {
            return self.lua_rpg_use(id, choices);
        }
        if matches!(action, "LUA_AI_DEBUG_REMOTE" | "LUA_AI_DEBUG_SELECTOR") {
            return self.lua_drone_use(id, action, choices);
        }
        let mut next = self.clone();
        let mut cell = self.map.at(self.player).context("invalid local map")?;
        let effect = if action == "LUA_EBOOK" {
            next.lua_session
                .as_mut()
                .context("Lua disabled")?
                .ebook_use(self, id, choices)?
        } else if action == "SMART_HOUSE_REMOTE" {
            next.lua_session
                .as_mut()
                .context("Lua disabled")?
                .smart_remote(self, id, choices)?
        } else {
            next.lua_session
                .as_mut()
                .context("Lua disabled")?
                .use_device(DeviceUse {
                    world: self,
                    action,
                    choices,
                })?
        };
        match effect {
            DeviceEffect::Menu(m) => return Ok(Some(m)),
            DeviceEffect::Cancel => {
                self.lua_session = next.lua_session;
                return Ok(None);
            }
            DeviceEffect::Recover {
                point,
                furniture,
                item,
            } => {
                let mut site = self.map.at(point).context("missing device tile")?;
                ensure!(
                    site.furniture.is_some_and(|f| f.id == furniture)
                        && self.vehicle_at(point).is_none()
                        && self.npc_in_zone(self.active_zone(), point).is_none()
                        && !self.zombies.iter().any(|m| m.position == point),
                    "blocked device recovery"
                );
                site.furniture = None;
                ensure!(
                    self.map.supported(site)
                        && !super::super::items::has_flag(site, "NOITEM")
                        && !super::super::items::has_flag(site, "SEALED"),
                    "cannot return device here"
                );
                let kind = self
                    .map
                    .catalog()
                    .item_kind(item)
                    .context("missing recovery item")?;
                next.edit_site(point, site);
                next.insert_items(kind, 1, Some(point))?;
                *changed = true;
            }
            DeviceEffect::Configure => *changed = true,
            DeviceEffect::Scan(cost) => {
                ensure!(
                    self.tool_charges(id).is_some_and(|n| n >= cost),
                    "insufficient tablet power"
                );
                next.spend_tool_charges(id, cost);
            }
            DeviceEffect::Place(f) => {
                ensure!(
                    cell.furniture.is_none() && self.vehicle_at(self.player).is_none(),
                    "occupied device site"
                );
                cell.furniture = Some(
                    self.map
                        .catalog()
                        .furniture(f)
                        .context("unknown deployed furniture")?,
                );
                ensure!(cell.move_cost().is_some(), "impassable device");
                next.edit_site(self.player, cell);
                next.spend_portion(id);
            }
            DeviceEffect::Jump(..) | DeviceEffect::Status | DeviceEffect::Switch { .. } => {
                let def = self
                    .item_definition(tool.kind)
                    .context("missing controller")?;
                let n = def.charges_per_use;
                let cell = self
                    .instances()
                    .find(|it| {
                        it.position.is_none()
                            && def.tool_cells.contains(self.item_id(it.kind))
                            && self.battery(it.id).is_some_and(|b| b.charges >= n)
                    })
                    .context("need a charged compatible battery")?;
                ensure!(
                    n > 0 && next.change_battery(cell.id, n, false) == Ok(Outcome::Discharged(n)),
                    "failed to discharge controller"
                );
                if let DeviceEffect::Switch {
                    ref zone,
                    base,
                    ref edits,
                    kj,
                } = effect
                {
                    next.operate_remote(zone, base, edits, kj)?;
                }
                if let DeviceEffect::Jump(zone, p) = effect {
                    next.lua_landing(&zone, p)?;
                }
            }
        }
        next.validate_lua_devices()?;
        if !*changed {
            next.running = false;
            next.reset_aim();
            next.advance_activity(next.elapsed_cost(100))?;
        }
        *self = next;
        Ok(None)
    }
    pub(in crate::world) fn lua_death(&mut self) {
        if self.hp != 0
            || !self.has_lua_devices()
            || self.needs().is_some_and(|n| n.death.is_some())
        {
            return;
        }
        if let Err(e) = self.try_lua_revive() {
            self.lua_session
                .as_mut()
                .expect("Lua devices")
                .report_error(e);
        }
    }
    fn try_lua_revive(&mut self) -> Result<()> {
        let mut next = self.clone();
        let Some((zone, dest, count)) = next
            .lua_session
            .as_mut()
            .context("Lua disabled")?
            .respawn(self)?
        else {
            return Ok(());
        };
        next.validate_lua_devices()?;
        next.revive_at_anchor()?;
        let mut inventory = self
            .instances()
            .filter(|it| !it.equipped && it.position.is_none())
            .collect::<Vec<_>>();
        for _ in 0..count.min(inventory.len() as u32) {
            let i = next.injury_rolls.below(inventory.len() as u64) as usize;
            let it = inventory.swap_remove(i);
            ensure!(
                next.drop_cost(it.id, it.count).is_ok()
                    && matches!(
                        next.drop_item(it.id, it.count, self.player),
                        Outcome::Dropped(_)
                    ),
                "cannot drop resurrection cost"
            );
        }
        next.lua_landing(&zone, dest)?;
        *self = next;
        Ok(())
    }
}
