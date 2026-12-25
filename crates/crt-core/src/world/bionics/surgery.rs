//! Autodoc operations take twenty minutes per difficulty. An unsuccessful
//! installation still attaches the module, while a failed removal leaves it
//! in place. The history lets a fresh campaign verify changes to initial CBMs.
use super::{Bionic, Bionics, Catalog, World, MOVES_PER_TURN};
use crate::{random::Random, BodyPart, Direction, InjuryKind};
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
        self.sterilized.clear();
        self.narcosis = false;
    }

    /// Start a fresh surgery history segment when re-entering an already-exchanged body.
    pub(super) fn clear_history(&mut self) {
        self.history.clear();
    }

    pub(super) fn new(world: &World, intelligence: u8) -> Result<Self> {
        Ok(Self {
            rules: world.map.catalog().surgery_hash()?,
            intelligence,
            rolls: Random(world.combat.0 ^ 0x7375_7267_6572_7921),
            discharge: Random(world.combat.0 ^ 0x6469_7363_6861_7267),
            history: Vec::new(),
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
            self.rules == ops.rules && self.intelligence == ops.intelligence,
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
    /// Check the complete resulting configuration, including dependencies
    /// of other installed devices. Clamp storage only after a real removal.
    fn change_module(&mut self, data: &Catalog, id: &str, remove: bool) -> Result<()> {
        let b = data.bionic(id).context("unknown CBM")?;
        let included: Vec<_> = if data.added_bionic(b, self.wave).is_some() {
            b.extras.included_bionics.clone()
        } else {
            Vec::new()
        };
        if remove {
            ensure!(b.can_uninstall != Some(false), "permanent CBM");
            ensure!(
                !self.installed.keys().any(|other| {
                    data.bionic(other).is_some_and(|o| {
                        data.added_bionic(o, self.wave).is_some()
                            && o.extras.included_bionics.iter().any(|i| i == id)
                    })
                }),
                "part of another implant"
            );
            let n = self.installed.get_mut(id).context("missing implant")?;
            *n -= 1;
            if *n == 0 {
                self.installed.remove(id);
                self.active.remove(id);
                if let Some(devices) = self.devices.as_mut() {
                    devices.remove(b);
                }
                for other in &included {
                    self.installed.remove(other);
                    self.active.remove(other);
                    if let (Some(devices), Some(o)) = (self.devices.as_mut(), data.bionic(other)) {
                        devices.remove(o);
                    }
                }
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
    pub fn implant_item(&self, id: u64) -> Option<&'a Bionic> {
        let it = self.instance(id)?;
        let def = self.item_definition(it.kind)?;
        if it.position.is_some()
            || it.equipped
            || def.kind != "BIONIC_ITEM"
            || self.nonsterile_cbm(id)
            || self.in_wave(crate::world::gates::ITEMS_DISSECTION) && self.has_bionic_fault(id)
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
        data.bionic(name).filter(|b| {
            (data.bionic_support(b, self.wave())
                || self.parasites_enabled() && b.food_parasite_immune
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
                && (removal || self.cbm_slots_fit(id))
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
        next.set_narcosis(p.anesthesia > 0);
        next.advance_activity(p.moves)?;
        next.set_narcosis(false);
        if next.hp == 0
            || next.elapsed_moves - start != u64::from(p.moves)
            || next.damage_taken > 0
            || next.blocked_damage > 0
            || p.station && !next.at_autodoc()
            || p.assistant.is_some() && p.assistant != next.surgery_assistant()
            || item.is_some_and(|id| next.implant_item(id).is_none())
        {
            *self = next;
            return Ok(None);
        }
        let mut remaining = p.anesthesia;
        for (kit, n) in next.anesthetic_kits().collect::<Vec<_>>() {
            if remaining == 0 {
                break;
            }
            let used = n.min(remaining);
            next.spend_tool_charges(kit, used);
            remaining -= used;
        }
        ensure!(remaining == 0, "missing anesthesia");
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
            next.surgical_damage(b, lo, hi);
            r.damage = next.damage_taken;
        }
        if self.implant_weapon() != next.implant_weapon() {
            next.clear_weapon_attack();
        }
        if r.removal && r.success && !next.bionic_active("bio_cqb") {
            next.drop_cqb_style();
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
            if next.in_wave(crate::world::gates::ITEMS_DISSECTION)
                && !b.flags.contains("BIONIC_FAULTY")
            {
                next.update_item_state(recovered, |s| {
                    s.faults.insert("fault_bionic_salvaged".into());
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
                self.surgery_infection(part);
                n = hp * 4 / 5;
            }
            self.receive_unshielded(part, n, InjuryKind::Cut);
        }
    }
}
