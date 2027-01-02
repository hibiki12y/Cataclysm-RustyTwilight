//! One implanted energy reserve in joules. A physical battery charge is
//! one kilojoule. Ongoing drains use the same whole seconds as stamina.

mod defense;
pub use defense::ShieldNote;
mod fuel;
mod generators;
pub(super) use generators::fueled;
use generators::Devices;
mod monitor;
mod neurology;
mod senses;
mod shotgun;
mod stimulants;
mod surgery;
mod survival;
mod timers;
pub(in crate::world) use survival::{marked_volume, recycled, whole_water, FILTERED};
pub use survival::{ImplantSign, SignKind};
mod travel;
mod uses;
pub use uses::BionicAim;
mod weapons;
use super::core_scripts::minirose;
use super::{gates, rules::Wave, Outcome, World, MOVES_PER_TURN};
use crate::catalog::Kind;
use crate::{Bionic, BodyPart, Catalog, DamageType, DamageUnit};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use surgery::Operations;
pub use surgery::{SurgeryPreview, SurgeryReport};

/// Every character follows BN's slot option. Before `SM_CBM_SLOTS` only a new
/// character and an import with more implants than slots had no limit.
#[derive(Clone, Copy, Eq, PartialEq)]
struct ModuleRules {
    surgical: bool,
    scenario_start: bool,
    unlimited_slots: bool,
}

impl ModuleRules {
    fn starting(data: &Catalog) -> Self {
        Self {
            surgical: data.implant_rules(),
            scenario_start: data.implant_rules(),
            unlimited_slots: data.implant_rules() && !data.counts_bionic_slots(),
        }
    }

    /// Keep the new character devices outside the released implant tables.
    /// Those tables are part of the fingerprint of existing saves.
    fn scenario_switch(self, b: &Bionic) -> bool {
        neurology::scenario_switch(b, self.scenario_start)
            || self.scenario_start
                && b.flags.contains("BIONIC_TOGGLED")
                && match b.id.as_str() {
                    "bio_alarm" | "bio_electrosense" | "bio_reactoroverride" => b.time == 1,
                    "bio_remote" => b.time == 24,
                    "bio_shock" => b.trigger_j > 0,
                    shotgun::ID => b.flags.contains("BIONIC_WEAPON") && b.fake_item.is_some(),
                    stimulants::DOPAMINE => b.time > 1,
                    _ => false,
                }
    }

    fn weapon(self, b: &Bionic) -> bool {
        b.implant_weapon() || b.id == shotgun::ID && self.scenario_switch(b)
    }

    fn scenario_module(self, b: &Bionic) -> bool {
        self.scenario_switch(b)
            || self.scenario_start
                && matches!(
                    b.id.as_str(),
                    "bio_blood_anal"
                        | "bio_carbon"
                        | "bio_electrosense_voltmeter"
                        | stimulants::PUMP
                )
    }

