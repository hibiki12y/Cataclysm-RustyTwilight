//! A vehicle battery charge is one kJ. Keep fractional charges in joules.
//! The drive consumes one simulated second of power per driving action.
use super::{
    bunker_capacity, noise, systems::Systems, tank_capacity, Vehicle, VehicleCatalog, World,
};
use crate::{overmap::LevelCoord, Catalog, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    pub(in crate::world) fn engine_heater_on(&self, vehicle: &Vehicle) -> bool {
        // One engine warms every deck.
        let vehicle = self.lowest_deck(vehicle.id).unwrap_or(vehicle);
        vehicle.engine_on
            && self.fleet.as_ref().is_some_and(|fleet| {
                self.whole(vehicle)
                    .working(&fleet.data)
                    .any(|(p, d)| !p.systems.engine_off && d.flags.contains("E_HEATER"))
            })
    }

    /// The fuel of the one needle in the sidebar, with what is left and what
    /// the tanks hold. As in `vehicle::print_fuel_indicators`, a running
    /// engine goes first and legs have none.
    pub fn vehicle_gauge(&self, id: u32) -> Option<(String, u64, u64)> {
        let v = &*self.whole(self.vehicle(id)?);
        let data = &self.fleet.as_ref()?.data;
        let items = self.map.catalog();
        let flight = self.in_wave(crate::world::gates::V_FLIGHT);
        let wind = self.in_wave(crate::world::gates::VEH_WIND_ENGINE);
        let animal = self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE);
        let held = |fuel: &str| match fuel {
            "battery" => v.capacity(data, items),
            _ => (v.working(data))
                .filter(|(part, _)| part.fuel.as_deref().map_or(true, |held| held == fuel))
                .map(|(_, def)| {
                    let cap = tank_capacity(items, def, fuel);
                    let cap = if cap > 0 || !flight {
                        cap
                    } else {
                        bunker_capacity(items, data, def, fuel)
                    };
                    u64::from(cap)
                })
                .sum(),
        };
        let engines = v.working(data).filter(|(_, d)| d.has_flag("ENGINE"));
        let burnt = engines.flat_map(|(_, d)| d.fuels.iter().map(String::as_str));
        let stored = v.parts.iter().filter_map(|part| part.fuel.as_deref());
        let (fuel, room) = burnt
            .chain(stored)
            .chain(["battery"])
            .filter(|&fuel| {
                fuel != "muscle" && !(wind && fuel == "wind") && !(animal && fuel == "animal")
            })
            .map(|fuel| (fuel, held(fuel)))
            .find(|&(_, room)| room > 0)?;
        let left = match fuel {
            "battery" => v.battery_j,
            _ => v.fuel(fuel),
        };
        Some((fuel.to_owned(), left, room))
    }

    /// BN `vehicle::part_vpower_w` for harnessed animals (`vehicle.cpp:1630`).
    /// Returns 0 pre-`VEH_ANIMAL_ENGINE` so older waves replay identically.
    pub(in crate::world::vehicles) fn animal_pull_watts(
        &self,
        v: &Vehicle,
        data: &VehicleCatalog,
    ) -> i64 {
        if !self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE) {
            return 0;
        }
        let catalog = self.map.catalog();
        v.parts
            .iter()
            .filter_map(|p| {
                let spawn = p.systems.harness?;
                if p.hp == 0
                    || !data
                        .parts()
                        .get(&p.part)
                        .is_some_and(|d| d.fuels.iter().any(|f| f == "animal"))
                {
                    return None;
                }
                let mon = self.zombies.iter().find(|m| m.spawn_index == spawn)?;
                let def = catalog.monster_definition(mon.kind.id())?;
                // BN m_size enum: TINY=1, SMALL=2, MEDIUM=3, LARGE=4, HUGE=5.
                let size = i64::from(def.creature_size() as u8) + 1;
                let ratio_five = f64::from(def.mount_ratio_millionths) * 5.0 / 1_000_000.0;
                let watts = (f64::from(def.speed) * (size * 3) as f64 * ratio_five).round() as i64;
                Some(watts.max(0))
            })
            .sum()
    }

    /// Whether `item` is an accessible solid-fuel stack that a working bunker
    /// on `vehicle` can hold for one of its working engines.
    pub fn solid_fuel_item(&self, vehicle: u32, item: u64) -> bool {
        if !self.in_wave(crate::world::gates::V_FLIGHT) {
            return false;
        }
        let Some(v) = self.vehicle(vehicle) else {
            return false;
        };
        let Some(fleet) = self.fleet.as_ref() else {
            return false;
        };
        let data = &fleet.data;
        let Some(it) = self.instance(item) else {
            return false;
        };
        if it.equipped
            || self.contents(item).is_some()
            || !it.position.map_or(true, |p| self.can_access_items(p))
            || self.pack_charges(item).unwrap_or(0) == 0
        {
            return false;
        }
        let fuel = self.item_id(it.kind);
        data.0.fuel_j.contains_key(fuel)
            && v.working(data)
                .any(|(_, d)| d.has_flag("ENGINE") && d.fuels.iter().any(|f| f == fuel))
            && v.working(data)
                .any(|(_, d)| bunker_capacity(self.map.catalog(), data, d, fuel) > 0)
    }
}

