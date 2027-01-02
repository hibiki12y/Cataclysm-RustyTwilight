//! Pour a vessel into one tank, siphon a specific tank into a vessel, or pump
//! liquid between vehicle tanks and plumbed fluid-grid tanks (Wave 19 `VEH_FLUID_PUMP`).
//! Tank and vessel ids are rechecked at execution. A rejected request
//! must never open a seal, create a child item or advance either clock.
use super::{tank_capacity, PartDefinition, TankLiquid, VehiclePart, VehicleReport, World};
use crate::{world::gates, Catalog, Item, Outcome, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::Serialize;

/// Destination for Wave 19 direct vehicle tank pumping (`VEH_FLUID_PUMP`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum FluidPumpDest {
    /// Pump into another nearby vehicle's compatible fluid tank.
    Vehicle { vehicle: u32, part: usize },
    /// Pump into a nearby plumbed fluid-grid tank tile.
    GridTank { at: Point },
}

/// One selectable liquid pumping transfer out of a vehicle tank.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FluidPumpOption {
    pub part: usize,
    pub liquid: String,
    pub dest: FluidPumpDest,
    pub available: u16,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TankOption {
    pub part: usize,
    pub item: u64,
    pub liquid: String,
    /// True for a siphon, false for a pour into the vehicle.
    pub drain: bool,
    pub available: u16,
}

impl PartDefinition {
    pub(super) fn accepts_liquid(&self, name: &str) -> bool {
        self.flags.contains("FLUIDTANK")
            && (self.fuels.is_empty()
                || self.fuels.iter().any(|fuel| fuel == name || fuel == "null"))
    }
}

impl VehiclePart {
    fn room(&self, data: &Catalog, def: &PartDefinition, liquid: &str) -> u32 {
        if self.hp == 0
            || !def.accepts_liquid(liquid)
            || self.charges > 0 && self.fuel.as_deref() != Some(liquid)
        {
            return 0;
        }
        tank_capacity(data, def, liquid).saturating_sub(self.charges)
    }

    /// Keep the tank's old clock when topping it up. The source bottle
    /// keeps its own age and any contamination on its untransferred portion.
    pub(super) fn receive(
        &mut self,
        name: &str,
        amount: u32,
        source: u32,
        incoming: Option<TankLiquid>,
    ) {
        let total = self.charges + amount;
        self.liquid = match (self.liquid, incoming) {
            (Some(mut old), Some(new)) => {
                // As in item::fill_with, the receiving stack keeps its
                // own poison and last check, even if the source differs.
                // BN merges the source lot before clipping to the available
                // space, so even a one-charge top-up uses its full weight.
                let rot = u128::from(old.rot_seconds) * u128::from(self.charges)
                    + u128::from(new.rot_seconds) * u128::from(source);
                old.rot_seconds = (rot / (u128::from(self.charges) + u128::from(source))) as u64;
                Some(old)
            }
            (None, next) if self.charges == 0 => next,
            (prior, _) => prior,
        };
        self.fuel = Some(name.into());
        self.charges = total;
    }

    pub(super) fn remove_charges(&mut self, amount: u32) {
        self.charges -= amount;
        if self.charges == 0 {
            self.liquid = None;
        }
    }
}

/// A vehicle tank beside the survivor that a pump can fill.
pub(in crate::world) struct PumpTank {
    pub(in crate::world) vehicle: u32,
    pub(in crate::world) part: usize,
    pub(in crate::world) name: String,
}

