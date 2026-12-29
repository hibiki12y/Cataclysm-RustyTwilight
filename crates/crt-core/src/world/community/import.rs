//! Give each saved BN resident a local template matching its real identity.
//! The normal snapshot checks then validate name, faction, strength, mission
//! chain, stock and credit without changing templates in other campaigns.
use super::super::bn_save::Journal;
use super::super::gates;
use super::{CommunityCatalog, Duty, Goal, NpcTemplate, Profile, QuestStatus, World};
use crate::{character::StartingItem, fingerprint::Fingerprint, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Resident {
    pub id: i32,
    pub position: Point,
    pub name: String,
    pub class: String,
    pub faction: String,
    pub chat: String,
    pub strength: u16,
    pub health: [u16; 2],
    pub hostile: bool,
    pub follows: bool,
    pub stock: BTreeMap<String, u16>,
    pub job: Option<(String, Option<u32>)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<ResidentState>,
}

/// BN step_complete(1) is durable. A geographic objective must still
/// match the avatar's live absolute overmap tile when speaking to the giver.
#[derive(Clone, Debug, Serialize)]
pub(in crate::world) enum NativeReport {
    Step,
    Near([i32; 3]),
    Tile([i32; 3]),
    Visit {
        terrain: Option<String>,
        tiles: std::collections::BTreeSet<[i32; 3]>,
    },
    Target(super::NativeTarget),
}

impl NativeReport {
    pub(in crate::world) fn at(&self, [x, y, z]: [i32; 3]) -> bool {
        let here = [x.div_euclid(24), y.div_euclid(24), z];
        match self {
            Self::Step => true,
            // BN's default rl_dist rounds Euclidean distance. The two-axis
            // diagonal rounds to one, the three-axis diagonal to two.
            Self::Near(p) => {
                p.iter()
                    .copied()
                    .zip(here)
                    .map(|(a, b)| a.abs_diff(b).min(2).pow(2))
                    .sum::<u32>()
                    <= 2
            }
            Self::Tile(p) => *p == here,
            Self::Visit { tiles, .. } => tiles.contains(&here),
            Self::Target(_) => false,
        }
    }
}

impl World<'_> {
    pub(super) fn native_report_ready(&self, giver: u32) -> bool {
        let Some(uid) = self
            .npc(giver)
            .and_then(|n| n.quest.as_ref())
            .and_then(|q| q.native_uid)
        else {
            return false;
        };
        if let Some(target) = self.target(uid) {
            return self.native_ready(uid, target);
        }
        self.community
            .as_ref()
            .and_then(|c| c.data.0.native_reports.get(&uid))
            .zip(self.map().absolute_position(self.player()))
            .is_some_and(|(proof, at)| proof.at(at))
    }

    pub(in crate::world) fn enable_bn_residents(
        &mut self,
        rows: &[Resident],
        journal: Option<&Journal>,
        save: &crate::BnSave,
    ) -> Result<()> {
        let catalog = self.map.catalog();
        let mut rules = (*catalog.community_catalog()?.standard().0).clone();
        rules.native_provision = save.includes_native_provision();
        rules.native_tracker_destinations = save.native_tracker_destinations();
        rules.native_horde_destinations = save.native_horde_destinations();
        rules.native_animals = save.includes_native_animals();
        rules.native_animal_destinations = save.native_animal_destinations();
        if let Some(j) = journal {
            for (uid, id, proof) in j.check_catalog(catalog, save)? {
                rules
                    .missions
                    .get_mut(id)
                    .context("unknown imported mission")?
                    .goal = Goal::NativeReport;
                rules.native_reports.insert(uid, proof);
            }
            // BN talk_function::leave gives a former companion a faction
            // cloned from no_faction. Require both the named resident and
            // their own standing in master.gsav before creating a local rule.
            if save.includes_native_mission_world() {
                for row in rows {
                    if row.faction.strip_prefix("solo_") == Some(row.name.as_str())
                        && j.factions().contains_key(&row.faction)
                        && !rules.factions.contains_key(&row.faction)
                    {
                        let mut solo = rules
                            .factions
                            .get("no_faction")
                            .context("missing BN independent faction")?
                            .clone();
                        solo.name.clone_from(&row.name);
                        rules.factions.insert(row.faction.clone(), solo);
                    }
                }
            }
            for (id, standing) in j.factions() {
                if let Some(f) = rules.factions.get_mut(id) {
                    f.likes = standing.likes;
                    f.respect = standing.respect;
                    if let Some(power) = standing.power {
                        f.power = power;
                    }
                }
            }
        }
        for row in rows {
            let key = format!("bn_resident_{}", row.id);
            let mut class = rules
                .classes
                .get(&row.class)
                .context("unknown BN NPC class")?
                .clone();
            let shop_class = class.shop.is_some();
            // Earlier imports sold only the goods of the save.
            if !save.in_wave(super::super::gates::NPC_TRADE_RESTOCK) {
                class.shop = None;
            }
            let instructor = row
                .state
                .as_ref()
                .and_then(|s| s.instructor.clone())
                .unwrap_or_default();
            ensure!(
                instructor
                    .spells
                    .iter()
                    .all(|(id, &xp)| catalog.spell_teachers_enabled()
                        && catalog.spell(id).is_some_and(|s| s.supported()
                            && s.rules.is_some()
                            && xp <= crate::world::magic::experience_limit(s))),
                "invalid resident spell book"
            );
            class.instructor = super::events::tuition::Instructor::Saved(instructor);
            let state = row.state.as_ref();
            let styles = state.map_or(&[][..], |s| s.styles.as_slice());
            ensure!(
                styles.iter().all(|id| catalog.martial_style(id).is_some()),
                "missing resident martial art"
            );
            class.teacher = super::teachers::Teacher::saved(
                state.map(|s| s.skills.clone()).unwrap_or_default(),
                styles.to_vec(),
            );
            class.strength = [i16::try_from(row.strength)? - 8; 2];
            // No release before the gate wrote it. An import that is read
            // now and then played by older rules keeps it unused.
            let saved = state.and_then(|s| s.dexterity);
            if let Some(value) = saved.filter(|_| save.in_wave(crate::gates::COMBAT_LINE_OF_FIRE)) {
                class.dexterity = super::defense::Dexterity::Saved(value);
            }
            let saved = state.and_then(|s| s.bravery);
            class.bravery = saved.filter(|_| save.in_wave(crate::gates::NPC_COMBAT_THREAT));
            ensure!(
                rules.classes.insert(key.clone(), class).is_none()
                    && rules.factions.contains_key(&row.faction),
                "invalid BN NPC class or faction"
            );
            if let Some((id, remaining)) = &row.job {
                let job = rules
                    .missions
                    .get_mut(id)
                    .context("unknown assigned BN mission")?;
                ensure!(
                    job.goal != Goal::Unsupported,
                    "unsupported BN mission goal {id}"
                );
                match (job.deadline_days, remaining) {
                    (Some([_, high]), Some(seconds)) => {
                        ensure!(
                            u64::from(*seconds) <= u64::from(high) * 86400,
                            "invalid BN mission duration"
                        );
                        // An accepted BN job may have less than its original
                        // minimum duration left at the start of the CRT clock.
                        job.deadline_days = Some([0, high]);
                    }
                    (None, None) => {}
                    _ => anyhow::bail!("inconsistent BN mission deadline"),
                }
            }
            let template = NpcTemplate {
                id: key.clone(),
                name: row.name.clone(),
                class: key.clone(),
                chat: row.chat.clone(),
                faction: row.faction.clone(),
                hostile: row.hostile,
                mission: row.job.as_ref().map(|(id, _)| id.clone()),
                shopkeeper: row
                    .state
                    .as_ref()
                    .and_then(|s| s.instructor.as_ref())
                    .is_some_and(|r| r.shopkeeper),
                shop_class,
            };
            ensure!(
                rules.templates.insert(key, template).is_none(),
                "duplicate BN NPC template"
            );
        }
        let mut hash = Fingerprint::new();
        hash.record(&(&rules, rows))?;
        if let Some(j) = journal {
            hash.record(j)?;
        }
        rules.hash = hash.finish();
        self.enable_community(&CommunityCatalog(Arc::new(rules)))
    }
}

