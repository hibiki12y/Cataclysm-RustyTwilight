//! Handing over control to a companion (BN `NPC_CHAT_CONTROL`,
//! `avatar::control_npc`). Bodies stay what they are: the player moves into
//! the companion's body and the companion's record takes the old one. The
//! world holds a survivor and the roster holds residents, so the two exchange
//! their data and each keeps its own format.
//!
//! # What happens to every field
//!
//! **Survivor** (the fields of `World` that describe one character):
//!
//! | field | decision |
//! |---|---|
//! | player (position), hp | exchanged |
//! | survivor.strength, .dexterity, .melee | exchanged |
//! | survivor.stamina | body (no counterpart) |
//! | training: skill levels, attributes | exchanged |
//! | training: practice, focus, morale, ledger, rust | body |
//! | needs: stores, stomach, thirst, fatigue, sleep debt, health, stimulant | exchanged |
//! | needs: disease, parasites, symptoms, sleep state | body |
//! | injuries: part health, fractures, bleeding, pain, dressings | exchanged |
//! | injuries: bites, infections, natural healing marks | body |
//! | carried, worn and wielded items, splints | exchanged |
//! | wearing order, shield side, chosen attack | body |
//! | mutations, bionics, magic, martial arts, vitamins | body |
//! | body temperature, wetness, radiation, smoke, poison | body |
//! | addictions, diet, smoking, dreams, healing moods, perks | body |
//! | running, peek, action feedback | cleared (BN cancels the activity) |
//! | alarm clock, pickup settings, zones, kills, map, senses | player |
//! | mounts, vehicle seat, grab, swimming, unfinished activity | must end first |
//! | imported effects, weapons of implants, Lua traits | cannot be exchanged |
//!
//! Spells leave what they did to the world (summons, altered ground) where it
//! is.
//!
//! **Resident** ([`Npc`] and its features):
//!
//! | field | decision |
//! |---|---|
//! | position, hp, strength, needs, gear | exchanged |
//! | profile.parts, bleeding, survival pain and dressings | exchanged |
//! | dexterity, skills and styles of the class | exchanged (see [`Stand`]) |
//! | profile.mutations | exchanged as traits |
//! | profile.implants, webbed | cannot be exchanged |
//! | id, template, faction, hostile, field role, zone | stays with the record |
//! | quests, completed, contact, credit, debt, talk, grudge, restock | stays |
//! | stock | kept aside, so that the old body does not sell or eat it |
//! | name | the old body is shown as the survivor |
//! | duty | the old body follows |
//! | orders, labor | cancelled (BN cancels the activity) |
//! | other effects, rules, post, errand, combat, bile, defense | stays |
//! | kills | stays with the record and adds up |
//! | food_kcal, water, moves | record |
//!
//! Whatever has no counterpart is saved: the survivor's side in
//! [`Control::own`] or [`Stand::body`], the resident's in
//! [`Control::original`].

use super::super::consumption::history::History;
use super::super::features::subsystem::Subsystem;
use super::super::gates;
use super::super::items::Outfit;
use super::features::{Case, Feature};
use super::{Duty, Npc, NpcGear, World};
use crate::character::Training;
use crate::{BodyPart, Survivor, MOVES_PER_TURN};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The name of the body that the player left.
const LEFT_BODY: &str = "Survivor";

/// What one body has in the format of the survivor.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Body {
    survivor: Survivor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    training: Option<Training>,
    needs: super::super::Needs,
    injuries: super::super::Injuries,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_speed: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vitamins: Option<super::super::vitamins::Vitamins>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    arts: Option<super::super::martial::Arts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mutations: Option<super::super::mutations::Mutations>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bionics: Option<super::super::bionics::Bionics>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    magic: Option<super::super::magic::Magic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    climate: Option<crate::Exposure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    addictions: Option<Box<super::super::addiction::Addictions>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    diet: Option<Box<History>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    smoke: Option<Box<super::super::consumption::Smoke>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dream: Option<Box<super::super::dreams::LastDream>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    heals: Option<Box<super::super::mood::Heals>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    perks: Option<Box<super::super::perks::Perks>>,
    outfit: Outfit,
}

/// What a resident keeps of a body that has been the player's or that the
/// player has been in. Such a resident no longer follows from the start of
/// the game, so a load does not compare it with that.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Stand {
    dexterity: u8,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    skills: BTreeMap<String, u8>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    styles: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<Box<Body>>,
}

impl PartialEq for Stand {
    fn eq(&self, other: &Self) -> bool {
        same(self, other)
    }
}
impl Eq for Stand {}

/// Present while the player is in a companion's body.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Control {
    /// The resident whose record holds the player's old body.
    slot: u32,
    /// The old body as it was at the handover.
    own: Box<Body>,
    /// The companion's record as it was at the handover.
    original: Box<Npc>,
    /// The record that took the old body, as the handover wrote it.
    placed: Box<Npc>,
    /// The companion's body as the survivor received it.
    given: Box<Body>,
}

/// Identity and active stats of the companion body currently piloted by the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlledBody {
    pub name: String,
    pub template: String,
    pub stats: crate::character::Attributes,
    pub traits: Vec<String>,
}

/// Why control stays where it is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlRefusal {
    /// The rules of this game do not include it.
    Unavailable,
    /// Not an ally who follows the survivor.
    NotFollowing,
    /// Too far away to hear.
    Unheard,
    /// The player's old body is dead.
    OldBodyDead,
    /// On a mount or in a vehicle, swimming, holding a vehicle or caught in
    /// a web.
    NotFree,
    /// Unfinished work or a burning fuse in hand.
    Busy,
    /// Something of one body that the other format cannot hold.
    Implants,
    /// Imported effects or script traits of the survivor.
    Effects,
}

fn same<T: Serialize>(a: &T, b: &T) -> bool {
    serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
}