pub(super) enum Source {
    Battery(u64),
    Liquid(String, u32),
    Pedals,
    Animal,
    Wind,
}
impl Vehicle {
    pub(super) fn capacity(&self, data: &VehicleCatalog, items: &Catalog) -> u64 {
        self.working(data)
            .filter_map(|(_, def)| items.item_definition(&def.item)?.battery)
            .map(|b| u64::from(b.capacity) * 1000)
            .sum()
    }
    pub(super) fn lamp_watts(&self, data: &VehicleCatalog) -> u64 {
        self.working(data)
            .filter(|(_, d)| d.epower < 0 && d.flags.iter().any(|f| f.ends_with("_LIGHT")))
            .map(|(_, d)| u64::from(d.epower.unsigned_abs()))
            .sum()
    }
    pub(super) fn accessory_watts(&self, data: &VehicleCatalog, systems: Systems) -> u64 {
        let lamps = if self.lights_on {
            self.lamp_watts(data)
        } else {
            0
        };
        (self.cooling_watts(data) + lamps).saturating_add(systems.load(self, data))
    }
    pub(super) fn panel_watts(&self, world: &World<'_>, data: &VehicleCatalog) -> u64 {
        let Some(map) = world.zone_map(&self.zone) else {
            return 0;
        };
        if map.elevation() < 0 || LevelCoord::from_zone_id(&self.zone).is_some_and(|c| c.z < 0) {
            0
        } else {
            self.working(data)
                .filter(|(p, d)| {
                    d.epower > 0
                        && d.flags.contains("SOLAR_PANEL")
                        && self
                            .position(p.offset)
                            .and_then(|p| map.at(p))
                            .is_some_and(|c| !c.terrain.flags.contains("INDOORS"))
                })
                .map(|(_, d)| d.epower as u64)
                .sum()
        }
    }
    pub(super) fn source(&self, data: &VehicleCatalog, tile_cost: u16) -> Option<Source> {
        self.source_with_flags(data, tile_cost, false, false)
    }
    pub(super) fn source_with_wind(
        &self,
        data: &VehicleCatalog,
        tile_cost: u16,
        wind: bool,
    ) -> Option<Source> {
        self.source_with_flags(data, tile_cost, wind, false)
    }
    pub(super) fn has_working_engine(&self, data: &VehicleCatalog, animal: bool) -> bool {
        self.working(data).any(|(p, d)| {
            !p.systems.engine_off
                && d.flags.contains("ENGINE")
                && (d.power > 0 || animal && d.fuels.iter().any(|f| f == "animal"))
        })
    }

    pub(super) fn source_with_flags(
        &self,
        data: &VehicleCatalog,
        tile_cost: u16,
        wind: bool,
        animal: bool,
    ) -> Option<Source> {
        self.source_with_load(data, tile_cost, wind, animal, 1000)
    }