impl World<'_> {
    /// BN `handle_liquid` offers every vehicle with a part in reach, one
    /// square around the survivor, whose tank can take this liquid.
    pub(in crate::world) fn pump_tanks(&self, liquid: &str) -> Vec<PumpTank> {
        let Some(fleet) = self.fleet.as_ref() else {
            return Vec::new();
        };
        let data = self.map.catalog();
        let mut tanks = Vec::new();
        for v in self.vehicles() {
            if v.zone != self.active_zone()
                || v.folded_item.is_some()
                || v.systems.racked.is_some()
                || !self.nearby(v)
            {
                continue;
            }
            for (part, p) in v.parts.iter().enumerate() {
                let def = &fleet.data.parts()[&p.part];
                if p.room(data, def, liquid) > 0 {
                    let tank = data
                        .item_kind(&def.item)
                        .and_then(|kind| self.item_definition(kind))
                        .map_or(def.item.as_str(), |d| d.name.as_str());
                    tanks.push(PumpTank {
                        vehicle: v.id,
                        part,
                        name: tank.to_owned(),
                    });
                }
            }
        }
        tanks
    }

    /// Put up to `amount` of a liquid from outside into this tank, and return
    /// how much it took.
    pub(in crate::world) fn fill_vehicle_tank(
        &mut self,
        id: u32,
        part: usize,
        liquid: &str,
        amount: u32,
    ) -> Result<u32> {
        let incoming = TankLiquid::fresh(self.map.catalog(), liquid, self.tank_turn());
        self.fill_vehicle_tank_with_liquid(id, part, liquid, amount, incoming)
    }

    /// Put up to `amount` of a liquid with explicit freshness/poison metadata
    /// into this vehicle tank, and return how much it took.
    pub(in crate::world) fn fill_vehicle_tank_with_liquid(
        &mut self,
        id: u32,
        part: usize,
        liquid: &str,
        amount: u32,
        incoming: Option<TankLiquid>,
    ) -> Result<u32> {
        let fleet = self.fleet.as_ref().context("no vehicles")?;
        let data = fleet.data.clone();
        let items = self.map.catalog();
        let tracked = self.tank_liquids_enabled();
        let v = self
            .vehicle(id)
            .filter(|v| {
                v.zone == self.active_zone()
                    && v.folded_item.is_none()
                    && v.systems.racked.is_none()
                    && self.nearby(v)
            })
            .context("vehicle out of reach")?;
        let p = v.parts.get(part).context("no such tank")?;
        let taken = amount.min(p.room(items, &data.parts()[&p.part], liquid));
        ensure!(taken > 0, "no compatible tank space");
        let p = &mut self.vehicle_mut(id).parts[part];
        if tracked {
            p.receive(liquid, taken, amount, incoming);
        } else {
            p.fuel = Some(liquid.into());
            p.charges += taken;
        }
        Ok(taken)
    }

    /// Whether Wave 19 vehicle fluid pumping (`gates::VEH_FLUID_PUMP`) is active.
    pub fn vehicle_fluid_pump_enabled(&self) -> bool {
        self.tank_liquids_enabled() && self.in_wave(gates::VEH_FLUID_PUMP)
    }

    /// Work choices for filling nearby compatible vehicle tanks from a fluid
    /// source or plumbed tank, matching `worksite/payment.rs` `"veh/{id}/{part}"`.
    pub(in crate::world) fn vehicle_pump_choices(&self, liquid: &str) -> Vec<crate::work::Choice> {
        if !self.vehicle_fluid_pump_enabled() {
            return Vec::new();
        }
        let label_en = self
            .map
            .catalog()
            .item_kind(liquid)
            .and_then(|kind| self.item_definition(kind))
            .map_or(liquid, |d| d.name.as_str());
        self.pump_tanks(liquid)
            .into_iter()
            .map(|t| crate::work::Choice {
                pick: format!("veh/{}/{}", t.vehicle, t.part),
                label: Some(crate::work::Words::new(
                    format!("차량 {}에 {label_en} 채우기", t.name),
                    format!("Pump {label_en} into vehicle {}", t.name),
                )),
                ..crate::work::Choice::default()
            })
            .collect()
    }

    /// Parse a `"veh/{vehicle}/{part}"` pick created by [`Self::vehicle_pump_choices`].
    pub(in crate::world) fn parse_vehicle_pump_pick(pick: &str) -> Option<(u32, usize)> {
        let (vehicle, part) = pick.strip_prefix("veh/")?.split_once('/')?;
        Some((vehicle.parse().ok()?, part.parse().ok()?))
    }

    /// Whether `v` has a running engine for liquid transfer guards.
    /// From `gates::VEH_UPPER_DECK_TRANSFER_ENGINE`, upper decks consult
    /// their lead deck so a running lower-deck engine blocks transfers.
    fn transfer_engine_on(&self, v: &super::Vehicle) -> bool {
        if self.in_wave(gates::VEH_UPPER_DECK_TRANSFER_ENGINE) {
            self.lead_deck(v).engine_on
        } else {
            v.engine_on
        }
    }

    /// List direct pumping destinations from vehicle `id`'s tanks into other
    /// nearby vehicle tanks or plumbed fluid-grid tanks (requires a hose).
    pub fn vehicle_pump_options(&self, id: u32) -> Vec<FluidPumpOption> {
        let mut result = Vec::new();
        let Some(src) = self.vehicle(id).filter(|v| {
            self.vehicle_fluid_pump_enabled()
                && self.hp > 0
                && !self.grabbed()
                && self.nearby(v)
                && v.speed == 0
                && !self.transfer_engine_on(v)
                && self.boarded_vehicle().map_or(true, |other| other.id == id)
                && self.siphon_hose()
        }) else {
            return result;
        };
        let data = &self.fleet.as_ref().expect("enabled").data;
        let items = self.map.catalog();
        let water = self.water_sources_enabled();
        for (part, tank) in src.parts.iter().enumerate() {
            let def = &data.parts()[&tank.part];
            if tank.hp == 0
                || tank.charges == 0
                || !def.flags.contains("FLUIDTANK")
                || (!water && tank.liquid.is_some_and(|l| l.poison > 0))
            {
                continue;
            }
            let Some(liquid) = tank.fuel.as_deref() else {
                continue;
            };
            // 1. Other nearby vehicle tanks.
            for dst in self.vehicles() {
                if dst.id == id
                    || dst.zone != self.active_zone()
                    || dst.folded_item.is_some()
                    || dst.systems.racked.is_some()
                    || dst.speed != 0
                    || self.transfer_engine_on(dst)
                    || !self.nearby(dst)
                {
                    continue;
                }
                for (dst_part, dst_tank) in dst.parts.iter().enumerate() {
                    let dst_def = &data.parts()[&dst_tank.part];
                    let room = dst_tank.room(items, dst_def, liquid);
                    let available = room.min(tank.charges).min(u32::from(u16::MAX)) as u16;
                    if available > 0 {
                        result.push(FluidPumpOption {
                            part,
                            liquid: liquid.to_owned(),
                            dest: FluidPumpDest::Vehicle {
                                vehicle: dst.id,
                                part: dst_part,
                            },
                            available,
                        });
                    }
                }
            }
            // 2. Adjacent plumbed fluid-grid tanks.
            if self.pooled_fluids() {
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (Ok(x), Ok(y)) = (
                            u16::try_from(i32::from(self.player.x) + dx),
                            u16::try_from(i32::from(self.player.y) + dy),
                        ) else {
                            continue;
                        };
                        let at = Point { x, y };
                        if !self.tank_in_reach(at) {
                            continue;
                        }
                        if self
                            .fluid_assigned_tank_liquid(at)
                            .is_some_and(|held| held != liquid)
                        {
                            continue;
                        }
                        let (_, room) = self.fluid_charges_and_room(self.fluid_omt_of(at), liquid);
                        let available = room.min(tank.charges).min(u32::from(u16::MAX)) as u16;
                        if available > 0 {
                            result.push(FluidPumpOption {
                                part,
                                liquid: liquid.to_owned(),
                                dest: FluidPumpDest::GridTank { at },
                                available,
                            });
                        }
                    }
                }
            }
        }
        result
    }

    /// Execute one direct pumping transfer selected from [`Self::vehicle_pump_options`].
    /// Transfers at BN `ACT_FILL_LIQUID` rate (up to 4 L per 6 s turn).
    pub fn vehicle_pump_action(
        &mut self,
        id: u32,
        option: FluidPumpOption,
        amount: u16,
    ) -> Result<VehicleReport> {
        ensure!(
            self.vehicle_fluid_pump_enabled(),
            "vehicle fluid pumping disabled"
        );
        ensure!(
            !self.conjured_vehicle(id),
            "a conjured vehicle keeps its liquids"
        );
        if let FluidPumpDest::Vehicle { vehicle: dst, .. } = option.dest {
            ensure!(
                !self.conjured_vehicle(dst),
                "a conjured vehicle keeps its liquids"
            );
        }
        ensure!(
            amount > 0 && self.vehicle_pump_options(id).contains(&option),
            "invalid or stale vehicle pump selection"
        );
        let kind = self
            .map
            .catalog()
            .item_kind(&option.liquid)
            .context("unknown liquid")?;
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        let amount = amount.min(option.available);
        let rate = next.siphon_rate(kind)?;
        let mut done = 0u16;
        let mut room = option.available;
        loop {
            let drawn = rate.min(amount - done).min(room);
            let incoming = next
                .vehicle(id)
                .context("source vehicle disappeared")?
                .parts[option.part]
                .liquid;
            match option.dest {
                FluidPumpDest::Vehicle {
                    vehicle: dst,
                    part: dst_part,
                } => {
                    next.vehicle_mut(dst).parts[dst_part].receive(
                        &option.liquid,
                        u32::from(drawn),
                        u32::from(drawn),
                        incoming,
                    );
                }
                FluidPumpDest::GridTank { at } => {
                    let omt = next.fluid_omt_of(at);
                    next.fluid_assign_tank_liquid(at, &option.liquid)?;
                    let added =
                        next.fluid_add_liquid_charges(omt, &option.liquid, u32::from(drawn))?;
                    ensure!(added == u32::from(drawn), "grid tank ran out of room");
                }
            }
            let src_tank = &mut next.vehicle_mut(id).parts[option.part];
            src_tank.remove_charges(u32::from(drawn));
            if src_tank.charges == 0 {
                src_tank.fuel = None;
            }
            done += drawn;
            let start = next.elapsed_moves;
            let elapsed = MOVES_PER_TURN.saturating_add(next.trap_delay());
            next.advance_clock(Outcome::Waited, elapsed, elapsed, next.load());
            if done == amount
                || next.hp == 0
                || next.damage_taken() > 0
                || next.blocked_damage() > 0
                || next.trap_alert()
                || next.passed_out()
                || next.symptom_cost_since(start) > 0
                || next.grabbed()
            {
                break;
            }
            let Some(current) = next.vehicle_pump_options(id).into_iter().find(|o| {
                o.part == option.part && o.liquid == option.liquid && o.dest == option.dest
            }) else {
                break;
            };
            room = current.available;
        }
        let report = VehicleReport {
            transferred: u32::from(done),
            elapsed: next.elapsed_moves - self.elapsed_moves,
            ..Default::default()
        };
        *self = next;
        Ok(report)
    }

    /// BN `vehicle::drain` of a liquid: the tanks empty in part order.
    pub(in crate::world) fn drain_vehicle_liquid(&mut self, id: u32, name: &str, amount: u32) {
        let mut left = amount;
        for p in &mut self.vehicle_mut(id).parts {
            if left > 0 && p.hp > 0 && p.fuel.as_deref() == Some(name) && p.charges > 0 {
                let n = p.charges.min(left);
                p.remove_charges(n);
                left -= n;
            }
        }
    }

    fn siphon_hose(&self) -> bool {
        let Ok(recipes) = self.map.catalog().recipe_catalog() else {
            return false;
        };
        self.instances().any(|it| {
            it.position.is_none()
                && recipes
                    .quality(self.item_id(it.kind), "HOSE")
                    .is_some_and(|quality| quality >= 1)
        })
    }

    /// Keeping a vessel in the hand can affect both carrying space and
    /// two-handed use. Show only quantities that can actually be lifted.
    pub fn vehicle_tank_options(&self, id: u32) -> Vec<TankOption> {
        let mut result = Vec::new();
        let Some(v) = self.vehicle(id).filter(|v| {
            self.tank_liquids_enabled()
                && self.hp > 0
                && !self.grabbed()
                && self.nearby(v)
                && v.speed == 0
                && self.boarded_vehicle().map_or(true, |other| other.id == id)
        }) else {
            return result;
        };
        let data = &self.fleet.as_ref().expect("enabled").data;
        let items = self.map.catalog();
        let engine_on = self.transfer_engine_on(v);
        let hose = !engine_on && self.siphon_hose();
        // BN retains the receiving stack's poison when topping it up.
        // Neither end may take part without the rules for that hazard.
        let water = self.water_sources_enabled();
        let vessels = self
            .instances()
            .filter(|it| {
                it.position.map_or(true, |p| self.can_access_items(p))
                    && self
                        .item_definition(it.kind)
                        .is_some_and(|d| d.container.is_some())
                    && self.conjured_seconds(it.id).is_none()
                    && (water || self.contents(it.id).map_or(true, |s| s.poison == 0))
            })
            .collect::<Vec<_>>();
        let load = self.load();
        for (part, tank) in v.parts.iter().enumerate() {
            let def = &data.parts()[&tank.part];
            if tank.hp == 0
                || !def.flags.contains("FLUIDTANK")
                || !water && tank.liquid.is_some_and(|l| l.poison > 0)
            {
                continue;
            }
            let source = tank
                .fuel
                .as_deref()
                .filter(|_| hose && tank.charges != 0)
                .and_then(|name| Some((name, items.item_kind(name)?)));
            for vessel in &vessels {
                let item = vessel.id;
                if let Some((name, kind)) = source {
                    let room = self.tank_vessel_room(*vessel, kind, load);
                    let available = u32::from(room).min(tank.charges) as u16;
                    if available > 0 {
                        result.push(TankOption {
                            part,
                            item,
                            liquid: name.into(),
                            drain: true,
                            available,
                        });
                    }
                }
                if let Some(stack) = self.contents(item).filter(|_| !engine_on) {
                    let liquid = self.item_id(stack.kind);
                    let available =
                        tank.room(items, def, liquid).min(u32::from(stack.charges)) as u16;
                    if available > 0 {
                        result.push(TankOption {
                            part,
                            item,
                            liquid: liquid.into(),
                            drain: false,
                            available,
                        });
                    }
                }
            }
        }
        result
    }

    pub(super) fn vessel_tank_liquid(&self, item: u64) -> Option<TankLiquid> {
        let stack = self.contents(item)?;
        let now = self.tank_turn();
        let mut liquid = TankLiquid::fresh(self.map.catalog(), self.item_id(stack.kind), now)
            .or_else(|| {
                (stack.poison > 0 || !stack.marks.is_none()).then_some(TankLiquid {
                    poison: 0,
                    marks: Default::default(),
                    rot_seconds: 0,
                    last_rot_check: now,
                })
            })?;
        liquid.poison = stack.poison;
        liquid.marks = stack.marks;
        if let Some(food) = self.food(item).filter(|f| f.stats.spoils_seconds > 0) {
            liquid.rot_seconds = food.age_seconds.min(i32::MAX as u64);
        }
        Some(liquid)
    }

    /// An ACT_FILL_LIQUID turn moves up to four litres in six seconds.
    /// A single charge can exceed that volume and still makes progress.
    fn siphon_rate(&self, kind: Item) -> Result<u16> {
        let liquid = self.item_definition(kind).context("unknown tank liquid")?;
        ensure!(liquid.volume_ml > 0, "invalid liquid volume");
        let amount = 666 * u128::from(liquid.stack_size) / liquid.volume_ml as u128;
        Ok(amount.clamp(1, u128::from(u16::MAX)) as u16)
    }

    fn siphon_turn(&mut self, id: u32, option: &TankOption, amount: u16, kind: Item) -> Result<()> {
        let tank = &self.vehicle(id).context("tank vehicle disappeared")?.parts[option.part];
        let load = self.load();
        // Only a new stack copies the source poison. Topping up retains
        // the existing destination's value, including zero.
        let poison = tank
            .liquid
            .filter(|_| self.contents(option.item).is_none())
            .map_or(0, |liquid| liquid.poison);
        let age = tank
            .liquid
            .filter(|_| {
                self.map
                    .catalog()
                    .food_stats(kind)
                    .is_some_and(|stats| stats.spoils_seconds > 0)
            })
            .map_or(0, |l| l.rot_seconds);
        let marks = tank
            .liquid
            .filter(|_| self.contents(option.item).is_none())
            .map_or_else(Default::default, |liquid| liquid.marks);
        self.add_aged_liquid(
            option.item,
            kind,
            amount,
            i128::from(age) * i128::from(MOVES_PER_TURN),
        )?;
        self.taint_liquid(option.item, poison, marks);
        self.validate_liquid_load(load)?;
        let tank = &mut self.vehicle_mut(id).parts[option.part];
        tank.remove_charges(u32::from(amount));
        if tank.charges == 0 {
            tank.fuel = None;
        }
        Ok(())
    }

    pub fn vehicle_tank_action(
        &mut self,
        id: u32,
        option: TankOption,
        amount: u16,
    ) -> Result<VehicleReport> {
        ensure!(
            !self.conjured_vehicle(id),
            "a conjured vehicle keeps its liquids"
        );
        ensure!(
            amount > 0 && self.vehicle_tank_options(id).contains(&option),
            "invalid or stale vehicle tank selection"
        );
        let kind = self
            .map
            .catalog()
            .item_kind(&option.liquid)
            .context("unknown liquid")?;
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        let amount = amount.min(option.available);
        let mut done = 0;
        if option.drain {
            let rate = next.siphon_rate(kind)?;
            let mut room = option.available;
            loop {
                let drawn = rate.min(amount - done).min(room);
                next.siphon_turn(id, &option, drawn, kind)?;
                done += drawn;
                let start = next.elapsed_moves;
                let elapsed = MOVES_PER_TURN.saturating_add(next.trap_delay());
                next.advance_clock(Outcome::Waited, elapsed, elapsed, next.load());
                if done == amount
                    || next.hp == 0
                    || next.damage_taken() > 0
                    || next.blocked_damage() > 0
                    || next.trap_alert()
                    || next.passed_out()
                    || next.symptom_cost_since(start) > 0
                    || next.grabbed()
                {
                    break;
                }
                // Do not undo a paid turn if the hose, vessel, liquid or
                // reachable mount was lost while the world advanced.
                let Some(current) = next.vehicle_tank_options(id).into_iter().find(|o| {
                    o.drain
                        && o.part == option.part
                        && o.item == option.item
                        && o.liquid == option.liquid
                }) else {
                    break;
                };
                room = current.available;
            }
        } else {
            let source = next
                .contents(option.item)
                .context("empty source vessel")?
                .charges;
            let incoming = next.vessel_tank_liquid(option.item);
            next.drain_vessel(option.item, amount)?;
            next.vehicle_mut(id).parts[option.part].receive(
                &option.liquid,
                u32::from(amount),
                u32::from(source),
                incoming,
            );
            done = amount;
            let elapsed = next.elapsed_cost(1000).saturating_add(next.trap_delay());
            next.advance_clock(Outcome::Waited, 1000, elapsed, next.load());
        }
        let report = VehicleReport {
            transferred: u32::from(done),
            elapsed: next.elapsed_moves - self.elapsed_moves,
            ..Default::default()
        };
        *self = next;
        Ok(report)
    }
}