/// `value` of `from_max` on the scale of `to_max`, zero only for zero.
fn scale(value: u16, from_max: u16, to_max: u16) -> u16 {
    let scaled = (u32::from(value) * u32::from(to_max)).div_ceil(u32::from(from_max.max(1)));
    u16::try_from(scaled).unwrap_or(u16::MAX).min(to_max)
}

fn bleeds(npc: &Npc) -> Vec<&super::body::Affliction> {
    let rows = npc.profile().into_iter().flat_map(|p| &p.afflictions);
    rows.filter(|a| a.id == "bleed").collect()
}

fn pain_and_dressings(npc: &Npc) -> (u16, Vec<super::survival::DressingState>) {
    npc.features
        .survival
        .as_ref()
        .map_or((0, Vec::new()), |s| (s.pain(), s.dressings()))
}

fn gear_of(npc: &Npc) -> NpcGear {
    npc.gear.clone().unwrap_or_default()
}

impl Npc {
    pub(super) fn stand_skills(&self) -> Option<&BTreeMap<String, u8>> {
        self.features.stand.as_ref().map(|s| &s.skills)
    }

    pub(super) fn stand_styles(&self) -> Option<&[String]> {
        self.features.stand.as_ref().map(|s| s.styles.as_slice())
    }

    pub(super) fn stand_dexterity(&self) -> Option<u8> {
        self.features.stand.as_ref().map(|s| s.dexterity)
    }

    pub(super) fn exchanged(&self) -> bool {
        self.features.stand.is_some()
    }

    /// A previously controlled body carries an outfit cache. A later
    /// manual reset must not resurrect the cached order on the next swap.
    pub(super) fn remember_armor_order(&mut self, order: Option<Vec<u64>>) {
        if let Some(body) = self.features.stand.as_mut().and_then(|s| s.body.as_mut()) {
            body.outfit.layer_order.clear();
        }
        self.features.armor_order = order;
    }
}

pub(super) const STAND: Feature = Feature {
    name: "stand",
    wave: gates::NPC_DIRECT_CONTROL,
    check: Some(check),
    ..Feature::NONE
};

fn check(case: &Case<'_, '_>) -> Result<()> {
    let Some(stand) = &case.npc.features.stand else {
        return Ok(());
    };
    ensure!(
        stand.dexterity <= 100
            && stand.skills.len() <= 4096
            && stand.skills.values().all(|&level| level <= 10)
            && stand.styles.len() <= 4096,
        "invalid record of an exchanged body"
    );
    if let Some(body) = &stand.body {
        body.survivor.validate_with_max(u32::MAX)?;
    }
    if let Some(profile) = case.npc.profile() {
        for a in &profile.afflictions {
            ensure!(
                case.world.map.catalog().effect_kind(&a.id).is_some(),
                "unknown resident effect {}",
                a.id
            );
        }
    }
    Ok(())
}

impl Subsystem for Control {
    fn wave() -> u16 {
        gates::NPC_DIRECT_CONTROL
    }

    fn validate(&self, world: &World<'_>, initial: &World<'_>) -> Result<()> {
        ensure!(
            world.npc(self.slot).is_some_and(Npc::exchanged)
                && self.original.id == self.slot
                && self.placed.id == self.slot
                && self.original.valid_armor_order()
                && self.placed.valid_armor_order(),
            "no record of the left body"
        );
        ensure!(
            self.own.base_speed == initial.base_speed
                && self.given.base_speed == initial.base_speed,
            "changed BN base speed in control state"
        );
        let max_id = world.items.last_id;
        ensure!(
            self.own.outfit.ids().all(|id| id > 0 && id <= max_id)
                && self.given.outfit.ids().all(|id| id > 0 && id <= max_id),
            "invalid outfit item id in control state"
        );
        self.own.survivor.validate_with_max(u32::MAX)?;
        self.given.survivor.validate_with_max(u32::MAX)?;
        let data = world.map.catalog();
        match (&self.own.bionics, &self.given.bionics, &initial.bionics) {
            (Some(own), Some(given), Some(game)) => {
                own.validate_control_body(data, game, world.elapsed_moves == 0)?;
                given.validate_control_body(data, game, false)?;
            }
            (None, None, None) => {}
            _ => anyhow::bail!("changed bionic rules in control state"),
        }
        Ok(())
    }
}