    pub(super) fn source_with_load(
        &self,
        data: &VehicleCatalog,
        tile_cost: u16,
        wind: bool,
        animal: bool,
        load_permille: u32,
    ) -> Option<Source> {
        let mut pedals = None;
        let mut wind_src = None;
        for (part, engine) in self.working(data).filter(|(p, d)| {
            !p.systems.engine_off
                && d.flags.contains("ENGINE")
                && (d.power > 0 || animal && d.fuels.iter().any(|f| f == "animal"))
        }) {
            // A road tile costs two. Increase demand on rough ground and scale
            // by throttle load (1000 permille = wide-open throttle, #460).
            let demand = (u64::from(engine.consumption.max(1))
                * u64::from(tile_cost.max(2))
                * u64::from(super::faults::fuel_factor(part))
                * u64::from(load_permille)
                / 2_000)
                .max(1);
            for fuel in &engine.fuels {
                match fuel.as_str() {
                    "muscle" => pedals = Some(Source::Pedals),
                    "wind" if wind => wind_src = Some(Source::Wind),
                    "wind" => {}
                    "animal" if self.has_harnessed_animal(data) => return Some(Source::Animal),
                    "animal" => {}
                    "battery" if self.battery_j >= demand => return Some(Source::Battery(demand)),
                    "battery" => {}
                    _ => {
                        if let Some(&energy) = data.0.fuel_j.get(fuel) {
                            let charges = demand.div_ceil(u64::from(energy));
                            if self.fuel(fuel) >= charges {
                                return Some(Source::Liquid(fuel.clone(), charges as u32));
                            }
                        }
                    }
                }
            }
        }
        wind_src.or(pedals)
    }
    /// BN `is_alternator_on`: a broken drive belt stops the alternator of its
    /// engine.
    pub(super) fn belt_broken_at(&self, data: &VehicleCatalog, offset: [i16; 2]) -> bool {
        self.working(data).any(|(e, d)| {
            e.offset == offset
                && !e.systems.engine_off
                && d.flags.contains("ENGINE")
                && super::faults::belt_broken(e)
        })
    }
    pub(super) fn run_engine(
        &mut self,
        world: &mut World<'_>,
        data: &VehicleCatalog,
        source: Source,
    ) -> Result<()> {
        match source {
            Source::Battery(joules) => {
                self.battery_j -= joules;
                return Ok(());
            }
            Source::Liquid(id, mut charges) => {
                for part in self
                    .parts
                    .iter_mut()
                    .filter(|p| p.hp > 0 && p.fuel.as_ref() == Some(&id))
                {
                    let n = charges.min(part.charges);
                    charges -= n;
                    part.remove_charges(n);
                    if charges == 0 {
                        break;
                    }
                }
            }
            Source::Pedals => {
                if let Some(s) = world.survivor.as_mut() {
                    let rules = world.map.catalog().stamina_rules();
                    let burn = s
                        .move_burn(MOVES_PER_TURN * 2, rules, false)
                        .saturating_add(rules.regen);
                    s.stamina = s.stamina.checked_sub(burn).context("too tired to pedal")?;
                }
            }
            Source::Animal | Source::Wind => {}
        }
        let alternator: u64 = self
            .working(data)
            .filter(|(a, d)| {
                d.flags.contains("ALTERNATOR")
                    && d.epower > 0
                    && !self.belt_broken_at(data, a.offset)
            })
            .map(|(_, d)| d.epower as u64)
            .sum();
        self.battery_j =
            (self.battery_j + alternator).min(self.capacity(data, world.map.catalog()));
        Ok(())
    }
    /// Take what the engines burn at rest in this second.
    pub(super) fn idle_fuel(&mut self, data: &VehicleCatalog, load: u32, second: u64) {
        for (fuel, watts) in noise::appetite(self, data) {
            let Some(&joules) = data.0.fuel_j.get(&fuel) else {
                continue;
            };
            let mut charges = noise::sip(watts, load, joules, second);
            let tanks = self
                .parts
                .iter_mut()
                .filter(|p| p.hp > 0 && p.fuel.as_ref() == Some(&fuel));
            for part in tanks {
                let n = charges.min(part.charges);
                charges -= n;
                part.remove_charges(n);
                if charges == 0 {
                    break;
                }
            }
        }
    }
    pub(super) fn refill(
        &mut self,
        world: &mut World<'_>,
        data: &VehicleCatalog,
        item: u64,
        amount: u16,
    ) -> Result<u32> {
        let Some(liquid) = world.contents(item) else {
            ensure!(
                world.in_wave(crate::world::gates::V_FLIGHT),
                "expected a filled vessel"
            );
            let it = world.instance(item).context("expected a filled vessel")?;
            ensure!(
                !it.equipped && it.position.map_or(true, |p| world.can_access_items(p)),
                "inaccessible fuel"
            );
            let available = world
                .pack_charges(item)
                .filter(|&c| c > 0)
                .context("expected a filled vessel")?;
            let fuel = world.item_id(it.kind).to_owned();
            ensure!(
                data.0.fuel_j.contains_key(&fuel)
                    && self
                        .working(data)
                        .any(|(_, d)| d.has_flag("ENGINE") && d.fuels.iter().any(|f| f == &fuel)),
                "incompatible engine fuel"
            );
            let wanted = u32::from(amount.min(available));
            let mut left = wanted;
            for part in &mut self.parts {
                if left == 0 {
                    break;
                }
                if part.hp == 0
                    || (part.charges != 0 && part.fuel.as_deref() != Some(fuel.as_str()))
                {
                    continue;
                }
                let def = &data.parts()[&part.part];
                let capacity = bunker_capacity(world.map.catalog(), data, def, &fuel);
                let transfer = left.min(capacity.saturating_sub(part.charges));
                if transfer > 0 {
                    part.fuel = Some(fuel.clone());
                    part.charges += transfer;
                    left -= transfer;
                }
            }
            ensure!(left < wanted, "no compatible tank space");
            world.drain_solid_fuel(item, (wanted - left) as u16)?;
            return Ok(wanted - left);
        };
        let fuel = world.item_id(liquid.kind);
        ensure!(
            data.0.fuel_j.contains_key(fuel)
                && world
                    .whole(self)
                    .working(data)
                    .any(|(_, d)| d.flags.contains("ENGINE") && d.fuels.iter().any(|f| f == fuel)),
            "incompatible engine fuel"
        );
        let wanted = u32::from(amount.min(liquid.charges));
        let mut left = wanted;
        let incoming = world.vessel_tank_liquid(item);
        for part in &mut self.parts {
            if left == 0 {
                break;
            }
            if part.hp == 0 || (part.charges != 0 && part.fuel.as_deref() != Some(fuel)) {
                continue;
            }
            let def = &data.parts()[&part.part];
            if world.tank_liquids_enabled() && !def.accepts_liquid(fuel) {
                continue;
            }
            let capacity = tank_capacity(world.map.catalog(), def, fuel);
            let transfer = left.min(capacity.saturating_sub(part.charges));
            if transfer > 0 {
                if world.tank_liquids_enabled() {
                    part.receive(
                        fuel,
                        transfer,
                        u32::from(liquid.charges) - (wanted - left),
                        incoming,
                    );
                } else {
                    part.fuel = Some(fuel.into());
                    part.charges += transfer;
                }
                left -= transfer;
            }
        }
        ensure!(left < wanted, "no compatible tank space");
        world.drain_vessel(item, (wanted - left) as u16)?;
        Ok(wanted - left)
    }
}