/// Imported metadata resolved from `master.gsav` for one BN resident.
pub(super) struct ImportedMeta {
    pub contact: Option<super::NativeContact>,
    pub quests: Vec<super::Quest>,
    pub has_dialogue_vars: bool,
    pub legacy_ally: bool,
}

impl World<'_> {
    pub(super) fn place_one_bn_resident(
        &mut self,
        row: &Resident,
        zone: &str,
        at: Point,
        meta: ImportedMeta,
        allow_follow: bool,
        seed: u64,
    ) -> Result<u32> {
        ensure!(
            row.stock.keys().all(|id| self.trade_base(id).is_some()),
            "invalid BN NPC stock"
        );
        let id = self.spawn_npc_on(
            &format!("bn_resident_{}", row.id),
            at,
            seed,
            zone.to_owned(),
        )?;
        if let Some(state) = &row.state {
            self.install_resident(id, state)?;
        }
        let npc = self.npc_mut(id);
        npc.native_contact = meta.contact;
        let mut jobs = meta.quests.into_iter();
        npc.quest = jobs.next();
        npc.other_quests = jobs.collect();
        self.apply_imported_dialogue(id, &row.chat, meta.has_dialogue_vars);
        let npc = self.npc_mut(id);
        npc.stock = row.stock.clone();
        npc.hp = (u32::from(npc.max_hp()) * u32::from(row.health[0]))
            .div_ceil(u32::from(row.health[1])) as u16;
        if allow_follow && row.follows && !npc.hostile {
            npc.duty = Duty::Follow;
        }
        if let Some((_, remaining)) = row.job {
            let job = npc.quest.as_mut().context("missing BN assignment")?;
            job.status = QuestStatus::Active;
            job.accepted_at = Some(0);
            job.deadline = remaining.map(|t| u64::from(t) * u64::from(MOVES_PER_TURN));
        }
        // Last, because health per part replaces the torso ratio above.
        if let Some(state) = &row.state {
            self.install_body(id, state, !allow_follow)?;
        }
        // Last, because the duty and the health decide who gets goods.
        // BN gives an ally nothing. A companion of an old save is not in
        // the ally list yet, so it keeps its goods for a whole delay.
        let due = self.npc(id).and_then(|n| n.profile()?.restock);
        let due = due.or(meta.legacy_ally.then_some(u64::MAX));
        self.resume_shop(id, due);
        Ok(id)
    }

    pub(in crate::world) fn place_bn_residents(
        &mut self,
        rows: &[Resident],
        journal: Option<&Journal>,
    ) -> Result<()> {
        let zone = self.active_zone().to_owned();
        let seed = self.combat.0;
        for row in rows {
            let meta = ImportedMeta {
                contact: journal.map(|j| j.relationship(row.id)),
                quests: journal.map(|j| j.quests(row.id)).unwrap_or_default(),
                has_dialogue_vars: journal.is_some_and(|j| j.has_dialogue_vars(row.id)),
                legacy_ally: journal.is_some_and(|j| j.legacy_ally(row.id)),
            };
            self.place_one_bn_resident(row, &zone, row.position, meta, true, seed)?;
        }
        if self.in_wave(gates::NPC_DIALOGUE_PROGRESS) {
            self.hand_over_variables();
        }
        Ok(())
    }
}