impl World<'_> {
    /// The resident whose record holds the player's old body.
    pub fn left_body(&self) -> Option<u32> {
        self.features.control.as_ref().map(|c| c.slot)
    }

    /// Identity, active attributes, and traits of the controlled companion body.
    pub fn controlled_companion(&self) -> Option<ControlledBody> {
        let control = self.features.control.as_ref()?;
        let original = &control.original;
        let (strength, dexterity) = self
            .survivor
            .as_ref()
            .map_or((original.strength.clamp(1, 100) as u8, 8), |s| {
                (s.strength, s.dexterity)
            });
        let (intelligence, perception) = self
            .training()
            .map_or((8, 8), |t| (t.stats.intelligence, t.stats.perception));
        let traits = self.mutations().map(|m| m.id.clone()).collect();
        Some(ControlledBody {
            name: original.name.clone(),
            template: original.template.clone(),
            stats: crate::character::Attributes {
                strength,
                dexterity,
                intelligence,
                perception,
            },
            traits,
        })
    }

    pub(super) fn is_left_body(&self, id: u32) -> bool {
        self.left_body() == Some(id)
    }

    /// Projecting a controlled body resets its handover history. Future
    /// trades are relative to this outfit, even for a newly acquired item.
    pub(super) fn exchanged_outfit<'a>(&'a self, npc: &'a Npc) -> Option<&'a Outfit> {
        if let Some(control) = self.features.control.as_ref().filter(|c| c.slot == npc.id) {
            return Some(&control.own.outfit);
        }
        Some(&npc.features.stand.as_ref()?.body.as_ref()?.outfit)
    }

    /// The skills of the old body while the player is away from it.
    pub(in crate::world) fn control_training(&self) -> Option<&Training> {
        self.features.control.as_ref()?.own.training.as_ref()
    }

    /// A fresh world for a load holds the survivor of the start. While the
    /// player is in another body, compare the save with that body instead.
    pub(in crate::world) fn control_baseline(&mut self) -> Result<()> {
        let Some(control) = &self.features.control else {
            return Ok(());
        };
        ensure!(
            self.survivor.is_some() && self.needs.is_some() && self.injuries.is_some(),
            "no survivor to control from"
        );
        let given = (*control.given).clone();
        self.wear_body(&given, false)
    }

    /// Why not, before anything changes.
    pub fn control_check(&self, id: u32) -> std::result::Result<(), ControlRefusal> {
        use ControlRefusal::*;
        if !self.in_wave(gates::NPC_DIRECT_CONTROL)
            || !self.orders_enabled()
            || self.survivor.is_none()
            || self.needs.is_none()
            || self.injuries.is_none()
            || self.hp == 0
        {
            return Err(Unavailable);
        }
        let back = self.left_body() == Some(id);
        let npc = self.npc(id).ok_or(NotFollowing)?;
        if back && !npc.alive() {
            return Err(OldBodyDead);
        }
        if !self.obeys(npc) || npc.duty != Duty::Follow {
            return Err(NotFollowing);
        }
        if npc.zone != self.active_zone()
            || !self.commands_heard_by(super::Order::Guard).contains(&id)
        {
            return Err(Unheard);
        }
        // Switching from companion B to C returns through the left body A first,
        // so A must be in this zone and free when alive.
        if !back {
            if let Some(old_npc) = self
                .left_body()
                .and_then(|old| self.npc(old))
                .filter(|n| n.alive())
            {
                if old_npc.zone != self.active_zone() {
                    return Err(Unheard);
                }
                if old_npc.webbed > 0 || self.is_vehicle_passenger(old_npc.id) {
                    return Err(NotFree);
                }
            }
        }
        if self.is_riding()
            || self.boarded_vehicle().is_some()
            || self.vehicle_grab().is_some()
            || self.held_furniture().is_some()
            || self.rc_controller().is_some()
            || self.swimming()
            || self.webbed() > 0
            || self
                .weapon()
                .is_some_and(|k| self.item_id(k) == "e_handcuffs")
            || npc.webbed > 0
            || self.is_vehicle_passenger(id)
        {
            return Err(NotFree);
        }
        if self.current_craft().is_some()
            || self.current_work().is_some()
            || self.instances().any(|i| self.fuse_burning(i.id))
        {
            return Err(Busy);
        }
        #[cfg(feature = "lua")]
        if self
            .lua_rpg()
            .is_some_and(|r| r.selected_traits().next().is_some())
        {
            return Err(Effects);
        }
        if self.imported_effects.is_some()
            || self.native_modifiers.is_some()
            || self.imported_climate.is_some()
        {
            return Err(Effects);
        }
        if self.implant_weapon().is_some() {
            return Err(Implants);
        }
        let profile = npc.profile();
        if profile.is_some_and(|p| {
            !p.implants.is_empty() || (!p.mutations.is_empty() && self.mutations.is_none())
        }) {
            return Err(Implants);
        }
        Ok(())
    }

    /// Hand over control. No time passes, as in BN.
    pub fn control_npc(&mut self, id: u32) -> std::result::Result<(), ControlRefusal> {
        self.control_check(id)?;
        let mut next = self.clone();
        next.clear_action_feedback();
        next.running = false;
        let name = next.npc(id).map(|n| n.name.clone()).unwrap_or_default();
        let done = if next.left_body() == Some(id) {
            next.return_to_own_body()
        } else {
            // BN takes a third body from the second one. The first goes back
            // where it was, unless it is dead.
            match next.left_body() {
                Some(old) if next.npc(old).is_some_and(Npc::alive) => {
                    next.return_to_own_body().and_then(|()| next.take_body(id))
                }
                _ => next.take_body(id),
            }
        };
        done.map_err(|_| ControlRefusal::Unavailable)?;
        *self = next;
        #[cfg(feature = "lua")]
        self.lua_on_control_npc(&name);
        #[cfg(not(feature = "lua"))]
        let _ = name;
        Ok(())
    }

    fn capture_body(&self) -> Result<Body> {
        let missing = || anyhow::anyhow!("no survivor");
        let features = &self.features;
        Ok(Body {
            survivor: self.survivor.ok_or_else(missing)?,
            training: self.training.clone(),
            needs: self.needs.clone().ok_or_else(missing)?,
            injuries: self.injuries.clone().ok_or_else(missing)?,
            base_speed: self.base_speed,
            vitamins: (!self.vitamins.is_empty()).then(|| self.vitamins.clone()),
            arts: self.arts.clone(),
            mutations: self.mutations.clone(),
            bionics: self.bionics.clone(),
            magic: self.magic.clone(),
            climate: self.environment.as_ref().map(|e| e.exposure),
            addictions: features.addictions.clone(),
            diet: features.diet.clone(),
            smoke: features.smoke.clone(),
            dream: features.last_dream.clone(),
            heals: features.heals.clone(),
            perks: features.perks.clone(),
            outfit: self.outfit(),
        })
    }

    /// Everything of a body but its items. A load leaves the saved state of
    /// the subsystems in place and passes `false`.
    fn wear_body(&mut self, body: &Body, subsystems: bool) -> Result<()> {
        let data = self.map.catalog();
        self.survivor = Some(body.survivor);
        let temper = self.training.as_ref().is_some_and(|t| t.temper_morale);
        let female = self.training.as_ref().is_some_and(|t| t.female);
        self.training = body.training.clone();
        if let Some(t) = &mut self.training {
            t.temper_morale = temper;
            t.female = female;
        }
        let alarm = self.needs.as_ref().and_then(|n| n.alarm_at);
        let mut needs = body.needs.clone();
        needs.alarm_at = alarm;
        self.needs = Some(needs);
        self.base_speed = body.base_speed;
        self.vitamins = body.vitamins.clone().unwrap_or_default();
        self.arts = body.arts.clone();
        let mut mutations = body.mutations.clone();
        if let Some(m) = &mut mutations {
            m.refresh(data)?;
        }
        self.mutations = mutations;
        self.resize_reserve();
        let mut bionics = body.bionics.clone();
        if let (Some(next), Some(game)) = (&mut bionics, &self.bionics) {
            next.refresh(data, game)?;
        }
        self.bionics = bionics;
        let mut magic = body.magic.clone();
        if let (Some(next), Some(game)) = (&mut magic, &self.magic) {
            next.keep_world(game);
        }
        self.magic = magic;
        if let (Some(e), Some(climate)) = (&mut self.environment, body.climate) {
            e.exposure = climate;
        }
        if subsystems {
            let features = &mut self.features;
            features.addictions = body.addictions.clone();
            features.diet = body.diet.clone();
            features.smoke = body.smoke.clone();
            features.last_dream = body.dream.clone();
            features.heals = body.heals.clone();
            features.perks = body.perks.clone();
        }
        self.injuries = Some(body.injuries.clone());
        let strength = self.body_strength().unwrap_or(body.survivor.strength);
        let modifiers = self.mutation_modifiers();
        let care = self.dressing_care();
        let health = self.injuries.as_mut().expect("just set");
        self.hp = health.restore_mutated_health(
            strength,
            data.injury_rules(),
            modifiers,
            care.as_ref(),
        )?;
        Ok(())
    }

    /// The body of a resident in the format of the survivor. What a resident
    /// does not have is as in a new character of this game.
    fn body_of(&self, npc: &Npc, own: &Body) -> Result<Body> {
        if let Some(mut kept) = npc.features.stand.as_ref().and_then(|s| s.body.clone()) {
            self.absorb(&mut kept, npc, None);
            if let Some(bionics) = &mut kept.bionics {
                bionics.reset_history_for_body();
            }
            return Ok(*kept);
        }
        let data = self.map.catalog();
        let community = self
            .community
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("nobody"))?;
        let seed = community.teacher_seed.unwrap_or(0);
        let skills: BTreeMap<String, u8> = community
            .skill_levels(npc, seed)
            .into_iter()
            .flatten()
            .filter(|&(.., level)| level > 0)
            .map(|(id, _, level)| (id.to_owned(), level.min(10)))
            .collect();
        let level = |id: &str| skills.get(id).copied().unwrap_or(0);
        let strength = u8::try_from(npc.strength.clamp(1, 100)).expect("clamped");
        let dexterity = self.resident_dexterity(npc.id).clamp(1, 100) as u8;
        let survivor = Survivor {
            strength,
            dexterity,
            melee: level("melee"),
            stamina: data.stamina_rules().maximum,
        };
        let styles: BTreeSet<String> = community
            .teacher_styles(npc)
            .unwrap_or_default()
            .iter()
            .filter(|id| data.martial_style(id).is_some())
            .cloned()
            .collect();
        let traits: BTreeSet<String> = npc
            .profile()
            .into_iter()
            .flat_map(|p| p.mutations.keys().cloned())
            .collect();
        let mutations = match &own.mutations {
            Some(m) => Some(m.for_body(data, traits)?),
            None => None,
        };
        let max_hp = {
            let mut probe = self.clone();
            probe.mutations = mutations.clone();
            let modifiers = probe.mutation_modifiers();
            let strength = modifiers.strength.apply(strength, probe.stat_limit(40));
            BodyPart::MAIN.map(|part| modifiers.part_limit(data.injury_rules(), part, strength))
        };
        let mut climate = own.climate;
        if let Some(c) = &mut climate {
            (c.radiation, c.smoke, c.poison, c.wetness, c.fungal_penalty) = (0, 0, 0, 0, 0);
        }
        let mut body = Body {
            survivor,
            training: own
                .training
                .as_ref()
                .map(|t| t.for_body(skills.clone(), strength, dexterity)),
            needs: own.needs.for_body(seed ^ u64::from(npc.id)),
            injuries: super::super::Injuries::whole(max_hp),
            base_speed: own.base_speed,
            vitamins: None,
            arts: own
                .arts
                .as_ref()
                .map(|a| a.for_body(level("unarmed"), styles)),
            mutations,
            bionics: match &own.bionics {
                Some(b) => Some(b.for_body(data)?),
                None => None,
            },
            magic: own.magic.as_ref().map(super::super::magic::Magic::for_body),
            climate,
            addictions: None,
            diet: None,
            smoke: None,
            dream: None,
            heals: None,
            perks: None,
            outfit: Outfit::default(),
        };
        self.absorb(&mut body, npc, None);
        Ok(body)
    }

    /// Take over into `body` what the resident's record holds of it. With
    /// `placed`, only what differs from that record, so that an unchanged
    /// value keeps what the resident format cannot hold.
    fn absorb(&self, body: &mut Body, npc: &Npc, placed: Option<&Npc>) {
        let now = self.elapsed_moves;
        if placed.map_or(true, |p| p.needs != npc.needs) {
            body.needs.take_physiology(&npc.needs);
        }
        let parts = npc.profile().and_then(|p| p.parts.as_ref());
        let placed_parts = placed.map(|p| (p.profile().and_then(|p| p.parts.as_ref()), p.hp));
        if placed_parts != Some((parts, npc.hp)) {
            match parts {
                Some(parts) => {
                    for (part, pool) in parts.iter() {
                        let target = &mut body.injuries.parts_mut()[part.main_index()];
                        target.hp = scale(pool.hp, pool.max, target.max_hp);
                        target.fractured =
                            pool.broken && !part.is_vital() && target.hp < target.max_hp;
                    }
                }
                None => {
                    for target in body.injuries.parts_mut() {
                        target.hp = scale(npc.hp.min(npc.max_hp()), npc.max_hp(), target.max_hp);
                    }
                }
            }
        }
        if placed.map_or(true, |p| bleeds(p) != bleeds(npc)) {
            for (part, target) in BodyPart::MAIN.into_iter().zip(body.injuries.parts_mut()) {
                let row = bleeds(npc)
                    .into_iter()
                    .find(|a| a.part == part.id() && a.lasts(now));
                let left = row.map_or(0, |a| {
                    let age = u32::try_from(a.age(now)).unwrap_or(u32::MAX);
                    a.seconds.saturating_sub(age)
                });
                target.bleeding = row.filter(|_| left > 0).map_or(0, |a| a.intensity);
                target.bleed_seconds = if target.bleeding > 0 { left } else { 0 };
            }
        }
        if placed.map_or(true, |p| pain_and_dressings(p) != pain_and_dressings(npc)) {
            let (pain, dressings) = pain_and_dressings(npc);
            body.injuries.set_pain(pain);
            let left = |until: u64| {
                u32::try_from(until.saturating_sub(now) / u64::from(MOVES_PER_TURN))
                    .unwrap_or(u32::MAX)
            };
            for (index, target) in body.injuries.parts_mut().iter_mut().enumerate() {
                let row = dressings.iter().find(|d| usize::from(d.part) == index);
                let bandage = row.map_or(0, |d| left(d.bandaged_until));
                let disinfected = row.map_or(0, |d| left(d.disinfected_until));
                target.bandaged = bandage > 0;
                target.bandage_seconds = bandage;
                target.damage_bandaged = row
                    .filter(|_| bandage > 0)
                    .map_or(0, |d| d.bandage_wounds.min(target.max_hp));
                target.disinfected_seconds = disinfected;
                target.damage_disinfected = row
                    .filter(|_| disinfected > 0)
                    .map_or(0, |d| d.disinfect_wounds.min(target.max_hp));
            }
        }
        let gear = gear_of(npc);
        if placed.map_or(true, |p| {
            gear_of(p) != gear || p.chosen_armor_order() != npc.chosen_armor_order()
        }) {
            let mut outfit = std::mem::take(&mut body.outfit);
            let held = |id: &u64| gear.carried.contains(id);
            outfit.splints.retain(|(id, _)| held(id));
            let splinted: Vec<u64> = outfit.splints.iter().map(|s| s.0).collect();
            if let Some(order) = npc.chosen_armor_order() {
                outfit.layer_order = order.to_vec();
            } else {
                outfit.layer_order.retain(|id| gear.worn.contains(id));
            }
            if outfit.weapon != gear.weapon {
                outfit.attack = None;
            }
            outfit.weapon = gear.weapon;
            outfit.worn = gear.worn.clone();
            outfit.carried = gear.carried.clone();
            outfit.carried.retain(|id| !splinted.contains(id));
            body.outfit = outfit;
        }
    }

    /// Write `body` into a resident's record.
    fn project(&self, npc: &mut Npc, body: &Body) {
        let now = self.elapsed_moves;
        npc.strength = u16::from(body.survivor.strength);
        npc.needs.take_physiology(&body.needs);
        let max = npc.max_hp();
        let mut profile = npc
            .features
            .profile
            .take()
            .map_or_else(Default::default, |p| *p);
        let had = profile.parts.clone();
        let unhurt = body
            .injuries
            .parts()
            .all(|(_, p)| p.hp == p.max_hp && !p.fractured);
        profile.parts = (had.is_some() || !unhurt).then(|| {
            let old: Vec<u16> = had
                .iter()
                .flat_map(|parts| parts.iter().map(|(_, p)| p.max))
                .collect();
            super::body::Parts::new(BodyPart::MAIN.map(|part| {
                let source = body.injuries.part(part);
                let max = old.get(part.main_index()).copied().unwrap_or(max);
                let hp = scale(source.hp, source.max_hp, max);
                super::body::ResidentPart {
                    hp,
                    max,
                    broken: !part.is_vital() && (hp == 0 || source.fractured && hp < max),
                }
            }))
        });
        npc.hp = match &profile.parts {
            Some(parts) => parts.vital(max),
            None => max,
        };
        profile.afflictions.retain(|a| a.id != "bleed");
        for (part, state) in body.injuries.parts() {
            if state.bleeding > 0 {
                profile.afflictions.push(super::body::Affliction {
                    id: "bleed".into(),
                    part: part.id().into(),
                    start: now,
                    seconds: state.bleed_seconds,
                    intensity: state.bleeding,
                    permanent: false,
                });
            }
        }
        profile
            .afflictions
            .sort_by(|a, b| (&a.id, &a.part).cmp(&(&b.id, &b.part)));
        if let Some(m) = &body.mutations {
            profile.mutations = m
                .held()
                .map(|(id, base)| {
                    let kept = super::body::ResidentTrait {
                        base,
                        current: true,
                        ..Default::default()
                    };
                    (id.to_owned(), kept)
                })
                .collect();
        }
        npc.features.profile = (profile != Default::default()).then(|| Box::new(profile));
        let turn = u64::from(MOVES_PER_TURN);
        let until = |seconds: u32| {
            if seconds == 0 {
                0
            } else {
                now + u64::from(seconds) * turn
            }
        };
        let dressings: Vec<_> = BodyPart::MAIN
            .into_iter()
            .zip(0_u8..)
            .filter_map(|(part, index)| {
                let p = body.injuries.part(part);
                let bandage = if p.bandaged { p.bandage_seconds } else { 0 };
                (bandage > 0 || p.disinfected_seconds > 0).then(|| super::survival::DressingState {
                    part: index,
                    bandaged_until: until(bandage),
                    bandage_wounds: p.damage_bandaged,
                    disinfected_until: until(p.disinfected_seconds),
                    disinfect_wounds: p.damage_disinfected,
                })
            })
            .collect();
        let mut survival = npc.features.survival.take().unwrap_or_default();
        survival.set_body(body.injuries.pain(), &dressings);
        npc.features.survival = (!survival.is_blank()).then_some(survival);
        let mut carried = body.outfit.carried.clone();
        carried.extend(body.outfit.splints.iter().map(|s| s.0));
        carried.sort_unstable();
        let gear = NpcGear {
            weapon: body.outfit.weapon,
            worn: body.outfit.worn.clone(),
            carried,
        };
        npc.features.armor_order = self.layer_override(&gear.worn, &body.outfit.layer_order);
        let any = gear.ids().next().is_some();
        npc.gear = any.then_some(gear);
        // The gear above is all there is, whatever was handed over before.
        npc.features.kit = None;
        npc.features.fetched = None;
        // The old body's ruined garments cannot explain the new outfit.
        // Keep any remaining dodge count for the current turn.
        if let Some(defense) = &mut npc.features.defense {
            defense.ruined.clear();
            if defense.dodges.is_none() {
                npc.features.defense = None;
            }
        }
    }

    fn stand_of(&self, body: &Body, keep: bool) -> Box<Stand> {
        let mut skills = body
            .training
            .as_ref()
            .map_or_else(BTreeMap::new, |t| t.skills.clone());
        skills.insert("melee".into(), body.survivor.melee);
        if let Some(arts) = &body.arts {
            skills.insert("unarmed".into(), arts.unarmed());
        }
        skills.retain(|_, level| *level > 0);
        Box::new(Stand {
            dexterity: body.survivor.dexterity,
            skills,
            styles: body
                .arts
                .as_ref()
                .map_or_else(Vec::new, |a| a.styles().cloned().collect()),
            body: keep.then(|| Box::new(body.clone())),
        })
    }

    fn take_body(&mut self, id: u32) -> Result<()> {
        let original = self
            .npc(id)
            .ok_or_else(|| anyhow::anyhow!("nobody"))?
            .clone();
        if self.in_wave(gates::ITEMS_WIELD_STACK_CHECK) {
            if let Some(weapon) = self.weapon_instance() {
                self.part_pile(weapon);
            }
        }
        let own = self.capture_body()?;
        self.stow_outfit();
        let mut given = self.body_of(&original, &own)?;
        // With BN `NO_NPC_FOOD`, food, water, fatigue, sleep debt and vitamins
        // stay with the controller so swapping gives no free food or rest.
        let no_npc_food = !self.map.catalog().resident_food();
        if no_npc_food {
            keep_controller_needs(&mut given, &own);
        }
        self.wear_body(&given, true)?;
        self.put_on_outfit(&given.outfit)?;
        // As the world now holds it, so that an unchanged value compares equal.
        let given = self.capture_body()?;

        let mut placed = original.clone();
        if self.in_wave(gates::NPC_TRAIT_HEALTH) {
            placed.features.build = Some(own.injuries.part(BodyPart::Torso).max_hp);
        }
        self.project(&mut placed, &own);
        if no_npc_food {
            sated_npc_needs(&mut placed);
        }
        placed.name = LEFT_BODY.into();
        placed.position = self.player;
        placed.duty = Duty::Follow;
        placed.moves = 0;
        placed.webbed = 0;
        placed.stock.clear();
        #[cfg(feature = "lua")]
        {
            placed.rpg = None;
        }
        placed.features.stand = Some(self.stand_of(&own, false));
        placed.features.orders = None;
        placed.features.labor = None;
        placed.features.combat = None;
        placed.features.ails = None;
        placed.features.bile = None;
        placed.features.restock = None;
        placed.features.talk = None;
        self.player = original.position;
        *self.npc_mut(id) = placed.clone();
        self.features.control = Some(Box::new(Control {
            slot: id,
            own: Box::new(own),
            original: Box::new(original),
            placed: Box::new(placed),
            given: Box::new(given),
        }));
        self.invalidate_visibility();
        self.observe();
        Ok(())
    }

    fn return_to_own_body(&mut self) -> Result<()> {
        let control = self
            .features
            .control
            .take()
            .ok_or_else(|| anyhow::anyhow!("no left body"))?;
        let Control {
            slot,
            own,
            original,
            placed,
            given,
        } = *control;
        let left = self
            .npc(slot)
            .ok_or_else(|| anyhow::anyhow!("nobody"))?
            .clone();
        if self.in_wave(gates::ITEMS_WIELD_STACK_CHECK) {
            if let Some(weapon) = self.weapon_instance() {
                self.part_pile(weapon);
            }
        }
        let current = self.capture_body()?;
        let no_npc_food = !self.map.catalog().resident_food();

        // The companion: the record that stayed with this slot, with the
        // body as the player leaves it.
        let mut back = left.clone();
        back.name = original.name.clone();
        back.strength = original.strength;
        back.hp = original.hp;
        back.needs = original.needs.clone();
        back.gear = original.gear.clone();
        back.stock = original.stock.clone();
        back.features = original.features.clone();
        back.webbed = original.webbed;
        back.moves = original.moves;
        back.duty = original.duty;
        #[cfg(feature = "lua")]
        {
            back.rpg = original.rpg;
        }
        back.position = self.player;
        back.kills = original.kills + left.kills.saturating_sub(placed.kills);
        let changed_body = !same(&current, &given);
        if changed_body {
            self.project(&mut back, &current);
            back.features.stand = Some(self.stand_of(&current, true));
        }
        let stale_combat = changed_body || back.gear != original.gear;
        if no_npc_food {
            sated_npc_needs(&mut back);
        }

        // The survivor: the old body as it was, with what happened to it.
        let mut body = (*own).clone();
        self.absorb(&mut body, &left, Some(&placed));
        if no_npc_food {
            keep_controller_needs(&mut body, &current);
        }
        self.stow_outfit();
        self.wear_body(&body, true)?;
        self.put_on_outfit(&body.outfit)?;
        self.player = left.position;
        *self.npc_mut(slot) = back;
        // Clear combat if body/gear changed or if magazine/gunner invariants
        // no longer hold after player control (e.g. unloading a spent mag).
        let invalid_combat = self.community.as_ref().is_some_and(|c| {
            let npc = &c.state.npcs[slot as usize - 1];
            npc.features.combat.is_some()
                && super::combat::COMBAT.check.is_some_and(|check| {
                    check(&Case {
                        world: self,
                        saved: &c.state,
                        npc,
                        start: None,
                    })
                    .is_err()
                })
        });
        if stale_combat || invalid_combat {
            self.npc_mut(slot).features.combat = None;
        }
        self.prune_expired_ails(slot);
        self.wear_off_bile(slot);
        self.invalidate_visibility();
        self.observe();
        Ok(())
    }
}