impl World<'_> {
    /// Sample irradiance on aligned minute boundaries and account for all
    /// completed seconds, including a partial first or last minute.
    pub(in crate::world) fn advance_vehicle_power(
        &mut self,
        start: u64,
    ) -> super::refrigeration::Blackouts {
        self.prune_grid_entries();
        if self.has_grid_links()
            && self.vehicle_refrigeration_enabled()
            && self.has_native_networks()
        {
            return self.advance_linked_power(start);
        }
        self.advance_vehicle_span(start, self.elapsed_moves)
    }

    pub(super) fn advance_vehicle_span(
        &mut self,
        start: u64,
        end: u64,
    ) -> super::refrigeration::Blackouts {
        let mut blackouts = super::refrigeration::Blackouts::new();
        let Some(mut fleet) = self.fleet.take() else {
            return blackouts;
        };
        let second = u64::from(MOVES_PER_TURN);
        let end = end / second;
        if start / second >= end {
            self.fleet = Some(fleet);
            return blackouts;
        }
        let systems = self.systems();
        let generators = self.in_wave(crate::world::gates::VEH_GENERATORS);
        let (linked, banks, mut darkened) =
            fleet.advance_grid_vehicles(self, start / second, end, &mut blackouts);
        darkened |= fleet.advance_networks(self, start / second, end, &mut blackouts, &linked);
        let cables = fleet.state.cables.as_ref();
        let data = &fleet.data;
        for v in &mut fleet.state.vehicles {
            if v.folded_item.is_some()
                || linked.contains(&v.id)
                || cables.is_some_and(|c| c.members(v.id).is_some())
                || !v.needs_power_tick(data)
            {
                continue;
            }
            let mut time = start / second;
            if time >= end {
                break;
            }
            let mut load = v.accessory_watts(data, systems);
            let panels = v.panel_watts(self, data);
            let steady = panels == 0 && systems.supply(self, v, data, time / 60 * 60).is_none();
            let reactor = generators && super::generators::running(v, data);
            if steady && load == 0 && !reactor {
                continue;
            }
            let capacity = v.capacity(data, self.map.catalog());
            if steady && load == 0 && v.battery_j >= capacity {
                continue;
            }
            let mut sampled = None;
            while time < end {
                let minute = time / 60 * 60;
                // A reactor follows the battery second by second.
                let burning = reactor && (load > 0 || v.battery_j < capacity);
                let next = if burning {
                    time + 1
                } else if steady {
                    end
                } else {
                    end.min(minute + 60)
                };
                let given = match sampled {
                    Some((at, watts)) if at == minute => watts,
                    _ => {
                        let solar = if panels == 0 {
                            0
                        } else {
                            let light = fleet.calendar.at(minute * second).solar_light;
                            (panels as f64 * f64::from(light) / 100.).round() as u64
                        };
                        let supply = systems.supply(self, v, data, minute).unwrap_or(0);
                        sampled = Some((minute, solar.saturating_add(supply)));
                        solar.saturating_add(supply)
                    }
                };
                let power = if burning {
                    let demand = capacity.saturating_sub(v.battery_j).saturating_add(load);
                    given.saturating_add(super::generators::react(v, data, demand))
                } else {
                    given
                };
                let span = next - time;
                if power >= load {
                    v.battery_j = v
                        .battery_j
                        .saturating_add((power - load).saturating_mul(span))
                        .min(capacity);
                } else {
                    let draw = load - power;
                    let lit = span.min(v.battery_j.div_ceil(draw));
                    v.battery_j = v.battery_j.saturating_sub(draw.saturating_mul(lit));
                    if v.battery_j == 0 {
                        darkened |= v.shines();
                        if !v.cooling_parts.is_empty() {
                            blackouts.insert(
                                v.id,
                                ((time + lit) * second, std::mem::take(&mut v.cooling_parts)),
                            );
                        }
                        v.lights_on = false;
                        systems.dark(v);
                        load = 0;
                        v.battery_j = power.saturating_mul(span - lit).min(capacity);
                    }
                }
                time = next;
            }
        }
        self.fleet = Some(fleet);
        if let Some(banks) = banks {
            self.commit_banks(&banks);
        }
        if darkened {
            self.refresh_vehicle_sight();
        }
        blackouts
    }

    /// Modern campaigns account for electricity alongside the food clock.
    /// Retain the historical order for older replays and clear dead riders
    /// after the other world effects have acted on this turn.
    pub(in crate::world) fn finish_vehicle_turn(&mut self, start: u64) {
        if !self.vehicle_refrigeration_enabled() {
            self.advance_vehicle_power(start);
        }
        let wind = self.in_wave(crate::world::gates::VEH_WIND_ENGINE);
        let animal = self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE);
        let fuel_scaling = self.in_wave(crate::world::gates::VEH_FUEL_LOAD_SCALING);
        let driving_skill = self.skill("driving");
        if let Some(mut fleet) = self.fleet.take() {
            // Accessories can spend the last charge needed for motion
            // after the driving action paid for its own engine work.
            if fleet.state.refrigeration {
                let state = &mut fleet.state;
                for i in 0..state.vehicles.len() {
                    let v = &state.vehicles[i];
                    let load = if !fuel_scaling || v.speed == 0 {
                        1000
                    } else {
                        super::noise::skilled(
                            super::noise::throttle_load(v.speed, v.speed, false).unwrap_or(1000),
                            driving_skill,
                        )
                    };
                    if v.speed != 0
                        && !v.is_upper_deck()
                        && state
                            .whole(v)
                            .source_with_load(&fleet.data, 2, wind, animal, load)
                            .is_none()
                    {
                        let v = &mut state.vehicles[i];
                        v.speed = 0;
                        v.engine_on = false;
                    }
                }
            }
            fleet
                .state
                .passengers
                .retain(|&id, _| self.npc(id).is_some_and(|n| n.alive()));
            self.fleet = Some(fleet);
        }
        self.pass_vehicle_systems(start);
        self.sync_decks();
        if self.has_bionic("bio_remote") {
            self.settle_implant_remote();
        }
        self.settle_vehicle_grab();
    }
}