/// Serialized native baseline. Gear is issued into the shared physical id
/// space exactly once. Whole items listed for sale are absent from these lists.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct ResidentState {
    #[serde(default, skip_serializing_if = "super::is_zero")]
    pub webbed: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub web_walker: bool,
    pub stored_kcal: i32,
    pub stomach_kcal: i32,
    pub thirst: i32,
    pub fatigue: i32,
    pub sleep_deprivation: i32,
    pub health: i32,
    pub stimulant: i32,
    pub owed: i32,
    /// BN `dex_max`. Earlier imports have none and roll it from the class.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dexterity: Option<u8>,
    /// BN `personality.bravery`, a signed char.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bravery: Option<i8>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skills: BTreeMap<String, u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructor: Option<InstructorRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<String>,
    pub weapon: Vec<StartingItem>,
    pub worn: Vec<StartingItem>,
    pub carried: Vec<StartingItem>,
    /// Seconds left of the BN effects `npc_run_away` and `npc_fire_bad`, for
    /// the combat AI of residents.
    #[serde(default, skip_serializing_if = "super::is_zero")]
    pub flee_seconds: u8,
    #[serde(default, skip_serializing_if = "super::is_zero")]
    pub fire_seconds: u8,
    /// Imported BN `recoil` stored as `aimed` (3_000_000 - round(1000 * recoil)).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recoil: Option<u32>,
    /// Health per body part, effects, implants, mutations and orders. See
    /// `body.rs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Box<Profile>>,
}
/// Optional native teaching data. Omit it entirely when the source lacks
/// these fields so that re-encoding an older BN import keeps its fingerprint.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::world) struct InstructorRecord {
    #[serde(skip_serializing_if = "super::is_zero")]
    pub aggression: i16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intelligence: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub perception: Option<u8>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub exercise: BTreeMap<String, u32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub spells: BTreeMap<String, u32>,
    #[serde(skip_serializing_if = "super::is_zero")]
    pub asked_until: u64,
    /// The personality of BN, which only the credit of a trade reads.
    #[serde(skip_serializing_if = "super::is_zero")]
    pub altruism: i8,
    /// The BN mission number is SHOPKEEP.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shopkeeper: bool,
}