fn keep_controller_needs(dest: &mut Body, controller: &Body) {
    dest.needs.stored_kcal = controller.needs.stored_kcal.min(dest.needs.healthy_kcal);
    dest.needs.stomach_kcal = controller.needs.stomach_kcal;
    dest.needs.hunger =
        (dest.needs.healthy_kcal - dest.needs.stored_kcal - dest.needs.stomach_kcal).max(0);
    dest.needs.thirst = controller.needs.thirst;
    dest.needs.fatigue = controller.needs.fatigue;
    dest.needs.sleep_deprivation = controller.needs.sleep_deprivation;
    dest.vitamins.clone_from(&controller.vitamins);
}

fn sated_npc_needs(npc: &mut Npc) {
    npc.needs.stored_kcal = npc.needs.healthy_kcal.saturating_sub(100);
    npc.needs.stomach_kcal = 0;
    npc.needs.hunger =
        (npc.needs.healthy_kcal - npc.needs.stored_kcal - npc.needs.stomach_kcal).max(0);
    npc.needs.thirst = 0;
    npc.needs.fatigue = 0;
    npc.needs.sleep_deprivation = 0;
}

impl super::super::features::Features {
    /// The speed that a save must hold while control is elsewhere.
    pub(in crate::world) fn handed_speed(&self) -> Option<u16> {
        self.control.as_ref().and_then(|c| c.given.base_speed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Point, Wave};
    use serde_json::json;

    /// Switching directly from companion B to C is refused when the living
    /// left body A is in another zone (`Unheard`) or trapped in webs
    /// (`NotFree`).
    #[test]
    fn switching_to_a_third_body_requires_a_free_same_zone_left_body() {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["......", "......", "......"],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_community(data.community_catalog().unwrap())
            .unwrap();
        let b = w
            .spawn_npc("survivor_camper", Point { x: 2, y: 1 })
            .unwrap();
        let c = w
            .spawn_npc("survivor_camper", Point { x: 1, y: 2 })
            .unwrap();
        w.interact_npc(b, super::super::NpcAction::Follow).unwrap();
        w.interact_npc(c, super::super::NpcAction::Follow).unwrap();

        w.control_npc(b).unwrap();
        w.npc_mut(b).zone = "other".into();
        assert_eq!(w.control_npc(c), Err(ControlRefusal::Unheard));
        w.npc_mut(b).zone = w.active_zone().to_owned();
        w.npc_mut(b).webbed = 1;
        assert_eq!(w.control_npc(c), Err(ControlRefusal::NotFree));
    }

    /// Taking control clears transient `ails`, `bile`, and `combat` on the
    /// left body, and returning prunes expired `ails`/`bile` and drops stale
    /// `combat` if the companion's gear changed while controlled.
    #[test]
    fn control_clears_transient_ails_bile_and_combat_on_swap_and_return() {
        use crate::{
            world::community::{ails::ResidentAil, combat::Combat},
            Calendar, CombatCondition,
        };
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["......", "......", "......"],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let make = || {
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.seed_combat(7);
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_needs().unwrap();
            w.enable_combat().unwrap();
            w.enable_environment(Calendar::default(), 7).unwrap();
            w.enable_community(data.community_catalog().unwrap())
                .unwrap();
            w
        };
        let resume = |w: &World<'_>, mut fresh: World<'static>| {
            let snap = w.snapshot().unwrap();
            fresh.restore_snapshot(&snap, |_| unreachable!()).unwrap();
            fresh
        };
        let mut w = make();
        let id = w
            .spawn_npc("survivor_camper", Point { x: 2, y: 1 })
            .unwrap();
        let origin = w.clone();
        w.interact_npc(id, super::super::NpcAction::Follow).unwrap();
        w.afflict_resident(id, ResidentAil::Poison, 5);
        w.soil_resident(id, CombatCondition::Blinded);
        let held = w.npc(id).unwrap().gear.as_ref().and_then(|g| g.weapon);
        let grip = held.map_or_else(|| json!("fists"), |w| json!({ "item": w }));
        let combat: Combat = serde_json::from_value(json!({ "grip": grip })).unwrap();
        w.npc_mut(id).features.combat = Some(combat);

        w.control_npc(id).unwrap();
        let left = w.npc(id).unwrap();
        assert!(left.features.ails.is_none());
        assert!(left.features.bile.is_none());
        assert!(left.features.combat.is_none());
        let mut w = resume(&w, origin.clone());

        // Advance past both 5s poison and boomer blind, and drop the companion's weapon.
        w.advance_time(60_000).unwrap();
        if let Some(wid) = w.weapon_instance() {
            let at = w.player();
            let _ = w.apply(crate::Action::Drop {
                id: wid,
                count: 1,
                position: at,
            });
        }
        w.control_npc(id).unwrap();
        let back = w.npc(id).unwrap();
        assert!(back.features.ails.is_none());
        assert!(back.features.bile.is_none());
        assert!(back.features.combat.is_none());
        let _ = resume(&w, origin);
    }

    /// Direct control refuses wielded `e_handcuffs` (`NotFree`) and active
    /// work-engine jobs (`Busy`), omits empty `stand.skills` from snapshots,
    /// and `put_on_outfit` refuses a second `ONLY_ONE` garment.
    #[test]
    fn control_refuses_handcuffs_active_work_and_enforces_wear_denial() {
        use crate::world::work::{Answer, Order, Target, Worker};
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["......", "......", "......"],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_community(data.community_catalog().unwrap())
            .unwrap();
        let id = w
            .spawn_npc("survivor_camper", Point { x: 2, y: 1 })
            .unwrap();
        let p1 = w
            .give_starting_item(data.item_kind("backpack_hiking").unwrap())
            .unwrap();
        let p2 = w
            .give_starting_item(data.item_kind("backpack_hiking").unwrap())
            .unwrap();
        let kit = w
            .give_starting_item(data.item_kind("survivor_hairtrimmer").unwrap())
            .unwrap();
        let cuffs = w
            .give_starting_item(data.item_kind("e_handcuffs").unwrap())
            .unwrap();
        w.interact_npc(id, super::super::NpcAction::Follow).unwrap();

        // Empty `Stand::skills` is omitted from serialized JSON.
        w.control_npc(id).unwrap();
        let snap: serde_json::Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(snap["community"]["npcs"][0]["features"]["stand"]
            .get("skills")
            .is_none());
        w.control_npc(id).unwrap();

        // `put_on_outfit` rejects a second `ONLY_ONE` garment and filters stale
        // `layer_order` / `attack` entries so snapshots still restore cleanly.
        let wore = w.apply(crate::Action::ToggleInstance(p1));
        assert!(matches!(wore, crate::Outcome::Worn(_)), "{wore:?}");
        assert_eq!(w.worn_armor_ids().count(), 1);
        let mut outfit = w.stow_outfit();
        outfit.carried.retain(|&x| x != p2);
        outfit.worn.push(p2);
        outfit.layer_order = vec![p1, p2];
        outfit.attack = Some("nonexistent_attack".into());
        w.put_on_outfit(&outfit).unwrap();
        let worn: Vec<u64> = w.worn_armor_ids().collect();
        assert_eq!(worn, vec![p1]);
        assert!(w.instance(p2).is_some_and(|it| !it.equipped));
        let snap = w.snapshot().unwrap();
        let mut fresh = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        fresh.enable_wave(Wave::CURRENT).unwrap();
        fresh.set_survivor(Survivor::new(data)).unwrap();
        fresh.enable_injuries().unwrap();
        fresh.enable_combat().unwrap();
        fresh.enable_needs().unwrap();
        fresh
            .enable_community(data.community_catalog().unwrap())
            .unwrap();
        let fid = fresh
            .spawn_npc("survivor_camper", Point { x: 2, y: 1 })
            .unwrap();
        assert_eq!(fid, id);
        let _ = fresh.give_starting_item(data.item_kind("backpack_hiking").unwrap());
        let _ = fresh.give_starting_item(data.item_kind("backpack_hiking").unwrap());
        let _ = fresh.give_starting_item(data.item_kind("survivor_hairtrimmer").unwrap());
        let _ = fresh.give_starting_item(data.item_kind("e_handcuffs").unwrap());
        fresh.restore_snapshot(&snap, |_| unreachable!()).unwrap();

        // Active work job refuses control (`Busy`).
        w.start_work(
            "haircut",
            Order {
                worker: Worker::Survivor,
                target: Target::Item(kit),
                pick: String::new(),
                tool: None,
                answer: Answer::None,
            },
            1_000,
        )
        .unwrap();
        assert_eq!(w.control_check(id), Err(ControlRefusal::Busy));
        w.cancel_work();

        // Wielded `e_handcuffs` refuses control (`NotFree`).
        w.items.equip_weapon(Some(cuffs));
        assert_eq!(w.weapon_instance(), Some(cuffs));
        assert_eq!(w.control_check(id), Err(ControlRefusal::NotFree));
    }

    /// Checks that a rifle on a strap stays on the body that wears it while
    /// the player controls a companion. The strap makes the rifle a garment,
    /// and the type alone does not say so. It wears the rifle, changes the
    /// body twice, and saves and opens the world each time.
    #[test]
    fn a_slung_rifle_stays_on_while_another_body_is_controlled() {
        use crate::{Action::*, Calendar};
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["......", "......", "......"],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(7);
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_environment(Calendar::default(), 7).unwrap();
        w.enable_community(data.community_catalog().unwrap())
            .unwrap();
        w.prepare_gun_mods().unwrap();
        let [gun, strap] = ["m4a1", "shoulder_strap"]
            .map(|id| w.give_starting_item(data.item_kind(id).unwrap()).unwrap());
        let id = w
            .spawn_npc("survivor_camper", Point { x: 2, y: 1 })
            .unwrap();
        let origin = w.clone();
        let reopen = |w: &World<'_>| {
            let snap = w.snapshot().unwrap();
            let mut fresh = origin.clone();
            fresh.restore_snapshot(&snap, |_| unreachable!()).unwrap();
            assert_eq!(
                serde_json::to_value(fresh.snapshot().unwrap()).unwrap(),
                serde_json::to_value(snap).unwrap()
            );
            fresh
        };
        reopen(&w);
        w.interact_npc(id, super::super::NpcAction::Follow).unwrap();
        for action in [ToggleInstance(gun), InstallGunMod(strap), Wear(gun)] {
            let outcome = w.apply(action);
            assert_ne!(outcome, crate::Outcome::Blocked, "{action:?}");
        }
        assert!(w.worn_armor_ids().any(|worn| worn == gun));

        w.control_npc(id).unwrap();
        assert!(w.instance(gun).is_none());
        let mut w = reopen(&w);
        w.control_npc(id).unwrap();
        assert!(w.worn_armor_ids().any(|worn| worn == gun));
        w.items.assert_partition();
        reopen(&w);
    }
}
