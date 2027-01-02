//! Persistent survivors, jobs, faction trust and settlements. Definitions
//! are shared by navigation copies and validated when restoring a campaign.

mod accost;
mod aggression;
mod ails;
mod steal;
pub use accost::Disarm;
pub use ails::ResidentAil;
pub use steal::{Pocketed, Steal};
mod back_bay;
mod bile;
mod body;
mod bottles;
mod build;
pub use body::{
    Affliction, Aim, AllyRule, Ammo, Engagement, Errand, Parts, PickupRule, Power, Profile,
    ResidentEffect, ResidentImplant, ResidentPart, ResidentTrait, Rules,
};
mod camp_upgrades;
mod chains;
mod collapse;
mod combat;
mod control;
pub use combat::ResidentMood;
pub(in crate::world) use control::Control;
pub use control::{ControlRefusal, ControlledBody};
mod convoy;
pub use convoy::ConvoyStatus;
pub(in crate::world) use convoy::SPLICER;
mod data;
mod dave;
pub use dave::{DaveDialogue, DaveReply};
mod defense;
pub(in crate::world) use defense::{bleeds, Swing};
mod dialogue;
pub use dialogue::MissionTopic;
mod displacement;
mod distant;
pub use distant::DistantResident;
pub(in crate::world) mod events;
pub use events::horde::{CatOutcome, CatReport};
pub use events::tuition::{TrainingBlock, TrainingOffer, TrainingRoute};
pub use events::{
    ClaimResult, MissionEvents, MissionOpinion, MissionRewards, MissionVariables, ResidentRewards,
    SkillLesson, TrainingAccount, TrainingRequest, VolunteerOpinion,
};
mod factory;
mod farm;
mod hallu;
pub use factory::MerchantCamp;
mod features;
mod fetched;
mod field;
pub(crate) use field::FieldSite;
pub use field::{Download, FieldProgress, FieldSiteInfo};
mod hospital;
mod identities;
pub use hospital::HospitalProgress;
pub(in crate::world) use hospital::DATA as ANALYSIS_FILE;
mod import;
mod kit;
mod layers;
pub use kit::{Handover, KitRefusal};
mod lift;
pub use lift::LiftBlocked;
pub(in crate::world) use lift::{is_elevator_tile, lift_tiles};
mod native;
pub use native::NativeObjective;
pub(in crate::world) use native::NativeTarget;
mod interactions;
mod land;
mod lumbermill;
mod necropolis;
mod objectives;
pub(in crate::world) use import::NativeReport;
pub use import::NpcGear;
pub(super) use import::{InstructorRecord, Resident, ResidentState};
mod orders;
pub use orders::{CommandReport, Order, OrderRefusal, RestView, RuleEdit, Who};
pub(in crate::world) mod outfit;
mod ranch;
mod ranch_works;
mod random;
pub use necropolis::VaultTopic;
pub use ranch::{Ranch, WinchResult};
mod restock;
mod roof_permission;
mod save;
mod site_tiles;
mod start_sites;
pub(crate) use start_sites::StartSite;
mod sites;
mod solar_array;
mod supply;
mod survival;
pub(in crate::world) use survival::healing_rate;
pub use survival::{Deed, ResidentDeed};
mod talk;
pub use talk::dialogue_mission_gaps;
pub use talk::{
    Piece, SizeUp, Speech, TalkLock, TalkMenu, TalkReply, TalkStep, TalkTrial, TalkView,
};
mod teachers;
pub use supply::{Approach, Negotiation, SupplyDrop};
pub use teachers::{TeacherSkill, TeacherSpell, TeacherStyle};
mod terminal;
pub(crate) use sites::Encounter;
pub use sites::ScenarioMission;
mod refuge;
pub use refuge::{Refuge, REFUGEE_MISSION};
pub(in crate::world) use terminal::ANALYZER_GUARD;
pub use terminal::{Analyzer, AnalyzerResult};
mod trade;
pub use bottles::Bottle;
pub use trade::{Deal, Quote, Refusal};
mod turns;
mod webs;
mod work;
pub use work::LaborKind;
mod worksites;
pub(crate) use data::RECORDS;
pub use data::{
    Assignment, Class, CommunityCatalog, Faction, Gift, Goal, MissionDefinition, NpcTemplate,
    Objective, PersonGoal,
};
pub use interactions::{Conversation, NpcAction, NpcReport};
pub use objectives::QuestEvidence;