    /// Switching a starting device on does not reserve its trigger cost.
    /// Alarms, memory protection and shocks bill each event separately.
    fn activation_required(self, b: &Bionic) -> u64 {
        u64::from(if self.scenario_switch(b) {
            b.activation_j
        } else {
            b.activation_j.max(b.trigger_j)
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Bionics {
    rules: u64,
    // Passive profession implants cannot be added by editing a checkpoint.
    #[serde(skip)]
    social: BTreeSet<String>,
    // Implants that came from a BN world without their prerequisite. BN
    // asks for it at the operation only, not when it loads a character.
    #[serde(skip)]
    unmet: BTreeSet<String>,
    // This capability comes exclusively from the approved initial world.
    #[cfg(feature = "lua")]
    #[serde(skip)]
    callback_kit: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    surgery: Option<Operations>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    devices: Option<Devices>,
    installed: BTreeMap<String, u16>,
    active: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    hidden: BTreeSet<String>,
    power: u64,
    #[serde(skip)]
    capacity: u64,
    #[serde(skip)]
    slots: BTreeMap<String, u16>,
    /// The rules of the game, to know which devices it supports.
    #[serde(skip)]
    wave: Option<Wave>,
    /// The data that only the survival implants read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    support: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sign: Option<ImplantSign>,
    /// The blood filter has run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    filtered: bool,
    /// Optional `bio_ads` / `bio_time_freeze` combat implant state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    defense: Option<defense::DefenseState>,
    #[serde(default, skip_serializing_if = "shotgun::Shotgun::empty")]
    shotgun: shotgun::Shotgun,
}

impl Catalog {
    /// Check the same hardware, prerequisites and body slots as a new game.
    /// Previewing a character must not install anything or advance the clock.
    pub(crate) fn accepts_starting_implants(&self, ids: &[String]) -> bool {
        let mut installed = BTreeMap::new();
        for id in ids {
            *installed.entry(id.clone()).or_insert(0u16) += 1;
        }
        Bionics::check_modules(
            self,
            &installed,
            &BTreeSet::new(),
            0,
            ModuleRules::starting(self),
            Some(Wave::CURRENT),
            Bionic::passive_dialogue,
        )
        .is_ok()
            && installed
                .keys()
                .all(|id| self.bionic_grounded(id, &installed))
    }
}

impl Catalog {
    /// BN `CBM_SLOTS_ENABLED`, which is off by default.
    pub(super) fn counts_bionic_slots(&self) -> bool {
        self.options().bool("CBM_SLOTS_ENABLED") == Some(true)
    }

    /// Whether a body part holds more implants than it has slots.
    fn bionics_crowded(&self, installed: &BTreeMap<String, u16>) -> bool {
        let mut used = BTreeMap::<&str, u32>::new();
        for (id, &n) in installed {
            for (part, count) in self.bionic(id).iter().flat_map(|b| &b.occupied_bodyparts) {
                *used.entry(part).or_default() += u32::from(*count) * u32::from(n);
            }
        }
        used.iter()
            .any(|(part, &n)| n > u32::from(self.bionic_slots(part)))
    }

    /// Whether the prerequisites of the implant `id` are installed too.
    fn bionic_grounded(&self, id: &str, installed: &BTreeMap<String, u16>) -> bool {
        self.bionic(id).is_some_and(|b| {
            b.required_bionics
                .iter()
                .all(|required| installed.contains_key(required))
        })
    }
}

impl Bionics {
    pub(super) fn installed_ids(&self) -> impl Iterator<Item = &str> {
        self.installed.keys().map(String::as_str)
    }

    #[cfg(test)]
    pub(super) fn insert_installed_for_test(&mut self, id: &str) {
        self.installed.insert(id.to_owned(), 1);
    }

    #[cfg(test)]
    pub(super) fn remove_installed_for_test(&mut self, id: &str) {
        self.installed.remove(id);
    }
    fn module_rules(&self) -> ModuleRules {
        ModuleRules {
            surgical: self.surgery.is_some(),
            scenario_start: self.surgery.as_ref().is_some_and(|ops| ops.scenario_start),
            unlimited_slots: self.surgery.as_ref().is_some_and(|ops| ops.unlimited_slots),
        }
    }

    pub(super) fn filtered(&self) -> bool {
        self.filtered
    }

    /// The record of a body without implants, in the same game.
    pub(in crate::world) fn for_body(&self, data: &Catalog) -> Result<Self> {
        let mut next = self.clone();
        next.installed.clear();
        next.active.clear();
        next.hidden.clear();
        next.power = 0;
        next.filtered = false;
        next.sign = None;
        next.defense = None;
        next.shotgun = Default::default();
        if let Some(devices) = &mut next.devices {
            *devices = Default::default();
        }
        if let Some(surgery) = &mut next.surgery {
            surgery.reset_for_body();
        }
        next.validate(data)?;
        Ok(next)
    }

    /// Start a clean surgery history segment on top of `self.installed` when
    /// resuming control of an already-exchanged body.
    pub(in crate::world) fn reset_history_for_body(&mut self) {
        if let Some(surgery) = &mut self.surgery {
            surgery.clear_history();
        }
    }

    /// Validate a body's stored bionics record in direct-control snapshots
    /// against the campaign's initial bionic rules.
    pub(in crate::world) fn validate_control_body(
        &self,
        data: &Catalog,
        game: &Self,
        check_start: bool,
    ) -> Result<()> {
        ensure!(
            self.rules == game.rules
                && self.support == game.support
                && self.devices.is_some() == game.devices.is_some()
                && self.module_rules() == game.module_rules(),
            "changed implant rules in control state"
        );
        let mut copy = self.clone();
        copy.refresh(data, game)?;
        if let Some(devices) = &copy.devices {
            devices.validate(data, &copy)?;
            if check_start {
                ensure!(
                    game.devices
                        .as_ref()
                        .is_some_and(|start| devices.same_reserves(
                            start,
                            data,
                            game.module_rules()
                        )),
                    "unearned implant fuel in control state"
                );
            }
        }
        if check_start {
            ensure!(
                copy.installed == game.installed
                    && copy.power <= game.power
                    && copy.shotgun.same_loads(&game.shotgun),
                "unearned implant or energy in control state"
            );
        }
        Ok(())
    }

    /// Restore what a save leaves out, from the record of the running game.
    pub(in crate::world) fn refresh(&mut self, data: &Catalog, game: &Self) -> Result<()> {
        self.social.clone_from(&game.social);
        self.unmet.clone_from(&game.unmet);
        #[cfg(feature = "lua")]
        {
            self.callback_kit = game.callback_kit;
        }
        self.wave = game.wave;
        self.validate(data)
    }

    fn validate(&mut self, data: &Catalog) -> Result<()> {
        ensure!(
            self.hidden.iter().all(|id| self.installed.contains_key(id)),
            "hidden sprite of missing implant"
        );
        if let Some(def) = self.defense {
            def.validate(self.wave)?;
        }
        self.shotgun.validate(data, self)?;
        (self.capacity, self.slots) = Self::check_modules(
            data,
            &self.installed,
            &self.active,
            self.power,
            self.module_rules(),
            self.wave,
            |b| self.test_module(b) || self.social.contains(&b.id),
        )?;
        for id in self.installed.keys() {
            ensure!(
                self.unmet.contains(id) || data.bionic_grounded(id, &self.installed),
                "missing prerequisite for {id}"
            );
        }
        Ok(())
    }

    pub(super) fn check_import(
        data: &Catalog,
        installed: &BTreeMap<String, u16>,
        active: &BTreeSet<String>,
        power: u64,
        wave: Option<Wave>,
    ) -> Result<u64> {
        let rules = ModuleRules {
            surgical: true,
            scenario_start: false,
            // Only an operation asks for free slots, see `crowded`.
            unlimited_slots: true,
        };
        Ok(Self::check_modules(data, installed, active, power, rules, wave, |_| false)?.0)
    }

    fn check_modules(
        data: &Catalog,
        installed: &BTreeMap<String, u16>,
        active: &BTreeSet<String>,
        power: u64,
        rules: ModuleRules,
        wave: Option<Wave>,
        test_module: impl Fn(&Bionic) -> bool,
    ) -> Result<(u64, BTreeMap<String, u16>)> {
        let mut slots = BTreeMap::<String, u16>::new();
        let mut capacity = 0u64;
        for (id, &n) in installed {
            let b = data.bionic(id).context("unknown bionic")?;
            if id == shotgun::ID {
                ensure!(
                    rules.scenario_switch(b) && shotgun::definition(data, b).is_some(),
                    "unsupported shotgun arm"
                );
            }
            ensure!(
                (test_module(b)
                    || rules.scenario_module(b)
                    || senses::supported_in_wave(&b.id, wave)
                    || (id == "bio_eye_optic"
                        && wave.is_some_and(|w| w.reaches(gates::SM_SENSES)))
                    || (id == "bio_lockpick" && wave.is_some_and(|w| w.reaches(gates::W_LOCKS)))
                    || (id == "bio_sunglasses"
                        && !b.flash.is_empty()
                        && wave.is_some_and(|w| w.reaches(gates::COMBAT_FLASH_AND_GAS)))
                    || (id == "bio_ups"
                        && wave.is_some_and(|w| w.reaches(crate::world::gates::ITEMS_UPS)))
                    || weapons::supported_in_wave(&b.id, wave)
                    || minirose::in_rules(&b.id, wave)
                    || defense::supported_in_wave(&b.id, wave)
                    || interface_in_wave(&b.id, wave)
                    || ((b.drone_cam || b.drone_cam_active)
                        && wave.is_some_and(|w| w.reaches(gates::ROBOT_SOCIAL)))
                    || (id == "bio_fingerhack"
                        && wave.is_some_and(|w| w.reaches(crate::world::gates::W_HACKING)))
                    || (!data.bionic_passives(&b.id).is_empty()
                        && wave.is_some_and(|w| w.reaches(gates::BIONIC_ENCHANTMENTS)))
                    || if rules.surgical {
                        // The parasite and fungal rules add capabilities
                        // without changing the old surgical catalog hash.
                        data.bionic_support(b, wave) || b.food_parasite_immune || b.taste_blocker()
                    } else {
                        b.supported()
                            || (b.fuel_options.contains("wind") && data.generic_generator(b, wave))
                    })
                    && n != 0
                    && (n == 1 || b.flags.contains("MULTIINSTALL")),
                "unsupported bionic or duplicate installation: {id}"
            );
            capacity = capacity
                .checked_add(u64::from(b.capacity_j) * u64::from(n))
                .context("capacity overflow")?;
            for (part, count) in &b.occupied_bodyparts {
                let used = slots.entry(part.clone()).or_default();
                *used = count
                    .checked_mul(n)
                    .and_then(|t| used.checked_add(t))
                    .context("bionic slot overflow")?;
                ensure!(
                    rules.unlimited_slots || *used <= data.bionic_slots(part),
                    "not enough bionic slots in {part}"
                );
            }
        }
        ensure!(power <= capacity, "energy exceeds installed storage");
        ensure!(
            active
                .iter()
                .filter_map(|id| data.bionic(id))
                .filter(|b| rules.weapon(b) || shotgun::is_gun_implant(data, b, rules, wave))
                .count()
                <= 1,
            "multiple extended implant weapons"
        );
        ensure!(
            active.iter().all(|id| installed.contains_key(id)
                && data.bionic(id).is_some_and(|b| (test_module(b)
                    && b.flags.contains("BIONIC_TOGGLED"))
                    || rules.scenario_switch(b)
                    || shotgun::is_gun_implant(data, b, rules, wave)
                    || senses::switch_in_wave(&b.id, wave)
                    || (id == "bio_ups"
                        && wave.is_some_and(|w| w.reaches(crate::world::gates::ITEMS_UPS)))
                    || weapons::switch_in_wave(&b.id, wave)
                    || minirose::in_rules(&b.id, wave)
                    || defense::switch_in_wave(&b.id, wave)
                    || interface_in_wave(&b.id, wave)
                    || (b.drone_cam_active
                        && b.flags.contains("BIONIC_TOGGLED")
                        && wave.is_some_and(|w| w.reaches(gates::ROBOT_SOCIAL)))
                    || if rules.surgical {
                        data.surgical_switch(b)
                            || data.implant_rules() && generators::cable(b)
                            || data.generic_generator(b, wave)
                            || b.taste_blocker()
                            || data.added_bionic(b, wave) == Some(Kind::Switch)
                    } else {
                        b.switchable()
                            || (b.fuel_options.contains("wind") && data.generic_generator(b, wave))
                    })),
            "invalid active bionic"
        );
        Ok((capacity, slots))
    }

    fn test_module(&self, b: &Bionic) -> bool {
        #[cfg(feature = "lua")]
        if self.callback_kit && matches!(b.id.as_str(), "bio_perpetual_test" | "bio_taste_blocker")
        {
            return b.flags.contains("BIONIC_TOGGLED");
        }
        let _ = b;
        false
    }
    fn switchable(&self, b: &Bionic) -> bool {
        if self.test_module(b) || self.module_rules().scenario_switch(b) {
            return true;
        }
        if self.surgery.is_some() {
            b.surgical_switch()
                || b.taste_blocker()
                || self.devices.is_some() && (b.advanced_switch() || generators::cable(b))
                || self.devices.is_some() && crate::catalog::added_kind(&b.id) == Some(Kind::Switch)
        } else {
            b.switchable()
        }
    }
    fn drain(&self, data: &Catalog) -> u64 {
        self.active
            .iter()
            .filter(|id| *id != defense::SHIELD)
            .map(|id| u64::from(data.bionic(id).expect("known").upkeep_j))
            .sum()
    }
    /// Pay large idle intervals in batches. On a shortfall resolve devices
    /// in stable id order, then bulk-pay the ones that remain.
    fn advance(&mut self, data: &Catalog, seconds: u64) {
        self.charge_shield(seconds);
        let mut seconds = self.pay_timed(data, seconds);
        if seconds > 0 && self.pay_first_second(data) {
            seconds -= 1;
        }
        while seconds > 0 {
            let drain = self.drain(data);
            if drain == 0 {
                break;
            }
            let full = seconds.min(self.power / drain);
            self.power -= full * drain;
            seconds -= full;
            if seconds == 0 {
                break;
            }
            self.pay_second(data, &[]);
            seconds -= 1;
        }
    }
    /// Pay one second in id order and switch off what cannot pay.
    fn pay_second(&mut self, data: &Catalog, free: &[String]) {
        self.active.retain(|id| {
            let cost = u64::from(data.bionic(id).expect("known").upkeep_j);
            if free.contains(id) || id == defense::SHIELD {
                return true;
            }
            if cost > self.power {
                return false;
            }
            self.power -= cost;
            true
        });
    }
}

impl<'a> World<'a> {
    pub fn enable_bionics(&mut self, installed: &[&str], power_j: u64) -> Result<()> {
        self.init_bionics(installed, power_j, None, false)
    }
    /// Opt into the physical operating station and its independent save rules.
    pub fn enable_surgery(
        &mut self,
        installed: &[&str],
        power_j: u64,
        intelligence: u8,
    ) -> Result<()> {
        self.init_bionics(
            installed,
            power_j,
            Some(Operations::new(self, intelligence)?),
            false,
        )
    }
    /// [`World::enable_surgery`] for the implants of a BN character, which BN
    /// loads without asking for their prerequisites.
    pub(super) fn enable_imported_surgery(
        &mut self,
        installed: &[&str],
        power_j: u64,
        intelligence: u8,
    ) -> Result<()> {
        self.init_bionics(
            installed,
            power_j,
            Some(Operations::new(self, intelligence)?),
            true,
        )
    }
    fn init_bionics(
        &mut self,
        installed: &[&str],
        power_j: u64,
        surgery: Option<Operations>,
        imported: bool,
    ) -> Result<()> {
        ensure!(
            self.bionics.is_none()
                && self.survivor.is_some()
                && self.hp > 0
                && self.elapsed_moves == 0,
            "bionics require a new survivor"
        );
        let mut state = Bionics {
            rules: self.map.catalog().bionic_hash()?,
            social: installed
                .iter()
                .filter_map(|id| self.map.catalog().bionic(id))
                .filter(|b| b.passive_dialogue())
                .map(|b| b.id.clone())
                .collect(),
            unmet: BTreeSet::new(),
            #[cfg(feature = "lua")]
            callback_kit: false,
            devices: (surgery.is_some() && self.map.catalog().implant_rules())
                .then(Devices::default),
            surgery,
            wave: self.wave(),
            support: None,
            sign: None,
            filtered: false,
            defense: None,
            shotgun: Default::default(),
            installed: BTreeMap::new(),
            active: BTreeSet::new(),
            hidden: BTreeSet::new(),
            power: power_j,
            capacity: 0,
            slots: BTreeMap::new(),
        };
        for &id in installed {
            let data = self.map.catalog();
            if let Some(b) = data.bionic(id).filter(|b| b.food_parasite_immune) {
                ensure!(
                    self.parasites_enabled() || data.surgical_bionic(b),
                    "unsupported digestive implant"
                );
            }
            let count = state.installed.entry(id.into()).or_default();
            *count = count.checked_add(1).context("too many implants")?;
        }
        if imported {
            let data = self.map.catalog();
            state.unmet = state.installed.keys().cloned().collect();
            state
                .unmet
                .retain(|id| !data.bionic_grounded(id, &state.installed));
            let crowded = data.bionics_crowded(&state.installed);
            if let Some(ops) = state.surgery.as_mut() {
                ops.unlimited_slots = crowded;
            }
        }
        if self.in_wave(gates::SM_CBM_SLOTS) && !self.map.catalog().counts_bionic_slots() {
            if let Some(ops) = state.surgery.as_mut() {
                ops.unlimited_slots = true;
            }
        }
        if state.devices.is_some() && self.in_wave(gates::SM_BIONIC_SURVIVAL) {
            state.support = Some(self.map.catalog().support_hash()?);
        }
        state.validate(self.map.catalog())?;
        self.bionics = Some(state);
        Ok(())
    }
    /// Reactivating via a player command would charge the startup cost twice.
    pub(super) fn activate_imported_bionics(&mut self, active: &BTreeSet<String>) -> Result<()> {
        ensure!(
            self.weapon_instance().is_none()
                || !active
                    .iter()
                    .filter_map(|id| self.map.catalog().bionic(id))
                    .any(|b| b.implant_weapon()),
            "conflicting imported weapons"
        );
        let state = self.bionics.as_mut().context("missing BN implants")?;
        state.active.clone_from(active);
        state.validate(self.map.catalog())?;
        self.invalidate_visibility();
        self.observe();
        Ok(())
    }
    pub fn bionics_enabled(&self) -> bool {
        self.bionics.is_some()
    }
    pub fn bionic_power_j(&self) -> u64 {
        self.bionics.as_ref().map_or(0, |s| s.power)
    }
    /// Drain up to `joules` of bionic power.
    pub(in crate::world) fn drain_bionic_power_j(&mut self, joules: u64) {
        if let Some(b) = &mut self.bionics {
            b.power = b.power.saturating_sub(joules);
        }
    }
    /// Drain up to `max_kj` kilojoules of bionic power (in whole kJ), returning
    /// the kilojoules drained.
    pub(in crate::world) fn drain_bionic_power_kj(&mut self, max_kj: u64) -> u64 {
        let Some(b) = &mut self.bionics else {
            return 0;
        };
        let bio_kj = (b.power / 1000).min(max_kj);
        b.power -= bio_kj * 1000;
        bio_kj
    }
    /// Add up to `gain_j` joules of bionic power, capped at capacity, returning
    /// the joules actually stored.
    pub(in crate::world) fn add_bionic_power_j(&mut self, gain_j: u64) -> u64 {
        let Some(b) = &mut self.bionics else {
            return 0;
        };
        let room = b.capacity.saturating_sub(b.power);
        let added = gain_j.min(room);
        b.power += added;
        added
    }
    #[cfg(feature = "lua")]
    pub(super) fn apply_lua_charge(&mut self, power: u64) {
        if let Some(b) = &mut self.bionics {
            debug_assert!(power <= b.capacity);
            b.power = power;
        }
    }
    pub fn bionic_capacity_j(&self) -> u64 {
        self.bionics.as_ref().map_or(0, |s| s.capacity)
    }
    /// Whether an implant must fit the per-part slot limit in this game.
    pub fn bionic_slots_limited(&self) -> bool {
        !self.operations().is_some_and(|ops| ops.unlimited_slots)
    }
    pub fn bionic_slots_used(&self, part: &str) -> u16 {
        self.bionics
            .as_ref()
            .and_then(|s| s.slots.get(part))
            .copied()
            .unwrap_or(0)
    }
    pub fn installed_bionics(&self) -> impl Iterator<Item = (&'a Bionic, u16)> + '_ {
        let data = self.map.catalog();
        self.bionics
            .iter()
            .flat_map(|s| s.installed.iter())
            .map(|(id, &n)| (data.bionic(id).expect("known"), n))
    }
    pub fn has_bionic(&self, id: &str) -> bool {
        self.bionics
            .as_ref()
            .is_some_and(|s| s.installed.contains_key(id))
    }
    pub fn bionic_active(&self, id: &str) -> bool {
        self.bionics.as_ref().is_some_and(|s| s.active.contains(id))
    }
    /// H changes only the survivor's overlay, including for a passive CBM.
    pub fn bionic_sprite_visible(&self, id: &str) -> bool {
        self.bionics
            .as_ref()
            .is_some_and(|s| s.installed.contains_key(id) && !s.hidden.contains(id))
    }
    pub fn toggle_bionic_sprite(&mut self, id: &str) -> Result<()> {
        ensure!(self.has_bionic(id), "missing implant");
        let s = self.bionics.as_mut().expect("installed");
        if !s.hidden.remove(id) {
            s.hidden.insert(id.into());
        }
        Ok(())
    }
    /// Extended weapons are references to the BN fake item. They cannot
    /// become transferable inventory objects or leave a copy when retracted.
    pub fn implant_weapon(&self) -> Option<crate::Item> {
        let state = self.bionics.as_ref()?;
        let data = self.map.catalog();
        state
            .active
            .iter()
            .filter_map(|id| data.bionic(id))
            .find(|b| {
                (state.devices.is_some() && state.module_rules().weapon(b))
                    || shotgun::is_gun_implant(data, b, state.module_rules(), state.wave)
            })
            .and_then(|b| data.item_kind(b.fake_item.as_deref()?))
    }
    pub fn bionic_switchable(&self, b: &Bionic) -> bool {
        self.bionics.as_ref().is_some_and(|s| s.switchable(b))
            || self.is_gun_implant(b)
            || (self.bionics_enabled()
                && self.map.catalog().generic_generator(b, self.wave())
                && (self.surgery_enabled() || b.fuel_options.contains("wind")))
            || (self.sense_implants() && senses::is_switch(&b.id))
            || (b.id == "bio_ups"
                && self.bionics_enabled()
                && self.in_wave(crate::world::gates::ITEMS_UPS))
            || (self.bionics_enabled()
                && (weapons::switch_in_wave(&b.id, self.wave())
                    || minirose::in_rules(&b.id, self.wave())
                    || defense::switch_in_wave(&b.id, self.wave())
                    || interface_in_wave(&b.id, self.wave())
                    || (b.drone_cam_active
                        && b.flags.contains("BIONIC_TOGGLED")
                        && self.in_wave(gates::ROBOT_SOCIAL))
                    || (self.bionic_enchantments_enabled()
                        && b.flags.contains("BIONIC_TOGGLED")
                        && self.map.catalog().bionic_passives(&b.id).iter().any(|p| {
                            p.conditions
                                .contains(&crate::catalog::enchantments::Condition::Active)
                                || p.conditions
                                    .contains(&crate::catalog::enchantments::Condition::Inactive)
                        }))))
    }
    #[cfg(feature = "lua")]
    pub(super) fn install_test_bionic(&mut self, id: &str) -> Result<()> {
        let s = self.bionics.as_mut().context("missing implant system")?;
        ensure!(
            matches!(id, "bio_perpetual_test" | "bio_taste_blocker")
                && self.elapsed_moves == 0
                && !s.installed.contains_key(id),
            "invalid test implant"
        );
        s.callback_kit = true;
        s.installed.insert(id.into(), 1);
        s.validate(self.map.catalog())
    }
    /// Take an implant that spends itself, such as the minirose, out of the
    /// body, after it paid `cost`.
    pub(in crate::world) fn use_up_bionic(&mut self, id: &str, cost: u32) {
        if let Some(state) = &mut self.bionics {
            state.power = state.power.saturating_sub(u64::from(cost));
            state.installed.remove(id);
            state.active.remove(id);
            state.hidden.remove(id);
        }
    }

    pub fn set_bionic(&mut self, id: &str, on: bool) -> Result<()> {
        if id == "bio_remote" {
            if on {
                let vehicle = self.bionic_remote_target().context("no vehicle in range")?;
                return self.start_bionic_remote(vehicle);
            }
            if let Some(vehicle) = self.implant_remote_vehicle() {
                return self.stop_remote_control(vehicle);
            }
        }
        self.switch_implant(id, on)
    }

    pub(in crate::world) fn switch_implant(&mut self, id: &str, on: bool) -> Result<()> {
        let b = self.map.catalog().bionic(id).context("unknown bionic")?;
        ensure!(
            self.hp > 0 && self.bionic_switchable(b) && self.has_bionic(id),
            "cannot switch this bionic"
        );
        let gun = self.is_gun_implant(b);
        let weapon = gun
            || self
                .bionics
                .as_ref()
                .is_some_and(|s| s.module_rules().weapon(b));
        if on && gun {
            ensure!(
                self.ranged_enabled() && self.mech_weapon().is_none(),
                "shotgun arm requires ranged combat and free hands"
            );
        }
        if on && weapon {
            ensure!(
                self.weapon().is_none()
                    && self.combat_enabled()
                    && b.fake_item
                        .as_deref()
                        .and_then(|id| self.map.catalog().item_kind(id))
                        .is_some(),
                "implant weapon requires an empty hand"
            );
        }
        if on
            && generators::fueled_in(self.map.catalog(), b, self.wave())
            && self.implant_fuel().is_some()
        {
            ensure!(
                self.generator_ready(b),
                "generator needs a compatible fuel source"
            );
        }
        ensure!(
            !(on && id == defense::SHIELD && self.shield_shorted()),
            "the shield is shorted out"
        );
        let data = self.map.catalog();
        let wave = self.wave();
        let state = self.bionics.as_mut().expect("installed");
        if on {
            ensure!(
                !state.active.contains(id)
                    && state.power >= state.module_rules().activation_required(b),
                "already active or insufficient power"
            );
            #[cfg(feature = "lua")]
            self.lua_bionic_callback(id, "on_activate")?;
            let state = self.bionics.as_mut().expect("installed");
            state.power -= u64::from(b.activation_j);
            state.active.insert(id.into());
            let scenario_switch = state.module_rules().scenario_switch(b);
            if let Some(d) = &mut state.devices {
                d.switch(data, b, true, scenario_switch, wave);
                // BN runs the charge time before the first payment.
                if state.wave.is_some_and(|w| w.reaches(gates::SM_IMPORT_BODY)) {
                    d.wait_charge_time(data, b, wave);
                }
            }
            self.mutual_ear_toggle(id);
        } else {
            ensure!(state.active.contains(id), "inactive bionic");
            #[cfg(feature = "lua")]
            self.lua_bionic_callback(id, "on_deactivate")?;
            let state = self.bionics.as_mut().expect("installed");
            state.active.remove(id);
            if let Some(d) = &mut state.devices {
                d.switch(data, b, false, false, wave);
            }
        }
        if !on && id == defense::SHIELD {
            self.discharge_shield();
        }
        if !on && id == "bio_cqb" {
            self.drop_cqb_style();
        }
        if !on && gun {
            self.retract_shotgun(id);
        }
        if weapon {
            self.clear_weapon_attack();
        }
        self.invalidate_visibility();
        self.observe();
        self.settle_distant_chat();
        Ok(())
    }

    /// A vehicle can lose power, go out of range or disappear during the
    /// same turn on which the controller runs out of stored energy.
    pub(in crate::world) fn settle_implant_remote(&mut self) {
        let link = self.implant_remote_vehicle();
        if self.bionic_active("bio_remote") && link.is_some_and(|id| self.remote_link_operable(id))
        {
            return;
        }
        if let Some(state) = &mut self.bionics {
            state.active.remove("bio_remote");
        }
        if let Some(id) = link {
            self.stop_remote_control(id)
                .expect("existing remote vehicle");
        }
    }

    /// Consume a matching carried CBM only after an uninterrupted procedure.
    /// Existing implants keep draining while work is in progress.
    pub fn install_bionic(&mut self, id: u64) -> Result<bool> {
        if self.surgery_enabled() {
            return Ok(self.operate(Some(id), None)?.is_some());
        }
        let it = self.instance(id).context("missing CBM")?;
        let def = self
            .item_definition(it.kind)
            .context("missing CBM definition")?;
        ensure!(
            self.hp > 0 && self.in_bag_or_hand(&it) && def.kind == "BIONIC_ITEM",
            "need a carried CBM"
        );
        let name = def.id.clone();
        let mut proposed = self.bionics.clone().context("bionics disabled")?;
        let n = proposed.installed.entry(name).or_default();
        *n = n.checked_add(1).context("too many implants")?;
        proposed.validate(self.map.catalog())?;
        let start = self.elapsed_moves;
        let moves = self.elapsed_cost(600 * MOVES_PER_TURN);
        self.running = false;
        self.reset_aim();
        self.advance_activity(moves)?;
        if self.hp == 0
            || self.elapsed_moves - start != u64::from(moves)
            || self.damage_taken > 0
            || self.blocked_damage > 0
        {
            return Ok(false);
        }
        ensure!(
            self.instance(id) == Some(it),
            "CBM moved during installation"
        );
        let state = self.bionics.as_mut().expect("enabled");
        state.installed = proposed.installed;
        state.capacity = proposed.capacity;
        state.slots = proposed.slots;
        self.spend_portion(id);
        Ok(true)
    }
    /// Draw only full charges that fit, retaining the same physical cell.
    pub fn fuel_bionics(&mut self, cell: u64, requested: u32) -> Result<u32> {
        if self.implant_fuel().is_some() {
            return self.store_implant_fuel(cell, requested);
        }
        if self.surgery_enabled() && self.battery(cell).is_none() {
            return self.fuel_liquid(cell, requested);
        }
        ensure!(
            self.hp > 0 && self.has_bionic("bio_batteries"),
            "need a battery system"
        );
        let room = (self.bionic_capacity_j() - self.bionic_power_j()) / 1000;
        let n = requested.min(room.min(u64::from(u32::MAX)) as u32);
        let Ok(Outcome::Discharged(used)) = self.change_battery(cell, n, false) else {
            anyhow::bail!("no usable energy or space")
        };
        self.bionics.as_mut().expect("enabled").power += u64::from(used) * 1000;
        self.reset_aim();
        self.advance_time(self.elapsed_cost(MOVES_PER_TURN))?;
        Ok(used)
    }
    pub(super) fn servo_rate(&self, running: bool) -> f32 {
        if !self.has_bionic("bio_jointservo") {
            return 1.;
        }
        if self
            .servo_cost(running)
            .is_some_and(|n| n <= self.bionic_power_j())
        {
            if running {
                0.75
            } else {
                0.9
            }
        } else {
            0.95
        }
    }
    fn servo_cost(&self, running: bool) -> Option<u64> {
        if !self.bionic_active("bio_jointservo") {
            return None;
        }
        let n = u64::from(self.map.catalog().bionic("bio_jointservo")?.trigger_j);
        Some(if running { (n * 155).div_ceil(100) } else { n })
    }
    pub(super) fn advance_bionics(&mut self, result: Outcome, turns: u64) {
        if self.bionics.is_none() {
            return;
        }
        let data = self.map.catalog();
        let servo = self.servo_cost(self.running);
        let s = self.bionics.as_mut().expect("enabled");
        let count = s.active.len();
        let cqb = s.active.contains("bio_cqb");
        let switches: Vec<_> = s
            .active
            .iter()
            .filter(|id| crate::catalog::added_kind(id) == Some(Kind::Switch))
            .cloned()
            .collect();
        if let Some(cost) = servo.filter(|_| result == Outcome::Moved) {
            if cost <= s.power {
                s.power -= cost;
            } else {
                s.active.remove("bio_jointservo");
            }
        }
        if s.devices.is_some() {
            self.advance_devices(result, turns);
        } else {
            if s.installed.contains_key("bio_drain") && s.surgery.is_some() {
                s.advance_drain(data, turns);
            } else {
                s.advance(data, turns);
            }
            if turns > 0 && self.in_wave(gates::BIONIC_WIND_GENERATORS) {
                self.advance_wind_generators_without_devices(turns);
            }
        }
        let s = self.bionics.as_mut().expect("enabled");
        #[cfg(feature = "lua")]
        if s.callback_kit && s.installed.contains_key("bio_perpetual_test") {
            let rates = data
                .test_generation()
                .expect("validated callback generator");
            let unit = u64::from(rates[usize::from(s.active.contains("bio_perpetual_test"))]);
            s.power = s
                .power
                .saturating_add(turns.saturating_mul(unit))
                .min(s.capacity);
        }
        let dropped = switches.iter().any(|id| !s.active.contains(id));
        if count != s.active.len() {
            self.invalidate_visibility();
        }
        if dropped {
            let second = self.elapsed_moves / u64::from(MOVES_PER_TURN);
            self.show_sign(SignKind::PoweredDown, second);
        }
        if cqb && !self.bionic_active("bio_cqb") {
            self.drop_cqb_style();
        }
    }
    pub(super) fn implant_light(&self) -> u16 {
        self.installed_bionics()
            .filter(|(b, _)| b.light > 0 && self.bionic_active(&b.id))
            .map(|(b, _)| b.light)
            .max()
            .unwrap_or(0)
            .max(self.implant_glow())
    }
    /// BN `active_light`: a glowing LED under the skin gives a little light.
    fn implant_glow(&self) -> u16 {
        if self.survival_implants() && self.native_modifier_active("glowy_led") {
            5
        } else {
            0
        }
    }
    pub(super) fn vision_bonus(&self) -> f32 {
        let base = self
            .installed_bionics()
            .filter(|(b, _)| b.night_vision > 0 && self.bionic_active(&b.id))
            .map(|(b, _)| f32::from(b.night_vision))
            .fold(self.mutation_effects().night_vision_range, f32::max);
        if self.mech_recon_vision() || self.effect_night_vision() {
            base.max(10.)
        } else {
            base
        }
    }
    pub(super) fn implant_protect(&self, part: BodyPart, unit: &mut DamageUnit, percent: u16) {
        for (b, _) in self.installed_bionics() {
            let table = match unit.kind {
                DamageType::Bash => &b.bash_protec,
                DamageType::Cut | DamageType::Stab => &b.cut_protec,
                DamageType::Bullet => &b.bullet_protec,
                _ => return,
            };
            if let Some((_, n)) = table.iter().find(|(id, _)| id == part.id()) {
                let armor = u32::from(*n) * u32::from(percent) / 100;
                unit.mitigate(if unit.kind == DamageType::Stab {
                    armor * 4 / 5
                } else {
                    armor
                });
            }
        }
    }
    /// Environmental protection of one part. An implant with a switch
    /// protects only while it runs.
    pub(super) fn implant_sealing(&self, part: BodyPart) -> u16 {
        self.implant_sealing_of(part.id())
    }
    pub(super) fn change_implant_power(&mut self, delta: i64) {
        if let Some(s) = &mut self.bionics {
            s.power = s.power.saturating_add_signed(delta).min(s.capacity);
        }
    }
    pub(super) fn restore_bionics(&mut self, saved: Option<&Bionics>, last_id: u64) -> Result<()> {
        let Some(saved) = saved else {
            ensure!(self.bionics.is_none(), "missing bionic rules");
            return Ok(());
        };
        let mut initial = self.bionics.clone().context("unexpected bionics")?;
        // A minirose that went off has left the body.
        if minirose::in_rules("bio_minirose", initial.wave)
            && !saved.installed.contains_key("bio_minirose")
        {
            initial.installed.remove("bio_minirose");
        }
        let initial = &initial;
        ensure!(
            saved.rules == initial.rules && saved.support == initial.support,
            "changed implant rules"
        );
        ensure!(
            !saved.filtered || saved.support.is_some() && self.elapsed_moves > 0,
            "invalid blood filter record"
        );
        if let Some(sign) = saved.sign {
            ensure!(
                saved.support.is_some()
                    && (sign.kind != SignKind::MotionAlarm
                        || initial.module_rules().scenario_start)
                    && (!matches!(sign.kind, SignKind::Breathless | SignKind::Crushed)
                        || (self.in_wave(gates::UI_WORLD_SETUP)
                            && self.asked_bool("CROWD_CRUSH") == Some(true)))
                    && sign.second > 0
                    && sign.second <= self.elapsed_moves / u64::from(MOVES_PER_TURN),
                "invalid implant sign"
            );
        }
        ensure!(
            initial.devices.is_some() == saved.devices.is_some(),
            "changed implant capabilities"
        );
        let any_gun_active = saved.active.iter().any(|id| {
            self.map.catalog().bionic(id).is_some_and(|b| {
                shotgun::is_gun_implant(self.map.catalog(), b, initial.module_rules(), initial.wave)
            })
        });
        ensure!(
            (self.ranged_enabled() || !any_gun_active && saved.shotgun.empty())
                && (self.burst_fire_enabled() || !saved.shotgun.has_mode()),
            "shotgun arm exceeds enabled ranged rules"
        );
        if let Some(d) = &saved.devices {
            // The wave is not saved. It comes from the game.
            let mut ruled = saved.clone();
            ruled.wave = initial.wave;
            d.validate(self.map.catalog(), &ruled)?;
            if self.elapsed_moves == 0 {
                ensure!(
                    initial
                        .devices
                        .as_ref()
                        .is_some_and(|start| d.same_reserves(
                            start,
                            self.map.catalog(),
                            initial.module_rules()
                        )),
                    "unearned implant fuel"
                );
            }
        }
        match (&initial.surgery, &saved.surgery) {
            (Some(ops), Some(received)) => {
                ops.check_history(self, initial, saved, received, last_id)?
            }
            (None, None) => ensure!(
                initial
                    .installed
                    .iter()
                    .all(|(id, n)| saved.installed.get(id) >= Some(n)),
                "changed initial implants"
            ),
            _ => anyhow::bail!("changed surgery rules"),
        }
        if self.elapsed_moves == 0 {
            ensure!(
                saved.installed == initial.installed
                    && saved.power <= initial.power
                    && saved.shotgun.same_loads(&initial.shotgun),
                "unearned initial implant or energy"
            );
        }
        let mut next = saved.clone();
        next.wave = initial.wave;
        next.social.clone_from(&initial.social);
        next.unmet.clone_from(&initial.unmet);
        #[cfg(feature = "lua")]
        {
            next.callback_kit = initial.callback_kit;
        }
        next.validate(self.map.catalog())?;
        self.bionics = Some(next);
        Ok(())
    }
}

/// The Power Armor Interfaces, from `gates::ITEMS_POWER_ARMOR` on.
fn interface_in_wave(id: &str, wave: Option<crate::Wave>) -> bool {
    matches!(
        id,
        "bio_power_armor_interface" | "bio_power_armor_interface_mkII"
    ) && wave.is_some_and(|w| w.reaches(crate::world::gates::ITEMS_POWER_ARMOR))
}