impl ResidentState {
    pub(in crate::world) fn validate(&self) -> Result<()> {
        ensure!(
            self.instructor.as_ref().map_or(true, |record| {
                i8::try_from(record.aggression).is_ok()
                    && *record != InstructorRecord::default()
                    && (record.asked_until == u64::MAX
                        || (record.asked_until % u64::from(MOVES_PER_TURN) == 0
                            && record.asked_until / u64::from(MOVES_PER_TURN) <= i32::MAX as u64))
                    && record.spells.len() <= 4096
                    && record.spells.iter().all(|(id, &xp)| {
                        !id.trim().is_empty()
                            && id.len() <= 256
                            && !id.chars().any(char::is_control)
                            && xp <= i32::MAX as u32
                    })
                    && record.exercise.len() <= 4096
                    && record.exercise.iter().all(|(id, points)| {
                        let level = self.skills.get(id).copied().unwrap_or(0);
                        !id.is_empty()
                            && id.len() <= 128
                            && !id.chars().any(char::is_control)
                            && *points > 0
                            && *points < 100 * (1 + u32::from(level)).pow(2)
                    })
            }) && self.webbed <= 3
                && self.flee_seconds <= 10
                && self.fire_seconds <= 5
                && self.recoil.map_or(true, |a| a <= 3_000_000)
                && (1..=17500).contains(&self.stored_kcal)
                && (0..=1_000_000).contains(&self.stomach_kcal)
                && (-100..1200).contains(&self.thirst)
                && (0..=1_000_000).contains(&self.fatigue)
                && (0..=8640).contains(&self.sleep_deprivation)
                && (-200..=200).contains(&self.health)
                && (-200..=250).contains(&self.stimulant)
                && self.weapon.len() <= 1
                && self.styles.len() <= 4096
                && self
                    .styles
                    .iter()
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    == self.styles.len()
                && self
                    .styles
                    .iter()
                    .all(|id| !matches!(id.as_str(), "style_none" | "style_kicks"))
                && self.skills.len() <= 4096
                && self.skills.iter().all(|(id, level)| {
                    !id.is_empty()
                        && id.len() <= 128
                        && !id.chars().any(char::is_control)
                        && *level > 0
                }),
            "invalid imported BN resident state"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NpcGear {
    pub weapon: Option<u64>,
    pub worn: Vec<u64>,
    pub carried: Vec<u64>,
}

impl NpcGear {
    pub fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.weapon
            .into_iter()
            .chain(self.worn.iter().chain(&self.carried).copied())
    }
}

impl World<'_> {
    fn install_body(&mut self, id: u32, state: &ResidentState, distant: bool) -> Result<()> {
        if let Some(aimed) = state.recoil.filter(|&a| a > 0) {
            if self.in_wave(gates::NPC_COMBAT_SHOOTING) {
                let held = self.npc(id).and_then(|n| n.gear.as_ref()?.weapon);
                if held.is_some_and(|wid| self.cargo_gun(wid).is_some()) {
                    let recoil = f64::from(3_000_000_u32.saturating_sub(aimed)) / 1000.0;
                    self.set_resident_recoil(id, recoil);
                }
            }
        }
        if state.profile.is_none() && state.flee_seconds == 0 && state.fire_seconds == 0 {
            return Ok(());
        }
        ensure!(
            self.in_wave(gates::NPC_IMPORTED_BODY_IMPORT),
            "resident state needs a new game with its rules"
        );
        if let Some(profile) = &state.profile {
            if distant {
                self.install_distant_profile(id, profile.as_ref().clone())?;
            } else {
                self.install_profile(id, profile.as_ref().clone())?;
            }
        }
        self.import_resident_combat(id, state.flee_seconds, state.fire_seconds);
        Ok(())
    }

    fn install_resident(&mut self, id: u32, state: &ResidentState) -> Result<()> {
        if state.webbed > 0 || state.web_walker {
            self.community
                .as_mut()
                .expect("enabled")
                .imported_webs
                .push((id, state.webbed, state.web_walker));
        }
        let mut gear = NpcGear::default();
        let mut equip = |items: &[StartingItem], worn: bool| -> Result<()> {
            for item in items {
                let mut ids = self
                    .place_bn_stack(self.player(), std::slice::from_ref(item))?
                    .into_iter();
                let first = ids.next().context("missing BN equipment")?;
                if worn {
                    gear.worn.push(first);
                } else {
                    gear.weapon = Some(first);
                }
                gear.carried.extend(ids);
            }
            Ok(())
        };
        equip(&state.weapon, false)?;
        equip(&state.worn, true)?;
        gear.carried
            .extend(self.place_bn_stack(self.player(), &state.carried)?);
        for item in gear.ids() {
            if gear.weapon == Some(item) && self.holds_standing_drink(item) {
                self.shelve_upright(item);
            } else {
                self.store_cargo(item)?;
            }
        }
        let npc = self.npc_mut(id);
        if gear.ids().next().is_some() {
            npc.gear = Some(gear);
        }
        npc.credit = state.owed.max(0) as u32;
        npc.debt = state.owed.min(0).unsigned_abs();
        let needs = &mut npc.needs;
        needs.stored_kcal = state.stored_kcal;
        needs.stomach_kcal = state.stomach_kcal;
        needs.hunger = (needs.healthy_kcal - needs.stored_kcal - needs.stomach_kcal).max(0);
        needs.thirst = state.thirst;
        needs.fatigue = state.fatigue;
        needs.sleep_deprivation = state.sleep_deprivation;
        needs.health = state.health;
        needs.stimulant = state.stimulant;
        needs.validate(npc.hp)
    }

    pub(super) fn release_resident_gear(&mut self, id: u32) {
        let npc = self.npc_mut(id);
        npc.webbed = 0;
        npc.features.orders = None;
        npc.features.kit = None;
        npc.features.armor_order = None;
        npc.features.bile = None;
        npc.features.combat = None;
        npc.features.fetched = None;
        npc.features.survival = None;
        let gear = npc.gear.take();
        let (zone, position) = (npc.zone.clone(), npc.position);
        let stored = gear.iter().flat_map(NpcGear::ids);
        #[cfg(feature = "lua")]
        let stored = stored.chain(npc.rpg.as_mut().and_then(|r| r.interface.take()));
        let stored: Vec<u64> = stored.collect();
        self.bequeath(id, &stored);
        self.drop_stored_items(&zone, position, stored.into_iter());
    }
}