use super::{Needs, World};
use crate::{overmap::SiteSection, random::Random, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Everything residents do, in the order in which it takes their turn.
const FEATURES: &[features::Feature] = &[
    control::STAND,
    hallu::HALLU,
    ails::AILS,
    turns::NEEDS,
    orders::ORDERS,
    defense::DEFENSE,
    turns::JOBS,
    save::WEBS,
    bile::BILE,
    build::BUILD,
    body::PROFILE,
    restock::RESTOCK,
    talk::TALK,
    aggression::GRUDGE,
    fetched::FETCHED,
    #[cfg(feature = "lua")]
    save::PROGRESS,
    #[cfg(test)]
    features::tests::DRILL,
    kit::KIT,
    layers::LAYERS,
    combat::COMBAT,
    turns::DECKS,
    turns::BRAWL,
    survival::SURVIVAL,
    work::LABOR,
    turns::FORAGE,
    orders::MARCH,
    turns::WALK,
];

const MAX_NPCS: usize = 4096;
const MAX_STOCK: usize = 256;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Duty {
    Guard,
    Follow,
    Settled,
    Forage,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestStatus {
    Offered,
    Active,
    Completed,
    Failed,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Quest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_uid: Option<i32>,
    /// Original or newly reserved BN mission that unlocked this offer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub followup_of: Option<i32>,
    pub id: String,
    pub status: QuestStatus,
    pub kills: u32,
    pub deadline: Option<u64>,
    pub accepted_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<QuestEvidence>,
}

impl Quest {
    fn offered(id: String) -> Self {
        Self {
            id,
            native_uid: None,
            followup_of: None,
            status: QuestStatus::Offered,
            kills: 0,
            deadline: None,
            accepted_at: None,
            evidence: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reputation {
    pub likes: i16,
    pub respect: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<i32>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Camp {
    pub zone: String,
    pub position: Point,
    pub faction: String,
    pub food_kcal: u32,
    /// Quench units, using the same scale as survivor thirst.
    pub water: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NativeContact {
    pub follower: bool,
    pub trust: i32,
    pub fear: i32,
    pub value: i32,
    pub anger: i32,
    pub completed: usize,
    pub failed: usize,
    pub unavailable: usize,
}

/// State of single features. See `features.rs` for how to add one. A field
/// has the name of its row and is left out of the save while it is empty.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Features {
    #[serde(skip_serializing_if = "Option::is_none")]
    hallu: Option<hallu::Hallu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ails: Option<ails::Ails>,
    #[serde(skip_serializing_if = "Option::is_none")]
    orders: Option<orders::Orders>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kit: Option<kit::Kit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    armor_order: Option<Vec<u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bile: Option<bile::Bile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    defense: Option<defense::Defense>,
    #[serde(skip_serializing_if = "Option::is_none")]
    profile: Option<Box<body::Profile>>,
    /// The health limit of every part, if the traits of the class change it.
    #[serde(skip_serializing_if = "Option::is_none")]
    build: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    restock: Option<restock::Restock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    talk: Option<talk::Talk>,
    #[serde(skip_serializing_if = "Option::is_none")]
    grudge: Option<aggression::Grudge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    combat: Option<combat::Combat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fetched: Option<fetched::Fetched>,
    #[serde(skip_serializing_if = "Option::is_none")]
    survival: Option<Box<survival::Survival>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    labor: Option<work::Labor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stand: Option<Box<control::Stand>>,
    #[cfg(test)]
    #[serde(skip_serializing_if = "Option::is_none")]
    drill: Option<features::tests::Drill>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Npc {
    #[cfg(feature = "lua")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rpg: Option<NpcProgress>,
    pub id: u32,
    pub template: String,
    pub name: String,
    pub faction: String,
    pub zone: String,
    pub position: Point,
    pub hp: u16,
    pub strength: u16,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub webbed: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub web_walker: bool,
    pub hostile: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field_role: Option<String>,
    pub duty: Duty,
    pub needs: Needs,
    pub quest: Option<Quest>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_quests: Vec<Quest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_contact: Option<NativeContact>,
    pub completed: BTreeSet<String>,
    /// Positive credit is spendable at this trader, in BN cents.
    pub credit: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub debt: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gear: Option<NpcGear>,
    pub stock: BTreeMap<String, u16>,
    /// Filled containers and items with variable writing, kept as physical ids
    /// beside the per-kind counts in `stock`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stocked_items: Vec<u64>,
    pub kills: u32,
    pub food_kcal: u32,
    pub water: u32,
    moves: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    features: Features,
    /// BN `Creature:set_value`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(in crate::world) script_values: BTreeMap<String, String>,
}

/// NPCs earn points but the bundled menu is avatar-only. Keep their
/// inventory ids separate from immutable, imported BN equipment.
#[cfg(feature = "lua")]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NpcProgress {
    pub interface: Option<u64>,
    pub kills: u32,
    pub shared_kills: u32,
    pub xp: u64,
    pub half_xp: bool,
    pub level: u8,
    pub points: u8,
    pub slots: u8,
}
#[cfg(feature = "lua")]
impl Npc {
    pub(crate) fn rpg_ally(&self) -> bool {
        self.alive()
            && !self.hostile
            && matches!(self.duty, Duty::Follow | Duty::Settled | Duty::Forage)
    }
}

fn is_zero<T: Default + PartialEq>(n: &T) -> bool {
    n == &T::default()
}
impl Npc {
    pub fn equipment_ids(&self) -> impl Iterator<Item = u64> + '_ {
        let items = self.gear.iter().flat_map(NpcGear::ids);
        #[cfg(feature = "lua")]
        let items = items.chain(self.rpg.and_then(|p| p.interface));
        items
    }
    pub fn quests(&self) -> impl Iterator<Item = &Quest> {
        self.quest.iter().chain(&self.other_quests)
    }

    fn quests_mut(&mut self) -> impl Iterator<Item = &mut Quest> {
        self.quest.iter_mut().chain(&mut self.other_quests)
    }

    fn select_quest(&mut self, index: usize) -> Result<()> {
        if index > 0 {
            let current = self.quest.as_mut().context("no mission")?;
            let selected = self
                .other_quests
                .get_mut(index - 1)
                .context("invalid mission index")?;
            std::mem::swap(current, selected);
        }
        Ok(())
    }

    pub fn balance(&self) -> i64 {
        i64::from(self.credit) - i64::from(self.debt)
    }
    fn earn(&mut self, amount: u32) -> Result<()> {
        let paid = amount.min(self.debt);
        self.debt -= paid;
        self.credit = self
            .credit
            .checked_add(amount - paid)
            .context("too much credit")?;
        Ok(())
    }
    /// Pay with the credit first. The player owes the rest.
    fn borrow(&mut self, amount: u32) -> Result<()> {
        let paid = amount.min(self.credit);
        self.credit -= paid;
        let debt = self.debt.checked_add(amount - paid);
        self.debt = debt.context("too much debt")?;
        Ok(())
    }
    pub fn alive(&self) -> bool {
        self.hp > 0
    }
    pub fn max_hp(&self) -> u16 {
        self.features.build.unwrap_or_else(|| self.plain_hp())
    }
    /// The health limit without the traits of the class.
    fn plain_hp(&self) -> u16 {
        60 + 3 * self.strength
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    rules: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    events: Option<events::EventState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scenario: Option<ScenarioMission>,
    /// A profession can add a destination while the scenario has its own goal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profession: Option<ScenarioMission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refuge: Option<Refuge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    analyzer: Option<terminal::Log>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    native_actions: BTreeMap<i32, Vec<native::Action>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    cat_trips: BTreeMap<i32, events::horde::CatTrip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ranch: Option<Ranch>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    ranch_receipts: BTreeMap<String, Option<ranch_works::Receipt>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    supply_drop: Option<SupplyDrop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hospital: Option<HospitalProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    convoy: Option<convoy::Convoy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    factory: Option<MerchantCamp>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    cabin_stocked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    web_rolls: Option<Random>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    talk: Option<talk::Memory>,
    npcs: Vec<Npc>,
    factions: BTreeMap<String, Reputation>,
    // Only ordinary gifts and failures can change these after a departure.
    // Keep the issued baseline separately checkable against the BN template.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    solo_relations: BTreeMap<String, Reputation>,
    camps: BTreeMap<String, Camp>,
    populated: BTreeSet<String>,
    recipes: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    rescued: BTreeMap<String, usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    random: Option<Box<random::RandomNpcs>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    distant: Vec<distant::Distant>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    waiting_followers: BTreeSet<u32>,
}

#[derive(Debug, Clone)]
pub(super) struct Community {
    data: CommunityCatalog,
    teacher_seed: Option<u64>,
    horde_site: Option<std::sync::Arc<events::horde::Site>>,
    pack_sites: BTreeMap<String, std::sync::Arc<events::horde::Site>>,
    original_cats: Option<std::sync::Arc<events::horde::OriginalCats>>,
    origin: Option<std::sync::Arc<events::Origin>>,
    // Native residents are placed before the campaign chooses its web rules.
    imported_webs: Vec<(u32, u8, bool)>,
    medicine: BTreeMap<u64, String>,
    /// What residents did in the last action, and who is on the way.
    pub(super) deeds: Vec<ResidentDeed>,
    errands: BTreeSet<u32>,
    /// Where a refugee center can be placed, until the next command.
    offered_refuge: Option<i32>,
    /// Bleeding on arrival, before combat advances each effect's clock.
    /// Distant residents already keep their complete imported profiles.
    starting_bleeds: BTreeMap<u32, Vec<body::Affliction>>,
    /// Unplaced distant BN residents as imported, for restore validation.
    distant_start: BTreeMap<i32, distant::Distant>,
    /// Pre-imported parked-zone absent followers waiting for first entry.
    waiting_start: BTreeSet<u32>,
    pub(super) state: State,
}

impl Community {
    pub(super) fn distant_for_template(&self, template: &str) -> Option<&distant::Distant> {
        let bn_id: i32 = template.strip_prefix("bn_resident_")?.parse().ok()?;
        self.distant_start.get(&bn_id)
    }
}

fn distance(from: Point, to: Point) -> u16 {
    from.x.abs_diff(to.x).max(from.y.abs_diff(to.y))
}

impl World<'_> {
    pub fn enable_community(&mut self, data: &CommunityCatalog) -> Result<()> {
        ensure!(
            self.community.is_none() && self.elapsed_moves == 0 && self.hp > 0,
            "community needs a live new world"
        );
        let factions = data
            .factions()
            .iter()
            .map(|(id, group)| (id.clone(), group.into()))
            .collect();
        let mut fingerprint = crate::fingerprint::Fingerprint::new();
        fingerprint.record(&(data.0.hash, self.map.catalog().needs_rates()))?;
        let items = self.map.catalog().item_definitions();
        for item in items.filter(|d| !crate::catalog::additions::is_newer(&d.id, self.wave)) {
            fingerprint.record(&(&item.id, item.price_postapoc.unwrap_or(item.price)))?;
        }
        // What a resident dodges with is not part of the class record. A
        // class without rules of its own for it adds nothing.
        if self.in_wave(super::gates::COMBAT_LINE_OF_FIRE) {
            let own = |class: &data::Class| !class.dexterity.plain() || !class.teacher.plain();
            for (id, class) in data.classes().iter().filter(|(_, class)| own(class)) {
                fingerprint.record(&(id, &class.dexterity, &class.teacher))?;
            }
        }
        if self.in_wave(super::gates::NPC_SURVIVAL) {
            let catalog = self.map.catalog();
            let rate = catalog.resident_healing_rate();
            if rate != 0.0002 || !catalog.resident_food() {
                fingerprint.record(&("resident recovery", rate, catalog.resident_food()))?;
            }
        }
        self.community = Some(Community {
            data: data.clone(),
            teacher_seed: None,
            horde_site: None,
            pack_sites: BTreeMap::new(),
            original_cats: None,
            origin: None,
            imported_webs: Vec::new(),
            medicine: BTreeMap::new(),
            deeds: Vec::new(),
            errands: BTreeSet::new(),
            offered_refuge: None,
            starting_bleeds: BTreeMap::new(),
            distant_start: BTreeMap::new(),
            waiting_start: BTreeSet::new(),
            state: State {
                rules: fingerprint.finish(),
                factions,
                ..State::default()
            },
        });
        Ok(())
    }
    pub fn community_enabled(&self) -> bool {
        self.community.is_some()
    }
    pub fn npcs(&self) -> impl Iterator<Item = &Npc> {
        self.community.iter().flat_map(|c| &c.state.npcs)
    }
    pub fn npc(&self, id: u32) -> Option<&Npc> {
        self.community
            .as_ref()?
            .state
            .npcs
            .get(id.checked_sub(1)? as usize)
    }
    pub fn npc_at(&self, position: Point) -> Option<&Npc> {
        self.npc_in_zone(self.active_zone(), position)
    }
    /// The monster faction of a resident, from its faction's `mon_faction`.
    pub(in crate::world) fn resident_monster_faction(&self, npc: &Npc) -> &str {
        self.community
            .as_ref()
            .and_then(|c| c.state.faction_rule(&c.data, &npc.faction))
            .map_or("human", |f| f.monsters.as_str())
    }
    /// Sorted `(faction_id, mon_faction)` pairs for the snapshot rules hash.
    pub(in crate::world) fn faction_monsters(&self) -> Vec<(&str, &str)> {
        let arrivals = self.random_npc_factions();
        self.community
            .as_ref()
            .into_iter()
            .flat_map(|c| {
                c.data
                    .factions()
                    .iter()
                    .map(|(id, f)| (id.as_str(), f.monsters.as_str()))
            })
            .filter(|(id, _)| !arrivals.contains(id))
            .collect()
    }
    pub(super) fn npc_in_zone(&self, zone: &str, position: Point) -> Option<&Npc> {
        self.npcs()
            .find(|n| n.alive() && n.position == position && n.zone == zone)
    }
    pub fn camps(&self) -> impl Iterator<Item = &Camp> {
        self.community.iter().flat_map(|c| c.state.camps.values())
    }
    pub fn camp(&self) -> Option<&Camp> {
        self.community.as_ref()?.state.camps.get(self.active_zone())
    }
    pub fn reputation(&self, faction: &str) -> Option<Reputation> {
        let c = self.community.as_ref()?;
        let mut total = *c
            .state
            .solo_relations
            .get(faction)
            .or_else(|| c.state.factions.get(faction))?;
        if let Some(gain) = c
            .state
            .events
            .as_ref()
            .and_then(|s| s.standing_gain(faction))
        {
            let add = |base: i16| {
                i32::from(base)
                    .saturating_add(gain)
                    .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
            };
            total.likes = add(total.likes);
            total.respect = add(total.respect);
            total.power = Some(
                c.state
                    .faction_rule(&c.data, faction)?
                    .power
                    .saturating_add(gain),
            );
        }
        Some(total)
    }
    pub fn community_recipes(&self) -> impl Iterator<Item = &str> {
        self.community
            .iter()
            .flat_map(|c| c.state.recipes.iter().map(String::as_str))
    }

    pub fn learned_from_npcs(&self, recipe: &str) -> bool {
        self.community
            .as_ref()
            .is_some_and(|c| c.state.recipes.contains(recipe))
    }
    pub fn npc_quest(&self, id: u32) -> Option<&MissionDefinition> {
        self.npc_quest_at(id, 0)
    }
    pub fn npc_quest_at(&self, id: u32, index: usize) -> Option<&MissionDefinition> {
        let quest = self.npc(id)?.quests().nth(index)?;
        self.community.as_ref()?.data.missions().get(&quest.id)
    }
    pub(in crate::world) fn npc_mut(&mut self, id: u32) -> &mut Npc {
        &mut self.community.as_mut().expect("registered NPC").state.npcs[id as usize - 1]
    }
    pub(in crate::world) fn npc_square_free(&self, p: Point) -> bool {
        p != self.player
            && self.map.standing_cost(p).is_some()
            && self.npc_at(p).is_none()
            && self.vehicle_at(p).is_none()
            && !self.zombies.iter().any(|z| z.position == p)
            && self
                .map
                .at(p)
                .is_some_and(|c| !c.terrain.flags.contains("DEEP_WATER"))
    }
    /// Whether an import can put a passenger of an aircraft here. The fleet
    /// arrives after the people.
    fn imported_aloft(&self, zone: &str, p: Point) -> bool {
        self.elapsed_moves == 0
            && zone == self.active_zone()
            && p != self.player
            && self.may_hover(&self.map, p)
            && self.npc_at(p).is_none()
            && !self.zombies.iter().any(|z| z.position == p)
    }
    /// Where a resident can walk, which includes a parked vehicle. Nobody is
    /// put there: that is [`Self::npc_square_free`].
    fn npc_can_enter(&self, p: Point) -> bool {
        p != self.player
            && self.foothold(p).is_some()
            && self.npc_at(p).is_none()
            && !self.zombies.iter().any(|z| z.position == p)
            && self
                .map
                .at(p)
                .is_some_and(|c| !c.terrain.flags.contains("DEEP_WATER"))
    }
    /// The nearest free square of the deck on which somebody arrives.
    pub(in crate::world) fn near_on_deck(&self, at: Point) -> Option<Point> {
        let own = self.vehicle_at(at).filter(|v| v.has_decks())?;
        own.parts
            .iter()
            .filter_map(|p| own.position(p.offset))
            .filter(|&p| distance(p, at) <= 3 && self.npc_can_enter(p))
            .min_by_key(|&p| (distance(p, at), p.y, p.x))
    }
    fn near_free(&self, at: Point, radius: u16) -> Option<Point> {
        (at.y.saturating_sub(radius)..=at.y.saturating_add(radius))
            .flat_map(|y| {
                (at.x.saturating_sub(radius)..=at.x.saturating_add(radius))
                    .map(move |x| Point { x, y })
            })
            .filter(|&p| self.npc_square_free(p))
            .min_by_key(|&p| (distance(p, at), p.y, p.x))
    }
    /// Whether `template` is a known NPC template id in the loaded community catalog.
    pub(in crate::world) fn has_npc_template(&self, template: &str) -> bool {
        self.community
            .as_ref()
            .is_some_and(|c| c.data.templates().contains_key(template))
    }

    /// A manual placement is exact. Seeded template rolls use a separate
    /// stream and never perturb the player's combat or loot sequence.
    pub fn spawn_npc(&mut self, template: &str, at: Point) -> Result<u32> {
        ensure!(self.hp > 0, "the survivor is dead");
        self.spawn_npc_seeded(template, at, self.combat.0)
    }
    fn spawn_npc_seeded(&mut self, template: &str, at: Point, seed: u64) -> Result<u32> {
        self.spawn_npc_on(template, at, seed, self.active_zone().to_owned())
    }
    pub(super) fn spawn_npc_on(
        &mut self,
        template: &str,
        at: Point,
        seed: u64,
        zone: String,
    ) -> Result<u32> {
        let c = self.community.as_ref().context("community disabled")?;
        ensure!(
            c.state.npcs.len() < MAX_NPCS
                && (self.spawn_square_free(&zone, at) || self.imported_aloft(&zone, at)),
            "blocked NPC position"
        );
        let rule = c
            .data
            .templates()
            .get(template)
            .context("unknown NPC template")?;
        let class = &c.data.classes()[&rule.class];
        let faction_id = c
            .state
            .initial_faction(rule, self.zone_map(&zone).context("missing NPC zone")?);
        let faction = c
            .data
            .factions()
            .get(faction_id)
            .context("unknown NPC faction")?;
        let id = c.state.npcs.len() as u32 + 1;
        let mut rolls = Random(seed ^ 0x6e70_635f_7370_6177 ^ u64::from(id));
        let [low, high] = class.strength.map(i32::from);
        let strength = (8 + low + rolls.below((high - low + 1) as u64) as i32).clamp(1, 40) as u16;
        let hostile = rule.hostile || faction.hostile;
        let mut stock = BTreeMap::new();
        let items = self.map.catalog();
        if !hostile {
            let group = class
                .shop
                .as_deref()
                .filter(|g| items.item_groups.contains(g));
            // BN gives a shop the goods of its group and nothing else.
            let restocks = self.in_wave(super::gates::NPC_TRADE_RESTOCK);
            let shop = restocks && group.is_some_and(|g| g != "EMPTY_GROUP");
            let idle = self.trades_by_talk() && !self.topic_trades(&rule.chat);
            let mut contents = if shop || idle {
                Vec::new()
            } else {
                vec![
                    ("bandages".to_owned(), 1),
                    ("jerky".to_owned(), 2),
                    ("light_disposable_cell".to_owned(), 1),
                ]
            };
            if let Some(group) = group {
                contents.extend(items.roll_death_drops(Some(group), &[], &mut rolls)?);
            }
            if shop {
                contents.retain(|(id, _)| items.spawn_enabled(crate::SpawnKind::Item, id));
            }
            for (name, count) in contents {
                if count == 0 || stock.len() >= MAX_STOCK || self.trade_base(&name).is_none() {
                    continue;
                }
                let n = stock.entry(name).or_insert(0u16);
                *n = n.saturating_add(count.min(u32::from(u16::MAX)) as u16);
            }
        }
        let needs = Needs::new(rolls.next());
        let shop_seed = self
            .in_wave(super::gates::NPC_TRADE_RESTOCK)
            .then(|| rolls.next());
        let class_id = rule.class.clone();
        let mut npc = Npc {
            script_values: BTreeMap::new(),
            #[cfg(feature = "lua")]
            rpg: None,
            id,
            template: template.into(),
            name: rule.name.clone(),
            zone,
            faction: faction_id.to_owned(),
            position: at,
            hp: 60 + 3 * strength,
            strength,
            webbed: 0,
            web_walker: false,
            hostile,
            field_role: None,
            duty: Duty::Guard,
            needs,
            quest: rule.mission.clone().map(Quest::offered),
            other_quests: Vec::new(),
            native_contact: None,
            completed: BTreeSet::new(),
            credit: 0,
            debt: 0,
            gear: None,
            stock,
            stocked_items: Vec::new(),
            kills: 0,
            food_kcal: 0,
            water: 0,
            moves: 0,
            features: Features::default(),
        };
        if !template.starts_with("bn_resident_") {
            npc.gear = self.roll_npc_outfit(&class_id, &npc, seed)?;
        }
        #[cfg(feature = "lua")]
        self.lua_actor_event(crate::mods::Event::Npc(&npc.name, false))?;
        self.community
            .as_mut()
            .expect("enabled")
            .state
            .npcs
            .push(npc);
        self.settle_build(id);
        self.enter_resident_web(id);
        if let Some(seed) = shop_seed {
            self.open_shop(id, seed);
        }
        Ok(id)
    }

    /// Return the projected section for a scenario, a frontier sector or
    /// a generated floor. Multi-section buildings supply their own layout.
    pub fn populate_residents(
        &mut self,
        building: Option<&[SiteSection]>,
        seed: u64,
    ) -> Result<Vec<u32>> {
        let section = self.map.section.clone();
        self.populate_sections(building.unwrap_or(section.as_slice()), seed, true)
    }

    /// Populate a scenario area before arrival. A distant NPC should be
    /// visible, but no mission has been visited by the survivor yet.
    pub(in crate::world) fn populate_neighbor_residents(&mut self, seed: u64) -> Result<()> {
        let sections = self.map.floor_sections.clone();
        self.populate_sections(&sections, seed, false)?;
        Ok(())
    }

    /// A single unrotated sector with a named mapgen definition.
    pub fn populate_npcs(&mut self, map_id: &str, seed: u64) -> Result<Vec<u32>> {
        self.populate_sections(
            &[SiteSection {
                map: map_id.into(),
                origin: Point { x: 0, y: 0 },
                turns: 0,
            }],
            seed,
            true,
        )
    }

    /// Register all residents of one floor together, including rotated
    /// sibling sections. Re-entering never replaces a casualty or recruit.
    fn populate_sections(
        &mut self,
        sections: &[SiteSection],
        seed: u64,
        entered: bool,
    ) -> Result<Vec<u32>> {
        let c = self.community.as_ref().context("community disabled")?;
        let zone = self.active_zone().to_owned();
        if c.state.populated.contains(&zone) {
            if !entered {
                return Ok(vec![]);
            }
            if self.map.floor_sections.iter().any(|s| {
                matches!(
                    s.map.as_str(),
                    "robofachq_surface_entrance" | "ranch_camp_67"
                )
            }) || self.needs_cabin_stock(&c.state)
            {
                let mut next = self.clone();
                let mut ids = Vec::new();
                next.populate_factory(&mut ids, seed, false)?;
                next.stock_cabin()?;
                next.populate_ranch_arrivals(&mut ids)?;
                next.update_objectives()?;
                *self = next;
                return Ok(ids);
            }
            self.update_objectives()?;
            return Ok(vec![]);
        }
        let mut next = self.clone();
        let mut ids = Vec::new();
        next.populate_claimed_bay()?;
        next.populate_camp_upgrades()?;
        next.populate_worksites()?;
        next.stock_cabin()?;
        // BN calls place_npc without force for both mapgen records and
        // map extras. Keep explicit spawns and quest updates independent.
        let static_npcs = self.scenario_origin().is_none()
            || self.map.catalog().options().bool("STATIC_NPC") != Some(false);
        let sections = if static_npcs { sections } else { &[] };
        for section in sections {
            for (template, local) in c.data.0.placements.get(&section.map).into_iter().flatten() {
                if self.start_issuer_present(template) {
                    continue;
                }
                // Dave and the merchant have already met the survivor in
                // the first two areas. Both have original placements here.
                if matches!(template.as_str(), "evac_merchant" | "refugee_beggar2")
                    && section.map == "evac_center_18"
                    && c.data.permission_region().is_some()
                    && self.npcs().any(|n| n.template == *template)
                {
                    continue;
                }
                // The merchant's own delivery route includes the original
                // southern entrance. Keep its existing issuer at the shelter.
                if template == "evac_merchant"
                    && section.map == "evac_center_18"
                    && c.data.solar_region().is_some()
                    && self.npcs().any(|n| n.template == *template)
                {
                    continue;
                }
                // The original merchant issues the job at the shelter.
                if template == "NPC_lumbermill_merchant"
                    && section.map == "lumbermill_1_1_ocu"
                    && self
                        .mission_definition(lumbermill::BLANKETS)
                        .is_some_and(|job| !job.site.worksites.is_empty())
                    && self.npcs().any(|n| n.template == *template)
                {
                    continue;
                }
                // The broker in the shelter already owns the refurbishment
                // chain. A second copy would offer previously paid work again.
                if template == "NPC_homeless_broker"
                    && section.map == "homelesscamp"
                    && self
                        .mission_definition("MISSION_BUILD_CAMP_6")
                        .is_some_and(|job| !job.site.camp.is_empty())
                    && self.npcs().any(|n| n.template == *template)
                {
                    continue;
                }
                // This intercom already speaks for the same physical Hub
                // through the campaign's shelter contact.
                if template == "robofac_intercom"
                    && self.npcs().any(|n| {
                        n.template == *template
                            && n.quests()
                                .any(|q| q.id.starts_with("MISSION_ROBOFAC_INTERCOM_"))
                    })
                {
                    continue;
                }
                if !c.data.templates().contains_key(template) {
                    continue;
                }
                let at = section
                    .translate(*local)
                    .context("invalid NPC map coordinates")?;
                if let Some(p) = next.near_free(at, 2) {
                    ids.push(next.spawn_npc_seeded(template, p, seed)?);
                }
            }
        }
        if static_npcs && next.in_wave(super::gates::W_EXTRAS_WRECKS) {
            let residents: Vec<_> = next
                .annotated_map()
                .into_iter()
                .flat_map(|map| map.annotations())
                .filter_map(|entry| match entry.note {
                    crate::annotations::Note::Resident { template } => {
                        Some((entry.position, template))
                    }
                    _ => None,
                })
                .collect();
            let allowed: Vec<_> = residents
                .into_iter()
                .filter(|(_, template)| {
                    next.community
                        .as_ref()
                        .expect("enabled")
                        .data
                        .templates()
                        .contains_key(*template)
                })
                .collect();
            for (index, (at, template)) in allowed.into_iter().enumerate() {
                if next.community.as_ref().expect("enabled").state.npcs.len() >= MAX_NPCS {
                    break;
                }
                if let Some(p) = next.near_free(at, 2) {
                    let person_seed =
                        Random(seed ^ 0x7265_7369_6465_6e74_u64.wrapping_add(index as u64)).next();
                    ids.push(next.spawn_npc_seeded(template, p, person_seed)?);
                }
            }
        }
        next.community
            .as_mut()
            .expect("enabled")
            .state
            .populated
            .insert(zone);
        next.register_convoy()?;
        next.populate_factory(&mut ids, seed, true)?;
        next.populate_ranch(&mut ids)?;
        next.populate_ranch_arrivals(&mut ids)?;
        next.populate_drop(&mut ids)?;
        if entered {
            next.see_new_works();
            next.update_objectives()?;
        }
        *self = next;
        Ok(ids)
    }

    /// Campaign initialization registers even empty areas. A missing entry
    /// would repopulate a previously visited zone after loading the save.
    pub(in crate::world) fn register_bare_community(&mut self, id: &str) {
        if let Some(c) = &mut self.community {
            c.state.populated.insert(id.to_owned());
        }
    }

    pub(in crate::world) fn forget_community(&mut self, id: &str) {
        if let Some(c) = &mut self.community {
            c.state.populated.remove(id);
        }
    }

    pub fn validate_resident_zones(&self) -> Result<()> {
        if let Some(c) = &self.community {
            let pocket_ok = self.in_wave(crate::world::gates::ITEMS_POCKET_DIMENSION);
            ensure!(
                self.visited_zones()
                    .filter(|zone| !(pocket_ok && self.pocket_boundary(zone).is_some()))
                    .all(|zone| c.state.populated.contains(zone)),
                "missing NPC population record"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        annotations::Note,
        character::StartLocation,
        overmap::{OterMatch, ScenarioStart, TerrainTarget},
        Catalog, MapSpec, Survivor, Wave,
    };
    use serde_json::json;

    /// Toggle BN's static NPC option on the same field. Both mapgen and
    /// extras obey it, while explicit spawns, zone registration and older
    /// campaigns keep their existing behavior.
    #[test]
    fn scenario_static_npcs_follow_the_world_option() -> Result<()> {
        for enabled in [false, true] {
            let rows = json!([
                {"type":"terrain","id":"t_rock","name":"rock","symbol":"#","move_cost":0},
                {"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2},
                {"type":"EXTERNAL_OPTION","name":"STATIC_NPC","stype":"bool","value":enabled},
                {"type":"EXTERNAL_OPTION","name":"CITY_SIZE","stype":"int","value":0},
                {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
                {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
                {"type":"npc","id":"guard","class":"helper","faction":"camp"},
                {"type":"mapgen","method":"json","om_terrain":"field","object":{
                    "fill_ter":"t_dirt","place_npcs":[{"class":"guard","x":2,"y":3}]
                }}
            ]);
            let dir = std::env::temp_dir().join(format!("crt-static-npcs-{}", std::process::id()));
            std::fs::create_dir(&dir)?;
            std::fs::write(dir.join("field.json"), rows.to_string())?;
            let loaded = Catalog::load_with_start_maps(&dir);
            std::fs::remove_dir_all(dir)?;
            let (data, maps) = loaded?;
            let location = StartLocation {
                flags: ["ALLOW_OUTSIDE".into()].into(),
                absolute_place_location: Default::default(),
                targets: vec![TerrainTarget {
                    name: "field".into(),
                    matching: OterMatch::Type,
                }],
            };
            let (mut world, _) = World::new_scenario(
                &data,
                &maps,
                ScenarioStart {
                    seed: 42,
                    location: &location,
                    bordered: false,
                    map_extra: None,
                    survivor: Survivor::new(&data),
                    wave: Wave::CURRENT,
                },
            )?;
            world.enable_community(data.community_catalog()?)?;
            world
                .map
                .add_annotation(Point { x: 57, y: 56 }, Note::Resident { template: "guard" });
            let sections = world.scenario_sections().unwrap();
            let fields = sections.iter().filter(|s| s.map == "field").count();
            assert!(fields > 0);
            let residents = world.populate_residents(Some(&sections), 42)?;
            assert_eq!(residents.len(), if enabled { fields + 1 } else { 0 });
            world.validate_resident_zones()?;
            assert!(world.populate_residents(Some(&sections), 42)?.is_empty());
            let at = world.near_free(world.player(), 2).unwrap();
            world.spawn_npc("guard", at)?;
            assert_eq!(world.npcs().count(), residents.len() + 1);

            let spec: MapSpec = serde_json::from_value(json!({
                "rows": vec!["......"; 6], "fill_ter": "t_dirt"
            }))?;
            let mut legacy = World::new(spec.build(&data)?, Point { x: 0, y: 0 })?;
            legacy.enable_community(data.community_catalog()?)?;
            assert_eq!(legacy.populate_npcs("field", 42)?.len(), 1);
        }
        Ok(())
    }
}
