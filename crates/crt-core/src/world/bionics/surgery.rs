//! Autodoc operations take twenty minutes per difficulty. An unsuccessful
//! installation still attaches the module, while a failed removal leaves it
//! in place. The history lets a fresh campaign verify changes to initial CBMs.
use super::{Bionic, Bionics, Catalog, ModuleRules, World, MOVES_PER_TURN};
use crate::{
    random::Random,
    world::{
        gates,
        lifecycle::dissection::{FAULT_NONSTERILE, FAULT_SALVAGED},
    },
    BodyPart, Direction, InjuryKind, UseDenial,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
mod sterilize;
use sterilize::Cycle;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Operations {
    rules: u64,
    intelligence: u8,
    rolls: Random,
    pub(super) discharge: Random,
    history: Vec<SurgeryReport>,
    /// Extra switches granted by character creation. Older surgeries did
    /// not link independently installed hearing or vision devices.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    starter_links: BTreeMap<String, Vec<String>>,
    /// Only a new scenario character uses the expanded starter catalog.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) scenario_start: bool,
    /// Replay every operation with the slot policy of the original start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) unlimited_slots: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sterilized: BTreeMap<u64, Cycle>,
    /// The survivor is under anesthesia. Only set while an operation runs.
    #[serde(skip)]
    narcosis: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurgeryReport {
    pub id: String,
    /// Physical source for an upgrade kit with a different item id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub removal: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant: Option<u32>,
    pub end: u64,
    pub moves: u32,
    pub chance: u8,
    pub roll: u8,
    pub success: bool,
    pub anesthesia: u32,
    pub damage: u16,
    pub fault: Option<String>,
    pub recovered: Option<u64>,
    skill: u16,
    trained: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SurgeryPreview {
    pub difficulty: u8,
    /// Actual odds of an incident-free install or a successful removal.
    pub chance: u8,
    pub moves: u32,
    pub anesthesia: u32,
    pub available: u32,
    pub station: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assistant: Option<u32>,
    pub compatible: bool,
    /// Traits that the installation removes for good.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cancels: Vec<String>,
}

fn difficulty(data: &Catalog, id: &str) -> Result<u8> {
    data.item_definition(id)
        .filter(|i| i.kind == "BIONIC_ITEM")
        .and_then(|i| i.cbm_difficulty)
        .filter(|n| *n > 0)
        .context("missing CBM difficulty")
}

fn adjusted(skill: u16) -> f32 {
    let raw = f32::from(skill);
    raw - (raw - raw / 10.).min(40.)
}

fn chance(skill: u16, difficulty: u8, removal: bool, assisted: bool) -> u8 {
    let x = adjusted(skill) * if assisted { 2. } else { 1. }
        / (4. * (f32::from(difficulty) + if removal { 2. } else { 0. }));
    let threshold = (100. * x / (x + (1. / x).sqrt())) as u8;
    // BN rolls from 1..=100 on removal and requires a strictly positive margin.
    threshold.saturating_sub(u8::from(removal))
}

fn anesthesia(difficulty: u8, removal: bool) -> u32 {
    // BN's anesthetic requirement costs three charges per unit at 70 kg.
    u32::from(difficulty) * if removal { 40 } else { 3 * 2 * 7 }
}

impl Operations {
    pub(super) fn installed_ever(&self, mut module: impl FnMut(&str) -> bool) -> bool {
        // A module that was removed was installed, also one from the start.
        self.history.iter().any(|r| module(&r.id))
    }

    /// Clear per-body operation state when constructing a blank body for direct control.
    pub(super) fn reset_for_body(&mut self) {
        self.history.clear();
        self.starter_links.clear();
        self.sterilized.clear();
        self.narcosis = false;
    }

    /// Start a fresh surgery history segment when re-entering an already-exchanged body.
    pub(super) fn clear_history(&mut self) {
        self.history.clear();
    }

    pub(super) fn new(world: &World, intelligence: u8) -> Result<Self> {
        ensure!(
            world.injuries.is_some() && world.stat_range().contains(&intelligence),
            "surgery requires injuries and intelligence"
        );
        Ok(Self {
            rules: world.map.catalog().surgery_hash()?,
            intelligence,
            rolls: Random(world.combat.0 ^ 0x7375_7267_6572_7921),
            discharge: Random(world.combat.0 ^ 0x6469_7363_6861_7267),
            history: Vec::new(),
            starter_links: BTreeMap::new(),
            scenario_start: false,
            unlimited_slots: false,
            sterilized: BTreeMap::new(),
            narcosis: false,
        })
    }

    pub(super) fn check_history(
        &self,
        w: &World,
        initial: &Bionics,
        saved: &Bionics,
        ops: &Self,
        last_id: u64,
    ) -> Result<()> {
        ensure!(
            self.rules == ops.rules
                && self.intelligence == ops.intelligence
                && self.scenario_start == ops.scenario_start
                && self.unlimited_slots == ops.unlimited_slots
                && self.starter_links == ops.starter_links,
            "changed surgery data"
        );
        let data = w.map.catalog();
        ops.validate_cycles(w)?;
        let mut state = initial.clone();
        let mut last = 0;
        let mut drop_id = 0;
        for event in &ops.history {
            let source = event.source.as_ref().unwrap_or(&event.id);
            let d = difficulty(data, source)?;
            ensure!(
                event.source.is_none()
                    || !event.removal
                        && data
                            .item_definition(source)
                            .and_then(|it| it.cbm_id.as_ref())
                            == Some(&event.id),
                "invalid CBM source"
            );
            ensure!(
                event.moves > 0
                    && event.end <= w.elapsed_moves
                    && event.end.saturating_sub(last) >= u64::from(event.moves)
                    && (4..=w.surgery_skill_limit()).contains(&event.skill)
                    && (data.implant_rules() || (!event.manual && event.assistant.is_none()))
                    && (!event.manual || event.anesthesia == 0)
                    && event.assistant != Some(0)
                    && event.chance
                        == chance(event.skill, d, event.removal, event.assistant.is_some())
                    && (event.anesthesia == 0 || event.anesthesia == anesthesia(d, event.removal))
                    && event.recovered.is_some() == (event.removal && event.success),
                "invalid surgery history"
            );
            if let Some(item) = event.recovered {
                ensure!(item > drop_id && item <= last_id, "invalid recovered CBM");
                drop_id = item;
            }
            let mut expected = event.clone();
            let range = state.resolve_operation(data, &mut expected, d)?;
            ensure!(
                event.roll == expected.roll
                    && event.success == expected.success
                    && event.fault == expected.fault
                    && event.damage <= range.map_or(0, |(_, hi)| hi.saturating_mul(6)),
                "invalid surgery result"
            );
            last = event.end;
        }
        ensure!(
            state.installed == saved.installed
                && state.surgery.as_ref().expect("surgery").rolls == ops.rolls,
            "unexplained implant or surgery roll"
        );
        Ok(())
    }
}

impl Bionics {
    fn linked_switches(&self, data: &Catalog, b: &Bionic, remove: bool) -> Vec<String> {
        if data.added_bionic(b, self.wave).is_some()
            || self.module_rules().scenario_start
                && matches!(b.id.as_str(), "bio_reactor" | "bio_advreactor")
        {
            b.extras.included_bionics.clone()
        } else if self
            .wave
            .is_some_and(|w| w.reaches(gates::BIONIC_SCENARIO_SURGERY))
        {
            let rules = self.module_rules();
            b.extras
                .included_bionics
                .iter()
                .filter(|other| {
                    data.bionic(other)
                        .is_some_and(|o| Self::module_supported(data, o, rules, self.wave))
                })
                .cloned()
                .collect()
        } else if remove {
            self.surgery
                .as_ref()
                .and_then(|ops| ops.starter_links.get(&b.id))
                .cloned()
                .unwrap_or_default()
        } else {
            Vec::new()
        }
    }

    /// Check the complete resulting configuration, including dependencies
    /// of other installed devices. Clamp storage only after a real removal.
    fn change_module(&mut self, data: &Catalog, id: &str, remove: bool) -> Result<()> {
        let b = data.bionic(id).context("unknown CBM")?;
        let included = self.linked_switches(data, b, remove);
        if remove {
            ensure!(b.can_uninstall != Some(false), "permanent CBM");
            if id == super::shotgun::ID {
                ensure!(
                    self.shotgun.load.is_none(),
                    "unload the shotgun arm before removal"
                );
                self.shotgun.mode = None;
            }
            ensure!(
                !self.installed.keys().any(|other| {
                    data.bionic(other).is_some_and(|o| {
                        self.linked_switches(data, o, true).iter().any(|i| i == id)
                    })
                }),
                "part of another implant"
            );
            let n = self.installed.get_mut(id).context("missing implant")?;
            *n -= 1;
            if *n == 0 {
                self.installed.remove(id);
                self.active.remove(id);
                self.hidden.remove(id);
                if let Some(devices) = self.devices.as_mut() {
                    devices.remove(b);
                }
                for other in &included {
                    self.installed.remove(other);
                    self.active.remove(other);
                    self.hidden.remove(other);
                    if let (Some(devices), Some(o)) = (self.devices.as_mut(), data.bionic(other)) {
                        devices.remove(o);
                    }
                }
                ensure!(
                    !self.installed.keys().any(|other| data
                        .bionic(other)
                        .is_some_and(|o| o.required_bionics.contains(id))),
                    "required by another implant"
                );
            }
            self.power = self
                .power
                .min(self.capacity.saturating_sub(u64::from(b.capacity_j)));
        } else {
            let n = self.installed.entry(id.into()).or_default();
            *n = n.checked_add(1).context("implant overflow")?;
            for other in included {
                self.installed.entry(other).or_insert(1);
            }
            // An operation always asks, also in a body from BN that lacks one.
            ensure!(
                data.bionic_grounded(id, &self.installed),
                "missing prerequisite for {id}"
            );
        }
        self.validate(data)
    }

    fn change_operation(&mut self, data: &Catalog, source: &str, remove: bool) -> Result<()> {
        if remove {
            return self.change_module(data, source, true);
        }
        let item = data
            .item_definition(source)
            .context("missing physical CBM")?;
        let id = item.cbm_id.as_deref().unwrap_or(source);
        let b = data.bionic(id).context("unknown CBM")?;
        ensure!(
            !b.available_upgrades
                .iter()
                .any(|upgrade| self.installed.contains_key(upgrade)),
            "superior implant already installed"
        );
        if let Some(base) = &b.upgraded_bionic {
            if self.installed.contains_key(base) {
                self.change_module(data, base, true)?;
            } else {
                ensure!(!item.cbm_upgrade, "upgrade needs the original implant");
            }
        }
        self.change_module(data, id, false)
    }

    fn resolve_operation(
        &mut self,
        data: &Catalog,
        r: &mut SurgeryReport,
        d: u8,
    ) -> Result<Option<(u16, u16)>> {
        let mut rolls = self.surgery.as_mut().expect("enabled").rolls;
        // Use one draw per operation. Its private substream covers complications
        // independently of combat, wound and faulty battery random streams.
        let mut dice = Random(rolls.next());
        self.surgery.as_mut().expect("enabled").rolls = rolls;
        r.roll = dice.below(100) as u8;
        r.success = r.roll < r.chance;
        r.fault = None;
        if !r.removal || r.success {
            self.change_operation(data, r.source.as_ref().unwrap_or(&r.id), r.removal)?;
        } else {
            self.clone().change_module(data, &r.id, true)?;
        }
        if r.success {
            return Ok(None);
        }
        let margin = f32::from(r.roll - r.chance);
        let mut level = ((margin * 4. * f32::from(d) / adjusted(r.skill)).sqrt() as u8).min(5);
        let severe = (5, 5 * u16::from(d));
        if r.removal {
            return Ok(match level {
                0 | 1 => None,
                2 | 3 => Some((2, 6)),
                _ => Some(severe),
            });
        }
        if r.trained && level > 3 {
            level = 1 + dice.below(3) as u8;
        }
        if level < 2 {
            return Ok(Some((2, 5)));
        }
        if level > 3 {
            let faults: Vec<_> = data
                .bionics()
                .filter(|b| {
                    b.flags.contains("BIONIC_FAULTY")
                        && data.bionic_support(b, self.wave)
                        && !self.installed.contains_key(&b.id)
                        && self.clone().change_module(data, &b.id, false).is_ok()
                })
                .collect();
            if !faults.is_empty() {
                let b = faults[dice.below(faults.len() as u64) as usize];
                self.change_module(data, &b.id, false)?;
                r.fault = Some(b.id.clone());
                return Ok(None);
            }
        }
        Ok(Some(severe))
    }

    pub(super) fn advance_drain(&mut self, data: &Catalog, mut turns: u64) {
        while turns > 0 && self.power > 24_000 {
            self.advance(data, 1);
            if self.power > 24_000
                && self
                    .surgery
                    .as_mut()
                    .expect("surgery")
                    .discharge
                    .below(3600)
                    == 0
            {
                self.power = self.power.saturating_sub(25_000);
            }
            turns -= 1;
        }
        self.advance(data, turns);
    }
}

impl<'a> World<'a> {
    /// Install a newly created character's resolved CBMs. Keep the exact
    /// parent/switch pairs so replay can verify removals against this start.
    pub fn enable_starting_surgery(&mut self, installed: &[&str], intelligence: u8) -> Result<()> {
        let data = self.map.catalog();
        let mut surgery = Operations::new(self, intelligence)?;
        let rules = ModuleRules::starting(data);
        surgery.scenario_start = rules.scenario_start;
        surgery.unlimited_slots = rules.unlimited_slots;
        self.init_bionics(installed, 0, Some(surgery), false)?;
        for &id in installed {
            let b = data.bionic(id).expect("validated implant");
            if data.added_bionic(b, self.wave()).is_none() {
                let switches: Vec<_> = b
                    .extras
                    .included_bionics
                    .iter()
                    .filter(|other| self.has_bionic(other))
                    .cloned()
                    .collect();
                if !switches.is_empty() {
                    self.bionics
                        .as_mut()
                        .and_then(|s| s.surgery.as_mut())
                        .expect("enabled")
                        .starter_links
                        .insert(b.id.clone(), switches);
                }
            }
            if b.flags.contains("INITIALLY_ACTIVATE")
                && self.bionic_switchable(b)
                && (!b.generator() || self.generator_ready(b))
                && !self.bionic_active(id)
                && self.bionic_power_j() >= rules.activation_required(b)
            {
                self.set_bionic(id, true)?;
            }
        }
        // BN fills the reserve after the profession installs the last CBM.
        // A later operation or a checkpoint restore must never refill it.
        let state = self.bionics.as_mut().expect("initialized bionics");
        state.power = state.capacity;
        Ok(())
    }

    pub(in crate::world) fn narcotized(&self) -> bool {
        self.operations().is_some_and(|o| o.narcosis)
    }
    fn set_narcosis(&mut self, on: bool) {
        if let Some(o) = self.bionics.as_mut().and_then(|s| s.surgery.as_mut()) {
            o.narcosis = on;
        }
    }
    pub(super) fn operations(&self) -> Option<&Operations> {
        self.bionics.as_ref()?.surgery.as_ref()
    }
    pub fn surgery_enabled(&self) -> bool {
        self.operations().is_some()
    }
    pub fn last_surgery(&self) -> Option<&SurgeryReport> {
        self.operations()?.history.last()
    }
    pub fn nonsterile_cbm(&self, id: u64) -> bool {
        if self.in_wave(gates::ITEMS_CBM_FAULTS) {
            return self.faults_of(id).contains(FAULT_NONSTERILE);
        }
        self.operations().is_some_and(|s| {
            !s.sterilized.contains_key(&id)
                && s.history.iter().any(|r| {
                    r.recovered == Some(id)
                        && self
                            .instance(id)
                            .is_some_and(|it| self.item_id(it.kind) == r.id)
                })
        })
    }
    /// Whether the lack of sterility keeps the CBM out of this survivor.
    fn too_dirty(&self, id: u64) -> bool {
        self.nonsterile_cbm(id)
            && !(self.in_wave(gates::ITEMS_CBM_INFRESIST) && self.has_mutation("INFRESIST"))
    }

    /// Why a CBM cannot go to the operation, before its chance is shown.
    pub(in crate::world) fn implant_denial(&self, id: u64) -> Option<UseDenial> {
        if self.is_riding() {
            Some(UseDenial::Mounted)
        } else if self.too_dirty(id) {
            Some(UseDenial::NotSterile)
        } else if !self.mutations_enabled() || self.implant_item(id).is_none() {
            Some(UseDenial::NoImplant)
        } else {
            None
        }
    }

    pub fn implant_item(&self, id: u64) -> Option<&'a Bionic> {
        let it = self.instance(id)?;
        let def = self.item_definition(it.kind)?;
        if it.position.is_some()
            || it.equipped
            || def.kind != "BIONIC_ITEM"
            || self.too_dirty(id)
            || !self.in_wave(gates::ITEMS_CBM_FAULTS)
                && self.in_wave(gates::ITEMS_DISSECTION)
                && self.has_bionic_fault(id)
        {
            return None;
        }
        let data = self.map.catalog();
        if !self.surgery_enabled() {
            return data
                .bionic(&def.id)
                .filter(|b| b.supported() && (b.id != "bio_geiger" || self.radiation_enabled()));
        }
        let name = def.cbm_id.as_ref().unwrap_or(&def.id);
        if name == "bio_geiger" && !self.radiation_enabled() {
            return None;
        }
        let state = self.bionics.as_ref()?;
        let extended = self.in_wave(gates::BIONIC_SCENARIO_SURGERY);
        data.bionic(name).filter(|b| {
            (if extended {
                Bionics::module_supported(data, b, state.module_rules(), self.wave())
                    || state.social.contains(&b.id)
            } else {
                data.bionic_support(b, self.wave())
            } || self.parasites_enabled() && b.food_parasite_immune
                || self.fungal_infections_enabled() && b.taste_blocker())
                && difficulty(data, &def.id).is_ok()
        })
    }

    pub fn at_autodoc(&self) -> bool {
        let mut station = false;
        let mut couch = false;
        for p in std::iter::once(self.player).chain(
            Direction::ALL
                .into_iter()
                .filter_map(|d| self.player.neighbor(d)),
        ) {
            if !self.can_access_items(p) {
                continue;
            }
            if let Some(f) = self.map.at(p).and_then(|cell| cell.furniture) {
                station |= f.flags.contains("AUTODOC");
                couch |= f.flags.contains("AUTODOC_COUCH");
            }
            for &(kind, _) in self.items_at(p) {
                match self.item_id(kind) {
                    "autodoc" => station = true,
                    "autodoc_couch" => couch = true,
                    _ => {}
                }
            }
        }
        station && couch
    }

    fn anesthetic_kits(&self) -> impl Iterator<Item = (u64, u32)> + '_ {
        self.instances()
            .filter(|it| {
                self.item_id(it.kind) == "anesthetic_kit" && self.usable_here(it.id, it.position)
            })
            .map(|it| (it.id, self.tool_charges(it.id).unwrap_or(0)))
    }

    fn surgery_assistant(&self) -> Option<u32> {
        self.implant_fuel()?;
        self.npcs()
            .filter(|n| {
                n.alive()
                    && !n.hostile
                    && n.zone == self.active_zone()
                    && n.duty == crate::community::Duty::Follow
                    && self
                        .player
                        .x
                        .abs_diff(n.position.x)
                        .max(self.player.y.abs_diff(n.position.y))
                        == 1
                    && self.sees(self.player, n.position)
            })
            .map(|n| n.id)
            .min()
    }
    pub(in crate::world) fn check_surgery_assistants(&self) -> Result<()> {
        if let Some(ops) = self.operations() {
            ensure!(
                ops.history
                    .iter()
                    .filter_map(|e| e.assistant)
                    .all(|id| self.npc(id).is_some()),
                "unknown surgery assistant"
            );
        }
        Ok(())
    }
    /// Four points for each point of intelligence. The rest is more than
    /// skills and traits can add.
    fn surgery_skill_limit(&self) -> u16 {
        4 * u16::from(self.stat_limit(20)) + 176
    }
    fn surgery_skill(&self, manual: bool) -> (u16, bool) {
        let intel = self.operations().expect("enabled").intelligence;
        let int = (i32::from(intel)
            + self.spell_bonus(|r| r.intelligence)
            + self.implant_stat("INT")
            + self.radiation_stat_mods().intelligence)
            .clamp(1, self.stat_limit(20).into()) as u16;
        let medical = self.has_mutation("PROF_MED");
        let autodoc = self.has_mutation("PROF_AUTODOC");
        let [primary, secondary, minor] = if manual {
            ["electronics", "firstaid", "mechanics"]
        } else {
            ["firstaid", "computer", "electronics"]
        };
        let n = int * 4
            + u16::from(self.skill(primary)) * 4
            + u16::from(self.skill(secondary)) * 3
            + u16::from(self.skill(minor))
            + u16::from(medical) * 3
            + u16::from(autodoc) * 7;
        (n, medical || autodoc)
    }

    pub fn surgery_preview(&self, id: &str, removal: bool) -> Result<SurgeryPreview> {
        let state = self
            .bionics
            .as_ref()
            .filter(|s| s.surgery.is_some())
            .context("surgery disabled")?;
        let data = self.map.catalog();
        let d = difficulty(data, id)?;
        let station = self.at_autodoc();
        let manual = !station
            && state.devices.is_some()
            && self.boarded_vehicle().is_none()
            && !self.swimming()
            && self.manual_bionic_install_allowed();
        let assistant = self.surgery_assistant();
        let exempt = manual
            || self.has_bionic("bio_painkiller")
            || self.has_mutation("NOPAIN")
            || self.has_mutation("DEBUG_BIONICS");
        Ok(SurgeryPreview {
            difficulty: d,
            chance: chance(
                self.surgery_skill(manual).0,
                d,
                removal,
                assistant.is_some(),
            ),
            moves: self.elapsed_cost(u32::from(d) * 20 * 60 * MOVES_PER_TURN),
            anesthesia: if exempt { 0 } else { anesthesia(d, removal) },
            available: self
                .anesthetic_kits()
                .map(|(_, n)| n)
                .fold(0, u32::saturating_add),
            station,
            manual,
            assistant,
            compatible: state.clone().change_operation(data, id, removal).is_ok()
                && (removal || (self.cbm_slots_fit(id) && self.cbm_bodyparts_allowed(id)))
                && (!removal || self.can_drop_at(self.player)),
            cancels: data
                .bionic(id)
                .filter(|b| !removal && data.added_bionic(b, self.wave()).is_some())
                .into_iter()
                .flat_map(|b| &b.extras.canceled_mutations)
                .filter(|t| self.has_mutation(t))
                .cloned()
                .collect(),
        })
    }

    fn cbm_bodyparts_allowed(&self, id: &str) -> bool {
        if !self.in_wave(gates::MUTATION_NO_CBM_ON_BP) {
            return true;
        }
        let Some(bionic) = self.map.catalog().bionic(id) else {
            return true;
        };
        !self.mutations().any(|m| {
            bionic
                .occupied_bodyparts
                .iter()
                .any(|(bp, _)| m.traits.no_cbm_on_bp.contains(bp))
        })
    }

    /// None means an interruption. A completed failed removal consumes time
    /// and anesthesia but leaves the module installed, even if active.
    pub fn uninstall_bionic(&mut self, id: &str) -> Result<Option<SurgeryReport>> {
        self.operate(None, Some(id))
    }
    pub(super) fn operate(
        &mut self,
        item: Option<u64>,
        remove: Option<&str>,
    ) -> Result<Option<SurgeryReport>> {
        let b = match item {
            Some(id) => self.implant_item(id),
            None => self.map.catalog().bionic(remove.context("missing CBM")?),
        }
        .context("no eligible CBM")?;
        let removing = remove.is_some();
        let source = item
            .and_then(|i| self.instance(i))
            .map(|it| self.item_id(it.kind))
            .unwrap_or(&b.id);
        let p = self.surgery_preview(source, removing)?;
        ensure!(
            self.hp > 0 && (p.station || p.manual) && p.compatible && p.anesthesia <= p.available,
            "unavailable operation"
        );
        let (skill, trained) = self.surgery_skill(p.manual);
        let start = self.elapsed_moves;
        let mut next = self.clone();
        next.running = false;
        next.reset_aim();
        // BN puts every patient to sleep before the first cut.
        let asleep = self.in_wave(gates::SM_OPERATIONS);
        next.set_narcosis(asleep || p.anesthesia > 0);
        if asleep {
            next.spend_anesthetic(p.anesthesia)?;
            next.advance_operation(p.moves, |w| !p.station || w.at_autodoc())?;
        } else {
            next.advance_activity(p.moves)?;
        }
        next.set_narcosis(false);
        let disturbed = !asleep
            && (next.damage_taken > 0
                || next.blocked_damage > 0
                || p.assistant.is_some() && p.assistant != next.surgery_assistant());
        if next.hp == 0
            || next.elapsed_moves - start != u64::from(p.moves)
            || disturbed
            || p.station && !next.at_autodoc()
            || item.is_some_and(|id| next.implant_item(id).is_none())
        {
            *self = next;
            return Ok(None);
        }
        if !asleep {
            next.spend_anesthetic(p.anesthesia)?;
        }
        let mut r = SurgeryReport {
            id: b.id.clone(),
            source: (source != b.id).then(|| source.to_owned()),
            removal: removing,
            manual: p.manual,
            assistant: p.assistant,
            end: next.elapsed_moves,
            moves: p.moves,
            chance: p.chance,
            roll: 0,
            success: false,
            anesthesia: p.anesthesia,
            damage: 0,
            fault: None,
            recovered: None,
            skill,
            trained,
        };
        if p.manual && !removing {
            let n = 100 - u32::from(p.chance);
            for (skill, xp) in [
                ("electronics", n * 3 / 2),
                ("firstaid", n),
                ("mechanics", n / 2),
            ] {
                next.practice(skill, xp, 10);
            }
        }
        let state = next.bionics.as_mut().expect("enabled");
        if let Some((lo, hi)) = state.resolve_operation(next.map.catalog(), &mut r, p.difficulty)? {
            let before = next.damage_taken;
            next.surgical_damage(b, lo, hi);
            r.damage = next.damage_taken - before;
        }
        if self.implant_weapon() != next.implant_weapon() {
            next.clear_weapon_attack();
            if self.shotgun_arm().is_some() {
                next.retract_shotgun();
            }
        }
        if r.removal && r.success && !next.bionic_active("bio_cqb") {
            next.drop_cqb_style();
        }
        if r.removal && r.success && b.id == "bio_remote" {
            next.settle_implant_remote();
        }
        if r.success {
            if r.removal {
                next.forget_bionic_spells(&b.id);
            } else {
                next.learn_bionic_spells(&b.id);
            }
        }
        if let Some(id) = item {
            next.spend_portion(id);
        } else if r.success {
            let kind = if b.flags.contains("BIONIC_FAULTY") {
                "burnt_out_bionic"
            } else {
                &b.id
            };
            let item = next
                .map
                .catalog()
                .item_kind(kind)
                .context("missing recovery item")?;
            let recovered = next.insert_items(item, 1, Some(next.player))?;
            if next.in_wave(gates::ITEMS_DISSECTION) && !b.flags.contains("BIONIC_FAULTY") {
                let fault = if next.in_wave(gates::ITEMS_CBM_FAULTS) {
                    FAULT_NONSTERILE
                } else {
                    FAULT_SALVAGED
                };
                next.update_item_state(recovered, |s| {
                    s.faults.insert(fault.into());
                })?;
            }
            r.recovered = Some(recovered);
        }
        next.bionics
            .as_mut()
            .expect("enabled")
            .surgery
            .as_mut()
            .expect("enabled")
            .history
            .push(r.clone());
        #[cfg(feature = "lua")]
        if !removing || r.success {
            next.lua_bionic_callback(
                &b.id,
                if removing {
                    "on_removed"
                } else {
                    "on_installed"
                },
            )?;
        }
        next.invalidate_visibility();
        next.observe();
        *self = next;
        Ok(Some(r))
    }

    fn spend_anesthetic(&mut self, charges: u32) -> Result<()> {
        let mut remaining = charges;
        for (kit, n) in self.anesthetic_kits().collect::<Vec<_>>() {
            if remaining == 0 {
                break;
            }
            let used = n.min(remaining);
            self.spend_tool_charges(kit, used);
            remaining -= used;
        }
        ensure!(remaining == 0, "missing anesthesia");
        Ok(())
    }

    fn surgical_damage(&mut self, b: &Bionic, lo: u16, hi: u16) {
        let mut parts = [false; 6];
        for (id, _) in &b.occupied_bodyparts {
            let part = match id.as_str() {
                "mouth" => BodyPart::Head,
                "hand_l" => BodyPart::ArmL,
                "hand_r" => BodyPart::ArmR,
                "foot_l" => BodyPart::LegL,
                "foot_r" => BodyPart::LegR,
                _ => BodyPart::from_id(id).unwrap_or(BodyPart::Torso),
            };
            parts[part.main_index()] = true;
        }
        if !parts.contains(&true) {
            parts[0] = true;
        }
        for part in BodyPart::MAIN.into_iter().filter(|p| parts[p.main_index()]) {
            let hp = self.injuries().expect("enabled").part(part).hp;
            let mut n = lo + self.injury_rolls.below(1 + u64::from(hi - lo)) as u16;
            if part.is_vital() && n >= hp {
                self.infect_wound(part);
                n = hp * 4 / 5;
            }
            self.receive_unshielded(part, n, InjuryKind::Cut);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::implants as data, character::CharacterOptions, MapSpec, Point, Survivor,
        Wave,
    };
    use serde_json::json;

    /// A new character, or one of the valley in a game of release 0.211.0.
    fn clinic(ids: &[&str], starter: bool) -> Result<World<'static>> {
        let map: MapSpec = serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"}))?;
        let mut w = World::new(map.build(data())?, Point { x: 0, y: 0 })?;
        let old = Wave::of_release("0.211.0").unwrap();
        w.enable_wave(if starter { Wave::CURRENT } else { old })?;
        w.set_survivor(Survivor::new(data()))?;
        w.enable_injuries()?;
        w.enable_combat()?;
        w.seed_combat(4);
        if starter {
            w.enable_starting_surgery(ids, 20)?;
        } else {
            w.enable_surgery(ids, 100_000, 20)?;
        }
        for item in ["autodoc", "autodoc_couch", "anesthetic_kit"] {
            w.place_single_by_id(Point { x: 1, y: 0 }, item)?;
        }
        Ok(w)
    }

    /// Remove each starter with its switch on, then reload the serialized
    /// surgery. An older game with separate hearing devices keeps its switch.
    #[test]
    fn starter_switches_follow_the_parent_on_removal_and_reload() -> Result<()> {
        for (parent, switch, starter) in [
            ("bio_ears", "bio_earplugs", true),
            ("bio_sunglasses", "bio_blindfold", true),
            ("bio_purifier", "bio_purifier_active", true),
            ("bio_reactor", "bio_reactoroverride", true),
            ("bio_ears", "bio_earplugs", false),
        ] {
            let start = || clinic(&["bio_power_storage", parent, switch], starter);
            let mut w = start()?;
            assert_eq!(w.bionic_active(parent), starter && parent == "bio_ears");
            w.set_bionic(switch, true)?;
            assert!(w.uninstall_bionic(switch).is_err());
            assert!(w.uninstall_bionic(parent)?.unwrap().success, "{parent}");
            assert!(!w.has_bionic(parent));
            assert_eq!(w.has_bionic(switch), !starter, "{switch}");
            assert_eq!(w.bionic_active(switch), !starter, "{switch}");

            let saved = serde_json::to_value(w.snapshot()?)?;
            let mut fresh = start()?;
            fresh.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
            assert_eq!(saved, serde_json::to_value(fresh.snapshot()?)?);
            if parent == "bio_ears" {
                let mut changed = saved;
                let record = changed["bionics"]["surgery"].as_object_mut().unwrap();
                assert_eq!(record.contains_key("scenario_start"), starter);
                assert_eq!(record.contains_key("unlimited_slots"), starter);
                assert_eq!(record.remove("starter_links").is_some(), starter);
                if starter {
                    let error = start()?
                        .restore_snapshot(&serde_json::from_value(changed)?, |_| unreachable!())
                        .unwrap_err();
                    assert!(error.to_string().contains("changed surgery data"));
                }
            }
        }
        Ok(())
    }

    /// BN's sniper already uses five eye slots. Check the full profession
    /// list, buy an extra device on the thief, and replay a sixth eye slot
    /// through real surgery. Older games still enforce the four-slot limit.
    #[test]
    fn scenario_slots_follow_bn_through_purchase_surgery_and_reload() -> Result<()> {
        let characters = data().character_catalog()?;
        let mut options = CharacterOptions {
            map_start: true,
            profession: "bio_sniper".into(),
            freeform: true,
            ..Default::default()
        };
        let sniper = characters.preview(data(), &options, 42)?;
        assert_eq!(
            sniper.implants,
            characters.professions["bio_sniper"].bionics
        );
        assert_eq!(sniper.implants.len(), 9);
        let ids: Vec<_> = sniper.implants.iter().map(String::as_str).collect();
        let Err(error) = clinic(&ids, false) else {
            panic!("legacy surgery accepted five eye slots");
        };
        assert!(error
            .to_string()
            .contains("not enough bionic slots in eyes"));
        let start = || -> Result<World<'static>> {
            let mut w = clinic(&ids, true)?;
            w.give_starting_item(data().item_kind("bio_flashlight").unwrap())?;
            Ok(w)
        };
        let mut w = start()?;
        assert!(!w.bionic_slots_limited());
        assert!(w.has_bionic("bio_night_vision"));
        assert_eq!(w.bionic_slots_used("eyes"), 5);
        assert!(w.surgery_preview("bio_flashlight", false)?.compatible);
        let item = w
            .instances()
            .find(|it| w.item_id(it.kind) == "bio_flashlight")
            .unwrap()
            .id;
        assert!(w.install_bionic(item)?);
        assert_eq!(w.bionic_slots_used("eyes"), 6);
        let saved = serde_json::to_value(w.snapshot()?)?;
        let mut restored = start()?;
        restored.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
        assert_eq!(restored.bionic_slots_used("eyes"), 6);
        assert!(
            restored
                .uninstall_bionic("bio_flashlight")?
                .unwrap()
                .success
        );
        assert_eq!(restored.bionic_slots_used("eyes"), 5);
        let mut fresh = start()?;
        fresh.restore_snapshot(&restored.snapshot()?, |_| unreachable!())?;
        assert_eq!(fresh.bionic_slots_used("eyes"), 5);
        for field in ["scenario_start", "unlimited_slots"] {
            let mut changed = saved.clone();
            changed["bionics"]["surgery"][field] = json!(false);
            let error = start()?
                .restore_snapshot(&serde_json::from_value(changed)?, |_| unreachable!())
                .unwrap_err();
            assert!(
                error.to_string().contains("changed surgery data"),
                "{field}"
            );
        }

        options.profession = "bionic_thief".into();
        assert!(characters
            .available_bionics(data(), &options)
            .contains(&"bio_tools"));
        options.bionics.push("bio_tools".into());
        let thief = characters.preview(data(), &options, 42)?;
        let ids: Vec<_> = thief.implants.iter().map(String::as_str).collect();
        let w = clinic(&ids, true)?;
        assert_eq!(w.bionic_slots_used("hand_r"), 7);
        assert!(w.bionic_active("bio_tools"));
        Ok(())
    }

    /// Checks: `no_cbm_on_bp` blocks installing bionics onto listed body parts
    /// while leaving other parts and removals allowed, and stays inactive on a
    /// pre-gate release (`0.234.0`). Why: `#276` (`My_Sweet_Cataclysm` `SUGAR`).
    /// How: load a trait forbidding `eyes`, check `surgery_preview` for
    /// `bio_flashlight` (eyes) and `bio_power_storage` (torso).
    #[test]
    fn no_cbm_on_bp_blocks_restricted_install_only() -> Result<()> {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"furniture","id":"f_autodoc","name":"autodoc","symbol":"a","move_cost_mod":0,"flags":["AUTODOC"]},
                {"type":"mutation","id":"NO_EYE_CBM","name":"NoEyeCbm","points":0,"description":"x","no_cbm_on_bp":["eyes"]},
                {"type":"bionic","id":"bio_eye_test","name":"eye","description":"x","occupied_bodyparts":[["eyes",1]],"capacity":"1 kJ"},
                {"type":"BIONIC_ITEM","id":"bio_eye_test","name":"eye cbm","description":"x","weight":"100 g","volume":"100 ml","difficulty":2},
                {"type":"bionic","id":"bio_torso_test","name":"torso","description":"x","occupied_bodyparts":[["torso",1]],"capacity":"1 kJ"},
                {"type":"BIONIC_ITEM","id":"bio_torso_test","name":"torso cbm","description":"x","weight":"100 g","volume":"100 ml","difficulty":2}
            ])
            .to_string(),
        )?;
        let make = |wave, installed: &[&str]| -> Result<World<'_>> {
            let spec: crate::MapSpec =
                serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_dirt"})).unwrap();
            let mut w = World::new(spec.build(&data)?, Point { x: 0, y: 0 })?;
            w.enable_wave(wave)?;
            w.set_survivor(crate::Survivor::new(&data))?;
            w.enable_injuries()?;
            w.enable_mutations(&["NO_EYE_CBM"])?;
            w.enable_surgery(installed, 0, 10)?;
            Ok(w)
        };
        let w = make(crate::Wave::CURRENT, &[])?;
        assert!(!w.surgery_preview("bio_eye_test", false)?.compatible);
        assert!(w.surgery_preview("bio_torso_test", false)?.compatible);
        let with_eye = make(crate::Wave::CURRENT, &["bio_eye_test"])?;
        assert!(with_eye.surgery_preview("bio_eye_test", true)?.compatible);
        let old = make(crate::Wave::of_release("0.234.0").unwrap(), &[])?;
        assert!(old.surgery_preview("bio_eye_test", false)?.compatible);
        Ok(())
    }

    fn surgical_clinic(
        wave: Wave,
        ids: &[&str],
        starter: bool,
        traits: &[&str],
    ) -> Result<World<'static>> {
        let map: MapSpec = serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"}))?;
        let mut w = World::new(map.build(data())?, Point { x: 0, y: 0 })?;
        w.enable_wave(wave)?;
        let player = Survivor::new(data());
        w.set_survivor(player)?;
        w.enable_injuries()?;
        w.enable_combat()?;
        w.seed_combat(4);
        w.enable_ranged()?;
        w.enable_needs()?;
        w.enable_disease_progression()?;
        w.enable_parasites()?;
        w.enable_mutations(traits)?;
        w.enable_training(&crate::character::CharacterProfile::valley(player, 0))?;
        for skill in ["firstaid", "computer", "electronics", "mechanics"] {
            w.training.as_mut().unwrap().skills.insert(skill.into(), 10);
        }
        if starter {
            w.enable_starting_surgery(ids, 20)?;
        } else {
            w.enable_surgery(ids, 100_000, 20)?;
        }
        for item in ["autodoc", "autodoc_couch", "anesthetic_kit"] {
            w.place_single_by_id(Point { x: 1, y: 0 }, item)?;
        }
        Ok(w)
    }

    /// What: Implemented scenario CBMs (`bio_shotgun`, `bio_adrenaline`,
    /// `bio_alarm`, `bio_remote`, `bio_shock`, `bio_electrosense`, plus other
    /// scenario/starter and wave-supported CBMs) are recognized by
    /// `World::implant_item`, compatible in `surgery_preview`, installable via
    /// surgery in a `Wave::CURRENT` `enable_surgery` campaign, usable once
    /// installed, and survive snapshot round-trip.
    /// Why: Issue #674 — `World::implant_item` omitted scenario modules,
    /// `passive_dialogue` CBMs, and wave-supported CBMs, and `enable_surgery`
    /// kept `scenario_start` disabled for surgery operations.
    /// How: Carry each CBM in a trained Autodoc clinic on `Wave::CURRENT`,
    /// verify `implant_item`, `surgery_preview`, `install_bionic`, post-install
    /// activation/use (including `bio_electrosense`'s linked voltmeter without
    /// unimplemented `bio_electrosense_bscanner`), and `restore_snapshot`.
    #[test]
    fn scenario_cbms_install_and_operate_via_surgery() -> Result<()> {
        let scenario_ids = [
            "bio_shotgun",
            "bio_adrenaline",
            "bio_alarm",
            "bio_remote",
            "bio_shock",
            "bio_electrosense",
            "bio_blood_anal",
            "bio_reactoroverride",
            "afs_bio_dopamine_stimulators",
            "bio_soporific",
            "bio_shock_absorber",
            "bio_memory",
            "bio_synaptic_regen",
            "bio_face_mask",
        ];
        let wave_ids = [
            "bio_laser",
            "bio_ads",
            "bio_ears",
            "bio_sunglasses",
            "bio_ups",
            "bio_lockpick",
            "bio_fingerhack",
            "bio_eye_optic",
            "bio_power_armor_interface",
            "bio_infolink",
            "bio_minirose",
        ];
        for id in scenario_ids.into_iter().chain(wave_ids) {
            let start = || -> Result<(World<'static>, u64)> {
                let mut w = surgical_clinic(
                    Wave::CURRENT,
                    &["bio_power_storage", "bio_painkiller"],
                    false,
                    &[],
                )?;
                let item = w.give_starting_item(data().item_kind(id).unwrap())?;
                Ok((w, item))
            };
            let (mut w, item) = start()?;
            let bionic = w
                .implant_item(item)
                .unwrap_or_else(|| panic!("expected implant_item to accept {id}"));
            assert_eq!(bionic.id, id);
            assert!(
                w.surgery_preview(id, false)?.compatible,
                "expected surgery_preview compatible for {id}"
            );
            assert!(w.install_bionic(item)?, "install interrupted for {id}");
            assert!(w.has_bionic(id), "expected {id} installed");
            assert!(w.instance(item).is_none(), "expected {id} item consumed");

            match id {
                "bio_shotgun" => {
                    assert!(w.bionic_switchable(bionic));
                    w.set_bionic(id, true)?;
                    assert!(w.implant_weapon().is_some());
                }
                "bio_adrenaline" => {
                    assert_eq!(w.bionic_use(id), Some(super::super::BionicAim::None));
                    w.use_bionic(id, None)?;
                    assert!(w.native_modifier_active("adrenaline"));
                }
                "bio_alarm" | "bio_shock" => {
                    assert!(w.bionic_switchable(bionic));
                    w.set_bionic(id, true)?;
                    assert!(w.bionic_active(id));
                }
                "bio_remote" => {
                    assert!(w.bionic_switchable(bionic));
                }
                "bio_electrosense" => {
                    assert!(w.bionic_switchable(bionic));
                    assert!(w.has_bionic("bio_electrosense_voltmeter"));
                    assert!(!w.has_bionic("bio_electrosense_bscanner"));
                    w.set_bionic(id, true)?;
                    assert!(w.bionic_active(id));
                }
                "bio_blood_anal" => {
                    assert!(w.has_blood_analyzer());
                    assert!(w.bionic_runs(bionic));
                    w.analyze_blood_implant()?;
                }
                "bio_ears" => {
                    assert!(w.has_bionic("bio_earplugs"));
                }
                "bio_sunglasses" => {
                    assert!(w.has_bionic("bio_blindfold"));
                }
                _ => {}
            }

            let saved = serde_json::to_value(w.snapshot()?)?;
            let (mut fresh, _) = start()?;
            fresh.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
            assert_eq!(saved, serde_json::to_value(fresh.snapshot()?)?, "{id}");

            if id == "bio_electrosense" {
                assert!(w.uninstall_bionic("bio_electrosense_voltmeter").is_err());
                assert!(w.uninstall_bionic(id)?.unwrap().success);
                assert!(!w.has_bionic(id));
                assert!(!w.has_bionic("bio_electrosense_voltmeter"));
            }
        }
        Ok(())
    }

    /// What: Removing starting scenario CBMs (`bio_shotgun`, `bio_adrenaline`,
    /// `bio_face_mask`, `bio_electrosense`) from a BN scenario-start character
    /// produces a carried CBM item that can be reinstalled via `0I` surgery
    /// when `INFRESIST` allows nonsterile installs, and remains blocked without
    /// `INFRESIST` until sterilized.
    /// Why: Issue #674 step 4 — removing already-working starting CBMs in a BN
    /// scenario start left them permanently unreinstallable.
    /// How: Start with `enable_starting_surgery` and `INFRESIST`, uninstall
    /// each CBM, pick up the recovered item, reinstall via `install_bionic`,
    /// and verify snapshot round-trip; separately check nonsterile rejection
    /// without `INFRESIST`.
    #[test]
    fn scenario_start_removed_cbms_can_be_reinstalled_via_surgery() -> Result<()> {
        let initial = &[
            "bio_power_storage",
            "bio_painkiller",
            "bio_shotgun",
            "bio_adrenaline",
            "bio_face_mask",
            "bio_electrosense",
            "bio_electrosense_voltmeter",
        ];
        for id in [
            "bio_shotgun",
            "bio_adrenaline",
            "bio_face_mask",
            "bio_electrosense",
        ] {
            let start = || surgical_clinic(Wave::CURRENT, initial, true, &["INFRESIST"]);
            let mut w = start()?;
            let removed = w.uninstall_bionic(id)?.unwrap();
            assert!(removed.success, "expected removal of {id} to succeed");
            assert!(!w.has_bionic(id));
            let recovered = removed.recovered.unwrap();
            assert!(matches!(
                w.apply(crate::Action::Pickup(recovered)),
                crate::Outcome::PickedUp(_)
            ));
            assert!(w.nonsterile_cbm(recovered));
            let bionic = w
                .implant_item(recovered)
                .unwrap_or_else(|| panic!("expected reinstallable {id} with INFRESIST"));
            assert_eq!(bionic.id, id);
            assert!(w.install_bionic(recovered)?);
            assert!(w.has_bionic(id));
            let saved = serde_json::to_value(w.snapshot()?)?;
            let mut fresh = start()?;
            fresh.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
            assert_eq!(saved, serde_json::to_value(fresh.snapshot()?)?, "{id}");
        }

        // Without INFRESIST, a recovered nonsterile scenario CBM stays blocked.
        let mut plain = surgical_clinic(Wave::CURRENT, initial, true, &[])?;
        let removed = plain.uninstall_bionic("bio_shotgun")?.unwrap();
        assert!(removed.success);
        let recovered = removed.recovered.unwrap();
        assert!(matches!(
            plain.apply(crate::Action::Pickup(recovered)),
            crate::Outcome::PickedUp(_)
        ));
        assert!(plain.implant_item(recovered).is_none());
        assert!(plain.install_bionic(recovered).is_err());
        Ok(())
    }

    /// What: Truly unimplemented CBMs stay rejected by `implant_item` and
    /// `install_bionic`; pre-gate (`0.284.0`) saves preserve prior rejection;
    /// surgical worlds without `implant_rules()` still reject scenario modules;
    /// and forging a scenario CBM into a snapshot without surgery is refused.
    /// Why: Issue #674 — only implemented CBMs should become installable, and
    /// older replays and checkpoint integrity must remain intact.
    /// How: Check every unimplemented CBM on `Wave::CURRENT`, check the six
    /// headline scenario CBMs on `0.284.0` and on the base catalog without
    /// `enable_implant_rules()`, and mutate a snapshot's `installed` map.
    #[test]
    fn unimplemented_cbms_and_pre_gate_waves_remain_rejected() -> Result<()> {
        let unimplemented = [
            "afs_bio_linguistic_coprocessor",
            "afs_bio_missiles",
            "bio_blaster",
            "bio_emp",
            "bio_emp_armgun",
            "bio_furnace",
            "bio_heat_absorb",
            "bio_membrane",
            "bio_meteorologist",
            "bio_ods",
            "bio_perpetual_test",
            "bio_portal_tap",
            "bio_resonator",
            "bio_scent_vision",
            "bio_watch",
            "bio_wings",
            "debug_bio_fuel_cell",
        ];
        for starter in [false, true] {
            let mut w = surgical_clinic(
                Wave::CURRENT,
                &["bio_power_storage", "bio_painkiller"],
                starter,
                &[],
            )?;
            for id in unimplemented {
                let item = w.give_starting_item(data().item_kind(id).unwrap())?;
                assert!(
                    w.implant_item(item).is_none(),
                    "unimplemented {id} accepted (starter={starter})"
                );
                assert!(
                    w.install_bionic(item).is_err(),
                    "unimplemented {id} installed (starter={starter})"
                );
            }
        }

        // Pre-gate wave 0.284.0 keeps legacy `implant_item` rejection so older replays stay stable.
        let pre_gate = Wave::of_release("0.284.0").unwrap();
        let headline = [
            "bio_shotgun",
            "bio_adrenaline",
            "bio_alarm",
            "bio_remote",
            "bio_shock",
            "bio_electrosense",
            "bio_face_mask",
        ];
        for starter in [false, true] {
            let mut old = surgical_clinic(pre_gate, &["bio_power_storage"], starter, &[])?;
            for id in headline {
                let item = old.give_starting_item(data().item_kind(id).unwrap())?;
                assert!(
                    old.implant_item(item).is_none(),
                    "pre-gate 0.284.0 unexpectedly accepted {id} (starter={starter})"
                );
            }
        }

        // Surgical worlds without `implant_rules()` (`--surgery-kit`) still reject scenario modules.
        let plain = crate::catalog::checkout::data();
        let map: MapSpec = serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"}))?;
        let mut no_rules = World::new(map.build(plain)?, Point { x: 0, y: 0 })?;
        no_rules.enable_wave(Wave::CURRENT)?;
        no_rules.set_survivor(Survivor::new(plain))?;
        no_rules.enable_injuries()?;
        no_rules.enable_combat()?;
        no_rules.enable_surgery(&["bio_power_storage"], 100_000, 20)?;
        for id in [
            "bio_shotgun",
            "bio_adrenaline",
            "bio_alarm",
            "bio_remote",
            "bio_shock",
            "bio_electrosense",
        ] {
            let item = no_rules.give_starting_item(plain.item_kind(id).unwrap())?;
            assert!(
                no_rules.implant_item(item).is_none(),
                "without implant_rules, {id} should remain rejected"
            );
        }

        // Forging a scenario CBM into a snapshot without a surgery event must still fail restore.
        let start = || surgical_clinic(Wave::CURRENT, &["bio_power_storage"], false, &[]);
        let w = start()?;
        let mut forged = serde_json::to_value(w.snapshot()?)?;
        forged["bionics"]["installed"]["bio_shotgun"] = json!(1);
        assert!(start()?
            .restore_snapshot(&serde_json::from_value(forged)?, |_| unreachable!())
            .is_err());
        Ok(())
    }
}
