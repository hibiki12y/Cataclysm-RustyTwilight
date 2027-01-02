//! Internal tanks store BN fuel charges. Loading a tank and subsequently
//! burning a charge are separate actions. Fuel saving is on by default.
use super::{gates, Bionic, Bionics, Catalog, Outcome, Wave, World, MOVES_PER_TURN};
use crate::catalog::{added_kind, Kind};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const OVERRIDE: &str = "bio_reactoroverride";

pub(super) fn cable(b: &Bionic) -> bool {
    b.remote_j >= 1000 && b.time == 1 && b.flags.contains("BIONIC_TOGGLED")
}

pub(in crate::world) fn is_generator(data: &Catalog, b: &Bionic, wave: Option<Wave>) -> bool {
    b.generator() || data.generic_generator(b, wave)
}

pub(in crate::world) fn fueled_in(data: &Catalog, b: &Bionic, wave: Option<Wave>) -> bool {
    is_generator(data, b, wave) || cable(b)
}

pub(in crate::world) fn fueled(b: &Bionic) -> bool {
    b.generator() || cable(b)
}

fn selectable(percent: u8) -> bool {
    matches!(percent, 0 | 25 | 50 | 75 | 99)
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Devices {
    fuel: BTreeMap<String, u32>,
    heat: u16,
    /// BN charge_time is one turn for supported toggled generators.
    startup: BTreeSet<String>,
    auto_start: BTreeMap<String, u8>,
    /// BN's SAFE_FUEL_OFF flag, absent on earlier saves.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    waste_fuel: BTreeSet<String>,
    /// Free seconds of the devices of a BN import.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) timers: BTreeMap<String, u32>,
}
impl Devices {
    pub(super) fn validate(&self, data: &Catalog, state: &Bionics) -> Result<()> {
        let switch = |id: &String| {
            state.installed.contains_key(id)
                && data.bionic(id).is_some_and(|b| {
                    data.added_bionic(b, state.wave) == Some(Kind::Switch)
                        || state.module_rules().scenario_switch(b) && b.time == 1
                })
        };
        let generator = |id: &String| {
            state.installed.contains_key(id)
                && data
                    .bionic(id)
                    .is_some_and(|b| fueled_in(data, b, state.wave))
        };
        ensure!(
            self.startup.iter().all(|id| (generator(id) || switch(id))
                && state.active.contains(id)
                && data.bionic(id).is_some_and(|b| b.time == 1))
                && self.waste_fuel.iter().all(generator)
                && self
                    .auto_start
                    .iter()
                    .all(|(id, n)| generator(id) && *n <= 100),
            "invalid generator control"
        );
        ensure!(self.heat <= 1000, "invalid implant heat");
        super::timers::validate(data, state, &self.timers)?;
        Bionics::validate_fuel(data, &state.installed, &self.fuel, state.wave)
    }
    pub(super) fn same_reserves(
        &self,
        initial: &Self,
        data: &Catalog,
        rules: super::ModuleRules,
    ) -> bool {
        // A new survivor can start a charge timer without spending a turn.
        // Only the timers brought in by an import are part of its reserves.
        let imported = |id: &&String| {
            !data
                .bionic(id)
                .is_some_and(|b| rules.scenario_switch(b) && b.time > 1)
        };
        self.fuel == initial.fuel
            && self.heat == initial.heat
            // A setting costs no time. A non-menu threshold can only have
            // come from the original BN record.
            && self.auto_start.iter().all(|(id, n)| {
                selectable(*n) || initial.auto_start.get(id) == Some(n)
            })
            && self
                .timers
                .keys()
                .filter(imported)
                .eq(initial.timers.keys().filter(imported))
    }
    pub(super) fn switch(
        &mut self,
        data: &Catalog,
        b: &Bionic,
        on: bool,
        scenario_switch: bool,
        wave: Option<Wave>,
    ) {
        // BN starts the charge time again.
        if let Some(left) = self.timers.get_mut(&b.id).filter(|_| on) {
            *left = b.time;
        }
        if on
            && b.time == 1
            && (fueled_in(data, b, wave)
                || scenario_switch
                || added_kind(&b.id) == Some(Kind::Switch))
        {
            self.startup.insert(b.id.clone());
        } else {
            self.startup.remove(&b.id);
        }
    }
    /// A device whose cost covers several seconds pays after the first of
    /// these periods, not every second.
    pub(super) fn wait_charge_time(&mut self, data: &Catalog, b: &Bionic, wave: Option<Wave>) {
        if b.time > 1 && !is_generator(data, b, wave) {
            self.timers.insert(b.id.clone(), b.time);
        }
    }
    /// Take the switches of the survival rules out of the free first second.
    /// Generators take themselves out when they generate.
    pub(super) fn take_free_switches(&mut self, data: &Catalog, wave: Option<Wave>) -> Vec<String> {
        let free: Vec<_> = self
            .startup
            .iter()
            .filter(|id| data.bionic(id).is_some_and(|b| !fueled_in(data, b, wave)))
            .cloned()
            .collect();
        for id in &free {
            self.startup.remove(id);
        }
        free
    }
    pub(super) fn remove(&mut self, b: &Bionic) {
        self.timers.remove(&b.id);
        self.startup.remove(&b.id);
        self.auto_start.remove(&b.id);
        self.waste_fuel.remove(&b.id);
        for id in &b.fuel_options {
            self.fuel.remove(id);
        }
    }
    fn stored(&self, b: &Bionic) -> u64 {
        b.fuel_options
            .iter()
            .filter_map(|s| self.fuel.get(s))
            .map(|&n| u64::from(n))
            .sum()
    }
}

impl Bionics {
    pub(in crate::world) fn validate_fuel(
        data: &Catalog,
        installed: &BTreeMap<String, u16>,
        fuel: &BTreeMap<String, u32>,
        wave: Option<Wave>,
    ) -> Result<()> {
        ensure!(
            fuel.is_empty() || data.implant_rules(),
            "internal tanks disabled"
        );
        let mut unclaimed = fuel.clone();
        for id in installed.keys() {
            let b = data.bionic(id).context("unknown generator")?;
            if !is_generator(data, b, wave) {
                continue;
            }
            let mut used = 0u64;
            for name in &b.fuel_options {
                if let Some(n) = unclaimed.remove(name) {
                    ensure!(
                        n > 0
                            && data
                                .item_definition(name)
                                .is_some_and(|d| d.fuel_j > 0 && !d.flags.contains("PERPETUAL")),
                        "invalid internal fuel"
                    );
                    used += u64::from(n);
                }
            }
            ensure!(
                used <= u64::from(b.fuel_capacity),
                "internal fuel tank over capacity"
            );
        }
        ensure!(unclaimed.is_empty(), "fuel has no compatible tank");
        Ok(())
    }
}
impl World<'_> {
    /// Only installed, fuel-powered devices have these two controls.
    pub fn bionic_fuel_saving(&self, id: &str) -> Option<bool> {
        let state = self.bionics.as_ref()?;
        let devices = state.devices.as_ref()?;
        let data = self.map.catalog();
        (state.installed.contains_key(id) && fueled_in(data, data.bionic(id)?, self.wave()))
            .then(|| !devices.waste_fuel.contains(id))
    }
    pub fn bionic_auto_start(&self, id: &str) -> Option<u8> {
        self.bionics
            .as_ref()?
            .devices
            .as_ref()?
            .auto_start
            .get(id)
            .copied()
    }
    fn fuel_controls(&mut self, id: &str) -> Result<&mut Devices> {
        ensure!(
            self.bionic_fuel_saving(id).is_some(),
            "not a fueled implant"
        );
        Ok(self
            .bionics
            .as_mut()
            .and_then(|s| s.devices.as_mut())
            .expect("checked"))
    }
    pub fn toggle_bionic_fuel_saving(&mut self, id: &str) -> Result<()> {
        let waste = &mut self.fuel_controls(id)?.waste_fuel;
        if !waste.remove(id) {
            waste.insert(id.into());
        }
        Ok(())
    }
    /// None disables auto start. Zero starts at an empty reserve.
    pub fn set_bionic_auto_start(&mut self, id: &str, percent: Option<u8>) -> Result<()> {
        let settings = &mut self.fuel_controls(id)?.auto_start;
        if let Some(n) = percent {
            ensure!(selectable(n), "invalid start threshold");
            settings.insert(id.into(), n);
        } else {
            settings.remove(id);
        }
        Ok(())
    }
    pub fn implant_fuel(&self) -> Option<&BTreeMap<String, u32>> {
        Some(&self.bionics.as_ref()?.devices.as_ref()?.fuel)
    }
    pub fn implant_heat(&self) -> u16 {
        self.bionics
            .as_ref()
            .and_then(|s| s.devices.as_ref())
            .map_or(0, |d| d.heat)
    }
    pub(in crate::world) fn import_implant_fuel(
        &mut self,
        fuel: &BTreeMap<String, u32>,
        startup: &BTreeSet<String>,
        auto_start: &BTreeMap<String, u8>,
    ) -> Result<()> {
        if fuel.is_empty() && startup.is_empty() && auto_start.is_empty() {
            return Ok(());
        }
        let s = self.bionics.as_mut().context("missing BN implants")?;
        Bionics::validate_fuel(self.map.catalog(), &s.installed, fuel, s.wave)?;
        let d = s.devices.as_mut().context("missing internal tanks")?;
        d.fuel.clone_from(fuel);
        d.startup.clone_from(startup);
        d.auto_start.clone_from(auto_start);
        s.devices
            .as_ref()
            .expect("imported")
            .validate(self.map.catalog(), s)
    }
    pub fn tank_space(&self, b: &Bionic) -> Option<u32> {
        let d = self.bionics.as_ref()?.devices.as_ref()?;
        (is_generator(self.map.catalog(), b, self.wave())
            && b.fuel_capacity > 0
            && self.has_bionic(&b.id))
        .then(|| b.fuel_capacity.saturating_sub(d.stored(b) as u32))
    }
    /// A whole reactor cell is converted into internal charges at the
    /// generator's catalog multiplier. It cannot be partially consumed.
    pub fn reactor_fuel(&self, id: u64) -> Option<(u32, u32)> {
        let it = self.instance(id)?;
        let def = self.item_definition(it.kind)?;
        if it.position.is_some()
            || it.equipped
            || def.id != "plut_cell"
            || self.conjured_seconds(id).is_some()
        {
            return None;
        }
        self.installed_bionics()
            .filter(|(b, _)| {
                self.tank_space(b).is_some()
                    && b.fuel_options.contains(&def.id)
                    && b.fuel_multiplier > 0
            })
            .map(|(b, _)| {
                (
                    b.fuel_multiplier,
                    (f64::from(def.fuel_j) * b.fuel_efficiency).round() as u32,
                )
            })
            .max()
    }
    pub(super) fn store_implant_fuel(&mut self, id: u64, requested: u32) -> Result<u32> {
        ensure!(
            self.hp > 0 && self.instance(id).is_some_and(|i| i.position.is_none()),
            "need carried fuel"
        );
        let mut multiplier = 1;
        let (fuel, available) = if let Some((ratio, _)) = self.reactor_fuel(id) {
            multiplier = ratio;
            (
                "plut_cell".to_owned(),
                u32::from(self.pack_charges(id).context("missing cell")?),
            )
        } else if let Some(cell) = self.battery(id) {
            ("battery".to_owned(), cell.charges)
        } else {
            let stack = self.contents(id).context("need a fuel container")?;
            ensure!(self.liquid_fuel_j(id).is_some(), "invalid liquid fuel");
            (
                self.item_id(stack.kind).to_owned(),
                u32::from(stack.charges),
            )
        };
        let room = self
            .installed_bionics()
            .filter(|(b, _)| b.fuel_options.contains(&fuel))
            .filter_map(|(b, _)| self.tank_space(b))
            .max()
            .unwrap_or(0);
        let n = requested.min(available).min(room / multiplier);
        ensure!(n > 0, "no usable fuel or tank space");
        if fuel == "plut_cell" {
            for _ in 0..n {
                self.spend_portion(id);
            }
        } else if fuel == "battery" {
            ensure!(
                self.change_battery(id, n, false) == Ok(Outcome::Discharged(n)),
                "battery unavailable"
            );
        } else {
            self.remove_liquid_portions(id, n as u16);
        }
        let d = self
            .bionics
            .as_mut()
            .expect("enabled")
            .devices
            .as_mut()
            .expect("internal tanks");
        *d.fuel.entry(fuel).or_default() += n * multiplier;
        self.reset_aim();
        self.advance_time(self.elapsed_cost(MOVES_PER_TURN))?;
        Ok(n)
    }
    fn generator_fuel<'a>(&self, b: &'a Bionic) -> Option<&'a str> {
        let tank = self.implant_fuel()?;
        b.fuel_options
            .iter()
            .find(|id| match id.as_str() {
                "metabolism" => self
                    .needs()
                    .is_some_and(|n| n.stored_kcal > n.healthy_kcal * 4 / 5),
                "sunlight" | "muscle" => true,
                "wind" => self.in_wave(gates::BIONIC_WIND_GENERATORS),
                "c_atomic_battery_power" => b.passive_fuel_efficiency == 0.,
                _ => tank.contains_key(*id),
            })
            .map(String::as_str)
    }
    pub(super) fn generator_ready(&self, b: &Bionic) -> bool {
        if cable(b) {
            self.grid_charge_available() > 0
        } else {
            self.generator_fuel(b).is_some()
        }
    }
    fn solar_factor(&self, second: u64) -> f64 {
        if self.sheltered(self.player) || self.elevation() < 0 {
            return 0.;
        }
        let Some(s) = &self.senses else {
            return 0.;
        };
        let sky = s.calendar.at(second * u64::from(MOVES_PER_TURN));
        if !sky.is_day {
            return 0.;
        }
        let light = sky.light + self.weather().map_or(0., |w| f32::from(w.light_modifier));
        f64::from(light.max(0.)) / 100.
    }
    fn wind_factor(&self) -> f64 {
        if self.sheltered(self.player) || self.elevation() < 0 {
            return 0.;
        }
        let wind_kmh = self.weather().map_or(0, |w| w.wind_kmh);
        if wind_kmh == 0 {
            return 0.;
        }
        let mut wind = f64::from(wind_kmh) * (1. / 3.6);
        let z = self.elevation();
        if z > 0 {
            wind += f64::from(z) * wind.min(8. * (1. / 3.6));
        }
        wind
    }
    pub(super) fn advance_wind_generators_without_devices(&mut self, turns: u64) {
        let factor = self.wind_factor();
        if factor <= 0. {
            return;
        }
        let data = self.map.catalog();
        let Some(def) = data.item_definition("wind") else {
            return;
        };
        let wave = self.wave();
        let gain_per_turn: u64 = self
            .installed_bionics()
            .filter(|(b, _)| {
                self.bionic_active(&b.id)
                    && b.fuel_options.contains("wind")
                    && data.generic_generator(b, wave)
            })
            .map(|(b, _)| (f64::from(def.fuel_j) * b.fuel_efficiency * factor).round() as u64)
            .sum();
        if gain_per_turn > 0 {
            self.add_bionic_power_j(gain_per_turn.saturating_mul(turns));
        }
    }
    fn generate(&mut self, b: &Bionic, second: u64, movement: bool) {
        let active = self.bionic_active(&b.id);
        if !movement {
            let state = self.bionics.as_mut().expect("enabled");
            let devices = state.devices.as_mut().expect("enabled");
            if devices.startup.remove(&b.id) {
                return;
            }
            if !active
                && devices
                    .auto_start
                    .get(&b.id)
                    .is_some_and(|&n| state.power * 100 <= state.capacity * u64::from(n))
                && state.power >= u64::from(b.activation_j)
                && self.generator_ready(b)
            {
                let state = self.bionics.as_mut().expect("enabled");
                state.power -= u64::from(b.activation_j);
                state.active.insert(b.id.clone());
                return;
            }
            // A ratchet may start on a stationary turn, but only a step
            // generates power. The cable draws from the ordinary grid charger.
            if b.id == "bio_torsionratchet" {
                return;
            }
            if cable(b) {
                if active {
                    let mut draw = self.grid_charge_available().min(b.remote_j / 1000);
                    if self.bionic_fuel_saving(&b.id) == Some(true) {
                        let room = (self.bionic_capacity_j() - self.bionic_power_j()) / 1000;
                        draw = u64::from(draw).min(room) as u32;
                    }
                    if draw == 0 {
                        self.bionics.as_mut().expect("enabled").active.remove(&b.id);
                    } else {
                        self.draw_grid_charge(draw);
                        self.add_bionic_power_j(u64::from(draw) * 1000);
                    }
                }
                return;
            }
        }
        let fuel = if active {
            let Some(id) = self.generator_fuel(b) else {
                self.bionics.as_mut().expect("enabled").active.remove(&b.id);
                return;
            };
            id
        } else if movement {
            "muscle"
        } else if b.passive_fuel_efficiency > 0.
            && b.fuel_options.contains("c_atomic_battery_power")
        {
            "c_atomic_battery_power"
        } else {
            return;
        };
        let Some(def) = self.map.catalog().item_definition(fuel) else {
            return;
        };
        let eff = if active {
            b.fuel_efficiency
        } else {
            b.passive_fuel_efficiency
        };
        let energy = if fuel == "metabolism" {
            (def.fuel_j / 1000).saturating_mul(4184)
        } else {
            def.fuel_j
        };
        let factor = if fuel == "sunlight" {
            self.solar_factor(second)
        } else if fuel == "wind" {
            self.wind_factor()
        } else {
            1.
        };
        let amount = (f64::from(energy) * eff * factor).round() as u64;
        if amount == 0 {
            return;
        }
        let state = self.bionics.as_mut().expect("enabled");
        let room = state.capacity - state.power;
        if !movement
            && amount > room
            && !state
                .devices
                .as_ref()
                .expect("enabled")
                .waste_fuel
                .contains(&b.id)
        {
            state.active.remove(&b.id);
            return;
        }
        if fuel == "metabolism" {
            let n = self.needs.as_mut().expect("checked calories");
            let kcal = (def.fuel_j / 1000) as i32;
            if n.stored_kcal - kcal < n.healthy_kcal * 4 / 5 {
                state.active.remove(&b.id);
                return;
            }
            n.charge_needs(kcal, 0, 0);
        } else if !def.flags.contains("PERPETUAL") {
            let d = state.devices.as_mut().expect("enabled");
            let Some(stored) = d.fuel.get_mut(fuel) else {
                return;
            };
            *stored -= 1;
            if *stored == 0 {
                d.fuel.remove(fuel);
            }
            if b.exothermic_power_gen {
                let excess = u64::from(energy).saturating_sub(amount);
                d.heat = d
                    .heat
                    .saturating_add((excess / 1000).min(1000) as u16)
                    .min(1000);
            }
        }
        state.power += amount.min(room);
    }
    /// BN applies the dose after the ordinary generator and switch upkeep.
    /// Even a partial final charge supplies the full boost. On the next
    /// second an empty tank shuts the override off.
    fn reactor_turn(&mut self, second: u64) {
        if self.bionic_active("bio_reactor") {
            self.expose_to_radiation(1);
        }
        let state = self.bionics.as_mut().expect("installed");
        if !state.active.contains(OVERRIDE) {
            return;
        }
        let fuel = &mut state.devices.as_mut().expect("generator").fuel;
        let Some(stock) = fuel.get_mut("plut_cell") else {
            state.active.remove(OVERRIDE);
            self.show_sign(super::SignKind::PoweredDown, second);
            return;
        };
        *stock = stock.saturating_sub(50);
        if *stock == 0 {
            fuel.remove("plut_cell");
        }
        self.add_bionic_power_j(40_000);
        self.expose_to_radiation(2);
    }

    /// Resolve the independent devices on every crossed second. The ratchet
    /// uses successful steps, including steps costing less than one second.
    pub(super) fn advance_devices(&mut self, result: Outcome, turns: u64) {
        let data = self.map.catalog();
        if result == Outcome::Moved
            && self.boarded_vehicle().is_none()
            && self.has_bionic("bio_torsionratchet")
        {
            self.generate(
                data.bionic("bio_torsionratchet").expect("installed"),
                0,
                true,
            );
        }
        if turns == 0 {
            return;
        }
        let wave = self.wave();
        let generators: Vec<_> = self
            .installed_bionics()
            .map(|(b, _)| b)
            .filter(|b| {
                fueled_in(data, b, wave)
                    && (self.bionic_auto_start(&b.id).is_some()
                        || b.id != "bio_torsionratchet"
                            && (self.bionic_active(&b.id) || b.passive_fuel_efficiency > 0.))
            })
            .collect();
        let faulty =
            ["bio_dis_acid", "bio_noise", "bio_leaky", "bio_sleepy"].map(|id| self.has_bionic(id));
        // Only new characters can have the safety switch. Earlier saves
        // retain their original, radiation-free generator rules.
        let reactor = self.has_bionic(OVERRIDE);
        if generators.is_empty()
            && !reactor
            && !faulty.contains(&true)
            && self.implant_heat() == 0
            && ![
                super::stimulants::DOPAMINE,
                "bio_nanobots",
                "bio_gas_remover",
                "bio_painkiller",
                "bio_evap",
            ]
            .iter()
            .any(|id| self.bionic_active(id))
        {
            let s = self.bionics.as_mut().expect("enabled");
            if s.installed.contains_key("bio_drain") {
                s.advance_drain(data, turns);
            } else {
                s.advance(data, turns);
            }
            return;
        }
        let end = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        for second in (end - turns + 1)..=end {
            for b in &generators {
                self.generate(b, second, false);
            }
            let s = self.bionics.as_mut().expect("enabled");
            if s.installed.contains_key("bio_drain") {
                s.advance_drain(data, 1)
            } else {
                s.advance(data, 1)
            }
            let d = s.devices.as_mut().expect("enabled");
            if second % 10 == 0 {
                d.heat = d.heat.saturating_sub(1);
            }
            if reactor {
                self.reactor_turn(second);
            }
            if faulty.contains(&true) {
                self.implant_faults(faulty, second);
                if self.hp == 0 {
                    break;
                }
            }
            if self.bionic_active("bio_gas_remover") {
                self.clear_implant_gases();
            }
            if self.dopamine_active() {
                self.stimulate_dopamine();
            }
            if self.bionic_active("bio_painkiller")
                && self.injuries().is_some_and(|h| h.pain() > 0)
                && self.implant_trigger("bio_painkiller")
            {
                self.spell_pain(1);
            }
            if second % 30 == 0 && self.bionic_active("bio_nanobots") {
                self.repair_tissue(second % 120 == 0);
            }
            if second % 300 == 0 && self.bionic_active("bio_evap") {
                let water = self
                    .weather()
                    .map_or(0, |w| (i32::from(w.humidity) * 3 + 50) / 100);
                if let Some(n) = &mut self.needs {
                    n.thirst = (n.thirst - water).max(-100);
                    if water == 0 || n.thirst <= 0 {
                        self.bionics
                            .as_mut()
                            .expect("enabled")
                            .active
                            .remove("bio_evap");
                    }
                }
            }
        }
    }
    /// One independent roll per installed fault and elapsed second, using
    /// the existing malfunction stream rather than the combat or surgery dice.
    fn implant_faults(&mut self, enabled: [bool; 4], second: u64) {
        let rolls = &mut self
            .bionics
            .as_mut()
            .expect("enabled")
            .surgery
            .as_mut()
            .expect("surgical")
            .discharge;
        let [acid, noise, leak, sleepy] =
            std::array::from_fn(|i| enabled[i] && rolls.below([9000, 3000, 360, 3000][i]) == 0);
        if acid {
            for part in crate::BodyPart::MAIN {
                self.receive_unshielded(part, 1, crate::InjuryKind::Bash);
            }
        }
        if noise {
            self.noise(self.player, 90, second * u64::from(MOVES_PER_TURN));
        }
        if let Some(n) = &mut self.needs {
            if leak {
                n.health = (n.health - 1).max(-200);
            }
            if sleepy && !n.sleeping && !n.live.trying {
                n.fatigue = n.fatigue.saturating_add(1);
            }
        }
    }
    pub(in crate::world) fn implant_trigger(&mut self, id: &str) -> bool {
        let Some(b) = self.map.catalog().bionic(id) else {
            return false;
        };
        let Some(s) = &mut self.bionics else {
            return false;
        };
        if !s.active.contains(id) {
            return false;
        }
        if let Some(n) = s.power.checked_sub(u64::from(b.trigger_j)) {
            s.power = n;
            true
        } else {
            s.active.remove(id);
            false
        }
    }
    pub(in crate::world) fn implant_immunity(&self, kind: crate::DamageType) -> bool {
        match kind {
            crate::DamageType::Heat => self.bionic_active("bio_heatsink"),
            crate::DamageType::Electric => self.bionic_active("bio_faraday"),
            _ => false,
        }
    }
}

#[cfg(test)]
mod reactor_tests;

#[cfg(test)]
mod wind_tests {
    use super::*;
    use crate::{MapSpec, Point, Survivor, Wave};
    use serde_json::json;

    /// Generic `BIONIC_POWER_SOURCE` generators using perpetual `"wind"` fuel
    /// (such as Aftershock's `afs_bio_wind_turbine`) are installable via `0I`,
    /// toggleable, generate outdoor power from `weather().wind_kmh`, and
    /// produce 0 J indoors (`#729`).
    #[test]
    fn wind_turbine_bionic_generates_outdoor_wind_power_only() -> Result<()> {
        let records = json!([
            {"type":"terrain","id":"t_grass","name":"grass","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_flat_roof","name":"roof","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"roof":"t_flat_roof","flags":["TRANSPARENT","INDOORS"]},
            {"type":"GENERIC","id":"wind","name":{"str_sp":"wind"},"flags":["PSEUDO","PERPETUAL"],"fuel":{"energy":1}},
            {"type":"bionic","id":"bio_power_storage","name":"Power Storage","capacity":"100 kJ"},
            {"type":"bionic","id":"afs_bio_wind_turbine","name":"Wind Turbines","occupied_bodyparts":[["torso",10]],"fuel_options":["wind"],"fuel_efficiency":0.56,"time":1,"flags":["BIONIC_POWER_SOURCE","BIONIC_TOGGLED"]},
            {"type":"BIONIC_ITEM","id":"afs_bio_wind_turbine","name":"Wind Turbines CBM","weight":"100 g","volume":"100 ml","difficulty":4}
        ]);
        let mut data = Catalog::from_json(&records.to_string())?;
        data.enable_implant_rules();

        let make = |fill: &str| -> Result<World<'_>> {
            let map: MapSpec = serde_json::from_value(json!({
                "rows": ["...", "...", "..."], "fill_ter": fill,
            }))?;
            let mut w = World::new(map.build(&data)?, Point { x: 1, y: 1 })?;
            w.enable_wave(Wave::CURRENT)?;
            w.set_survivor(Survivor::new(&data))?;
            w.enable_injuries()?;
            w.enable_environment(crate::Calendar::new(0, 12, 14)?, 42)?;
            w.enable_surgery(&["bio_power_storage", "afs_bio_wind_turbine"], 0, 10)?;
            Ok(w)
        };

        let mut outdoor = make("t_grass")?;
        let cbm = outdoor.give_starting_item(data.item_kind("afs_bio_wind_turbine").unwrap())?;
        assert!(outdoor.implant_item(cbm).is_some());
        outdoor.set_bionic("afs_bio_wind_turbine", true)?;
        assert!(outdoor.bionic_active("afs_bio_wind_turbine"));
        assert!(outdoor.weather().is_some_and(|w| w.wind_kmh > 0));
        outdoor.advance_time(5 * MOVES_PER_TURN)?;
        assert!(
            outdoor.bionic_power_j() > 0,
            "expected outdoor wind turbine to generate power"
        );

        let mut indoor = make("t_floor")?;
        indoor.set_bionic("afs_bio_wind_turbine", true)?;
        indoor.advance_time(5 * MOVES_PER_TURN)?;
        assert_eq!(indoor.bionic_power_j(), 0);
        Ok(())
    }
}
