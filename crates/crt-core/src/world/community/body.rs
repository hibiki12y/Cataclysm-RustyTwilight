//! What a resident brings along beyond one number of health: health per body
//! part, effects, implants, mutations, follower rules, a guard post, the next
//! restock and a companion mission. Only an import gives a resident such a
//! profile. Without one, health is the single number of earlier releases.
//!
//! With health per part, `Npc::hp` follows from the torso and the head, and
//! [`World::hurt_part`] and [`World::heal_resident`] are its only writers.
//! Effects, implants, mutations, rules, post, restock and errand are stored
//! here and applied by later packages.
use super::super::gates;
use super::features::{Case, Feature};
use super::{Npc, World};
use crate::{catalog::EffectKind, BodyPart, MOVES_PER_TURN};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

/// The body parts of BN in the order of its numbers, and the whole body.
pub(super) const PARTS: [&str; 13] = [
    "torso", "head", "eyes", "mouth", "arm_l", "arm_r", "hand_l", "hand_r", "leg_l", "leg_r",
    "foot_l", "foot_r", "num_bp",
];
/// Effects that another part of a resident's record already holds.
const OWNED_EFFECTS: [&str; 4] = ["webbed", "asked_to_train", "infection", "disabled"];
const MAX_ROWS: usize = 4096;
const MAX_PART_HP: u16 = 9999;
/// Thirty days: three days at the largest `RESTOCK_DELAY_MULT` of BN.
const MAX_RESTOCK_WAIT: u64 = 30 * 86_400 * MOVES_PER_TURN as u64;

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parts: Option<Parts>,
    /// Sorted by effect and body part.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub afflictions: Vec<Affliction>,
    /// In the order of BN. A module can occur more than once.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub implants: Vec<ResidentImplant>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power: Option<Power>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub mutations: BTreeMap<String, ResidentTrait>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules: Option<Rules>,
    /// The guard post as an absolute BN map square.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post: Option<[i32; 3]>,
    /// When the shop stocks up next, on the world clock in moves. `None`: now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restock: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errand: Option<Errand>,
}

/// The six main parts of BN, in the order of [`BodyPart::MAIN`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Parts([ResidentPart; 6]);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResidentPart {
    pub hp: u16,
    /// As BN saved it. It holds traits and skill boosts, so `Npc::max_hp`
    /// can differ.
    pub max: u16,
    /// A limb that reached zero stays broken until it is whole again.
    #[serde(default, skip_serializing_if = "is_default")]
    pub broken: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Affliction {
    pub id: String,
    /// A BN body part, or `num_bp` for the whole body.
    pub part: String,
    /// The world clock in moves when `seconds` and `intensity` were read.
    pub start: u64,
    /// Time left at `start`. A permanent effect keeps its count.
    pub seconds: u32,
    pub intensity: u16,
    /// The flag of the effect or of its type.
    #[serde(default, skip_serializing_if = "is_default")]
    pub permanent: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResidentImplant {
    pub id: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub powered: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub charge: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ammo: Option<Ammo>,
    /// On the world clock in moves. Zero: it works.
    #[serde(default, skip_serializing_if = "is_default")]
    pub disabled_until: u64,
    /// Percent of the power below which it starts by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_start: Option<u8>,
    /// Joules in the module itself.
    #[serde(default, skip_serializing_if = "is_default")]
    pub energy: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ammo {
    pub id: String,
    pub count: u32,
}

/// Bionic power in joules.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Power {
    pub joules: u64,
    pub limit: u64,
}

/// BN keeps base traits and current mutations apart.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResidentTrait {
    #[serde(skip_serializing_if = "is_default")]
    pub base: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub current: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub active: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub charge: i32,
}

/// A companion mission. Only old BN saves have one.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Errand {
    pub mission: String,
    pub role: String,
    /// An overmap tile.
    pub place: [i32; 3],
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Engagement {
    None,
    Close,
    Weak,
    Hit,
    All,
    FreeFire,
    NoMove,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Aim {
    WhenConvenient,
    Spray,
    Precise,
    StrictlyPrecise,
}

/// The follower rules of BN in the order of its bits.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AllyRule {
    UseGuns,
    UseGrenades,
    UseSilent,
    AvoidFriendlyFire,
    AllowPickUp,
    AllowBash,
    AllowSleep,
    AllowComplain,
    AllowPulp,
    CloseDoors,
    FollowClose,
    AvoidDoors,
    HoldTheLine,
    IgnoreNoise,
    ForbidEngage,
    FollowDistance2,
    MoveOwnPace,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub engagement: Engagement,
    pub aim: Aim,
    /// Percent of bionic power to keep back.
    pub reserve: u8,
    /// Percent of bionic power below which to recharge.
    pub recharge: u8,
    pub on: BTreeSet<AllyRule>,
    /// The overrides that are enabled. They decide instead of `on`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub forced: BTreeMap<AllyRule, bool>,
    /// A later match wins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pickup: Vec<PickupRule>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PickupRule {
    pub rule: String,
    pub active: bool,
    pub exclude: bool,
}

/// The rules of a new NPC in BN.
impl Default for Rules {
    fn default() -> Self {
        use AllyRule::*;
        Self {
            engagement: Engagement::Close,
            aim: Aim::WhenConvenient,
            reserve: 50,
            recharge: 50,
            on: BTreeSet::from([
                UseGuns,
                UseGrenades,
                AvoidFriendlyFire,
                AllowComplain,
                AllowPulp,
                FollowDistance2,
            ]),
            forced: BTreeMap::new(),
            pickup: Vec::new(),
        }
    }
}

impl Rules {
    /// All 17 follower rule flags in BN bit order.
    pub const ALL_RULES: [AllyRule; 17] = [
        AllyRule::UseGuns,
        AllyRule::UseGrenades,
        AllyRule::UseSilent,
        AllyRule::AvoidFriendlyFire,
        AllyRule::AllowPickUp,
        AllyRule::AllowBash,
        AllyRule::AllowSleep,
        AllyRule::AllowComplain,
        AllyRule::AllowPulp,
        AllyRule::CloseDoors,
        AllyRule::FollowClose,
        AllyRule::AvoidDoors,
        AllyRule::HoldTheLine,
        AllyRule::IgnoreNoise,
        AllyRule::ForbidEngage,
        AllyRule::FollowDistance2,
        AllyRule::MoveOwnPace,
    ];

    pub fn allows(&self, rule: AllyRule) -> bool {
        self.forced
            .get(&rule)
            .copied()
            .unwrap_or_else(|| self.on.contains(&rule))
    }

    /// BN `toggle_npc_rule`: reads the effective value (with override) and
    /// sets the underlying flag to its opposite.
    pub fn toggle(&mut self, rule: AllyRule) {
        if self.allows(rule) {
            self.on.remove(&rule);
        } else {
            self.on.insert(rule);
        }
    }

    /// BN temporary order: removes a matching override, otherwise sets it.
    pub fn force_toggle(&mut self, rule: AllyRule, state: bool) {
        if self.forced.get(&rule) == Some(&state) {
            self.forced.remove(&rule);
        } else {
            self.forced.insert(rule, state);
        }
    }

    /// BN danger signal: clears all overrides and sets the five emergency ones.
    pub fn danger(&mut self) {
        use AllyRule::*;
        self.forced.clear();
        self.forced.insert(FollowClose, true);
        self.forced.insert(AvoidDoors, true);
        self.forced.insert(HoldTheLine, true);
        self.forced.insert(AllowSleep, false);
        self.forced.insert(CloseDoors, false);
    }

    /// Clear all temporary overrides.
    pub fn clear_forced(&mut self) {
        self.forced.clear();
    }

    /// Force `allow_sleep` off without disturbing other overrides.
    pub fn keep_awake(&mut self) {
        self.forced.insert(AllyRule::AllowSleep, false);
    }

    /// Whether a rule has no reader in CRT yet.
    pub fn idle(rule: AllyRule) -> bool {
        use AllyRule::*;
        matches!(
            rule,
            UseGrenades
                | AvoidFriendlyFire
                | AllowBash
                | AllowPulp
                | AllowComplain
                | IgnoreNoise
                | MoveOwnPace
        )
    }

    pub fn next_engagement(e: Engagement) -> Engagement {
        use Engagement::*;
        match e {
            None => Close,
            Close => Weak,
            Weak => Hit,
            Hit => All,
            All => FreeFire,
            FreeFire => NoMove,
            NoMove => None,
        }
    }

    pub fn next_aim(a: Aim) -> Aim {
        use Aim::*;
        match a {
            WhenConvenient => Spray,
            Spray => Precise,
            Precise => StrictlyPrecise,
            StrictlyPrecise => WhenConvenient,
        }
    }

    pub fn next_reserve(current: u8) -> u8 {
        match current {
            76.. => 75,
            51..=75 => 50,
            26..=50 => 25,
            1..=25 => 0,
            0 => 100,
        }
    }

    pub fn next_recharge(current: u8) -> u8 {
        match current {
            76.. => 75,
            51..=75 => 50,
            26..=50 => 25,
            11..=25 => 10,
            0..=10 => 90,
        }
    }
}

impl Parts {
    /// In the order of [`BodyPart::MAIN`].
    pub fn new(parts: [ResidentPart; 6]) -> Self {
        Self(parts)
    }

    pub fn iter(&self) -> impl Iterator<Item = (BodyPart, ResidentPart)> + '_ {
        BodyPart::MAIN.into_iter().zip(self.0)
    }

    /// The one health value: the worse of torso and head on the scale of the
    /// resident, rounded up, so that only a part at zero means death.
    pub(super) fn vital(&self, scale: u16) -> u16 {
        self.iter()
            .filter(|(part, _)| part.is_vital())
            .map(|(_, p)| (u32::from(p.hp) * u32::from(scale)).div_ceil(u32::from(p.max)) as u16)
            .min()
            .expect("torso and head")
    }

    /// Damage beyond the part is lost, as in BN.
    fn hurt(&mut self, part: BodyPart, damage: u16) {
        let pool = &mut self.0[part.main_index()];
        pool.hp = pool.hp.saturating_sub(damage);
        pool.broken |= pool.hp == 0 && !part.is_vital();
    }

    /// BN `healall`: the same amount for every part. Returns the largest gain.
    fn heal(&mut self, amount: u16) -> u16 {
        let heal = |pool: &mut ResidentPart| {
            let gain = amount.min(pool.max - pool.hp);
            pool.hp += gain;
            pool.broken &= pool.hp < pool.max;
            gain
        };
        self.0.iter_mut().map(heal).max().unwrap_or(0)
    }

    fn valid(&self) -> bool {
        self.iter().all(|(part, p)| {
            (1..=MAX_PART_HP).contains(&p.max)
                && p.hp <= p.max
                && if part.is_vital() {
                    p.hp > 0 && !p.broken
                } else {
                    (p.hp > 0 || p.broken) && (!p.broken || p.hp < p.max)
                }
        })
    }
}

impl Affliction {
    pub(super) fn age(&self, now: u64) -> u64 {
        now.saturating_sub(self.start) / u64::from(MOVES_PER_TURN)
    }

    /// BN removes an effect in the turn after its count reached zero, also a
    /// permanent one that starts there.
    pub(super) fn lasts(&self, now: u64) -> bool {
        (self.permanent && self.seconds > 0) || self.age(now) <= u64::from(self.seconds)
    }

    /// Seconds left. `None` for a permanent effect.
    fn left(&self, now: u64) -> Option<u32> {
        let age = u32::try_from(self.age(now)).unwrap_or(u32::MAX);
        (!self.permanent).then(|| self.seconds.saturating_sub(age))
    }

    /// BN sets the level from the time left whenever that time changes. A buff
    /// of a martial art instead loses one level in each turn that begins with
    /// less than its longest time left (`effect::decay`).
    fn level(&self, kind: &EffectKind, now: u64) -> u16 {
        match self.left(now) {
            Some(_) if kind.fades => {
                let full = u64::from(self.seconds >= kind.max_duration);
                let lost = self.age(now).saturating_sub(full);
                let lost = u16::try_from(lost).unwrap_or(u16::MAX);
                self.intensity.saturating_sub(lost).max(1)
            }
            Some(left) if kind.period > 0 && self.age(now) > 0 => (left / kind.period)
                .saturating_add(1)
                .min(u32::from(kind.max_intensity))
                as u16,
            _ => self.intensity,
        }
    }
}

impl Profile {
    /// What is left of this starting profile at `now`.
    fn remaining(&self, now: u64) -> Option<Self> {
        let mut left = self.clone();
        left.afflictions.retain(|a| a.lasts(now));
        (left != Self::default()).then_some(left)
    }
}

/// One effect of a resident as it stands now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResidentEffect<'a> {
    pub id: &'a str,
    pub part: &'a str,
    /// `None` for a permanent effect.
    pub seconds: Option<u32>,
    pub level: u16,
    /// The BN name of this level. `None` when BN shows nothing.
    pub name: Option<&'a str>,
    /// One name serves every level, so the level is worth showing.
    pub single_name: bool,
    /// Good, bad or mixed. The marks of the AI are none of these.
    pub rated: bool,
}

impl Npc {
    pub fn profile(&self) -> Option<&Profile> {
        self.features.profile.as_deref()
    }

    /// Health that a blow on this part can take.
    pub(in crate::world) fn part_hp(&self, part: BodyPart) -> u16 {
        let parts = self.profile().and_then(|p| p.parts.as_ref());
        parts.map_or(self.hp, |parts| parts.0[part.main_index()].hp)
    }

    /// The whole health of the part that a blow strikes.
    pub(in crate::world) fn part_max(&self, part: BodyPart) -> u16 {
        let parts = self.profile().and_then(|p| p.parts.as_ref());
        parts.map_or_else(|| self.max_hp(), |parts| parts.0[part.main_index()].max)
    }

    /// Seconds left of an effect on a main part, zero without it.
    pub(in crate::world) fn wound(&self, effect: &str, part: BodyPart, now: u64) -> u32 {
        let rows = self.profile().into_iter().flat_map(|p| &p.afflictions);
        rows.filter(|a| a.id == effect && a.part == PARTS[part_number(part)] && a.lasts(now))
            .map(|a| a.left(now).unwrap_or(a.seconds).max(1))
            .max()
            .unwrap_or(0)
    }

    /// A resident without rules of their own follows the defaults of BN.
    pub fn rules(&self) -> Cow<'_, Rules> {
        let own = self.profile().and_then(|p| p.rules.as_ref());
        own.map_or_else(Cow::default, Cow::Borrowed)
    }
}

/// The place of a main part in [`PARTS`].
fn part_number(part: BodyPart) -> usize {
    match part.main() {
        BodyPart::Head => 1,
        BodyPart::ArmL => 4,
        BodyPart::ArmR => 5,
        BodyPart::LegL => 8,
        BodyPart::LegR => 9,
        _ => 0,
    }
}

pub(super) const PROFILE: Feature = Feature {
    name: "profile",
    wave: gates::NPC_IMPORTED_BODY_BODY,
    check: Some(check),
    pass: |w, id, _| w.end_afflictions(id),
    ..Feature::NONE
};

/// Nothing here changes but the health of the parts and the effects that end.
/// Where residents defend, a fight also gives parts to who had none, and
/// starts, adds to and counts down bleeding.
fn check(case: &Case<'_, '_>) -> Result<()> {
    let (npc, now) = (case.npc, case.world.elapsed_moves);
    let saved = npc.profile();
    for a in saved.iter().flat_map(|p| &p.afflictions) {
        let known = case.world.map.catalog().effect_kind(&a.id);
        ensure!(known.is_some(), "unknown resident effect {}", a.id);
    }
    let start = case.start.filter(|_| npc.alive()).and_then(Npc::profile);
    let distant = case
        .start
        .is_none()
        .then(|| case.world.distant_profile_baseline(npc))
        .flatten();
    let cured = npc.features.survival.as_ref().map(|s| s.cured());
    let expected = start.or(distant.as_ref()).and_then(|p| {
        let mut p = p.clone();
        p.afflictions
            .retain(|a| !cured.is_some_and(|c| c.contains(&(a.id.clone(), a.part.clone()))));
        p.remaining(now)
    });
    let fought = case.world.residents_defend() && npc.alive();
    let orders = case.world.orders_enabled();
    let rules_ok = |rules: Option<&Rules>| {
        !orders
            || rules.map_or(true, |r| {
                r.reserve <= 100
                    && r.recharge <= 100
                    && case.world.valid_pickup_rules(npc.id, &r.pickup)
            })
    };
    let valid = match (saved, &expected) {
        (None, None) => true,
        (Some(saved), Some(start)) => {
            let health = match (&saved.parts, &start.parts) {
                (None, None) => true,
                (Some(parts), Some(first)) => {
                    parts.valid()
                        && parts
                            .iter()
                            .zip(first.iter())
                            .all(|(a, b)| a.1.max == b.1.max)
                        && npc.hp == parts.vital(npc.max_hp())
                }
                (Some(parts), None) => fought && new_parts(parts, npc),
                (None, Some(_)) => false,
            };
            let effects = if fought {
                same_effects(saved, start, now)
            } else {
                saved.afflictions == start.afflictions
            };
            health
                && effects
                && saved.implants == start.implants
                && saved.power == start.power
                && saved.mutations == start.mutations
                && (if orders {
                    rules_ok(saved.rules.as_ref())
                } else {
                    saved.rules == start.rules
                })
                && saved.post == start.post
                && saved.restock == start.restock
                && saved.errand == start.errand
        }
        // A fight made parts/bleeding, or orders edited rules.
        (Some(saved), None) if fought || (orders && npc.alive()) => {
            let rules_only = orders && saved.rules.is_some();
            let empty = Profile {
                parts: if fought { saved.parts.clone() } else { None },
                afflictions: if fought {
                    saved.afflictions.clone()
                } else {
                    Vec::new()
                },
                rules: if rules_only {
                    saved.rules.clone()
                } else {
                    None
                },
                ..Profile::default()
            };
            let parts_ok = match &saved.parts {
                Some(p) => fought && new_parts(p, npc),
                None => true,
            };
            parts_ok
                && *saved == empty
                && (saved.parts.is_some() || rules_only)
                && rules_ok(saved.rules.as_ref())
                && same_effects(saved, &Profile::default(), now)
        }
        _ => false,
    };
    ensure!(valid, "invalid resident profile");
    Ok(())
}

/// Parts that a blow gave to a resident who had one number of health.
fn new_parts(parts: &Parts, npc: &Npc) -> bool {
    parts.valid()
        && parts.iter().all(|(_, p)| p.max == npc.max_hp())
        && npc.hp == parts.vital(npc.max_hp())
}

/// All effects but bleeding are those of the start. A bleed of the start stays
/// until its end with at least its level; a new one is on a main part.
fn same_effects(saved: &Profile, start: &Profile, now: u64) -> bool {
    let turn = u64::from(MOVES_PER_TURN);
    let other = |p: &Profile| -> Vec<Affliction> {
        let others = p.afflictions.iter().filter(|a| a.id != "bleed");
        others.cloned().collect()
    };
    let bleeding = |p: &'_ Profile| -> Vec<Affliction> {
        let bleeds = p.afflictions.iter().filter(|a| a.id == "bleed");
        bleeds.cloned().collect()
    };
    let (have, had) = (bleeding(saved), bleeding(start));
    let end = |a: &Affliction| a.start / turn + u64::from(a.seconds);
    other(saved) == other(start)
        && saved
            .afflictions
            .windows(2)
            .all(|a| (&a[0].id, &a[0].part) < (&a[1].id, &a[1].part))
        && have.iter().all(|a| {
            let first = had.iter().find(|b| b.part == a.part);
            let level =
                (1..=3).contains(&a.intensity) || first.is_some_and(|b| b.intensity == a.intensity);
            let main = BodyPart::MAIN.iter().any(|p| p.id() == a.part);
            (main || first.is_some())
                && level
                && (a.seconds <= i32::MAX as u32 || first.is_some_and(|b| a.seconds <= b.seconds))
                && a.start <= now
                && a.lasts(now)
                && (!a.permanent || first.is_some_and(|b| b.permanent))
        })
        && had.iter().all(|b| {
            have.iter().any(|a| {
                a.part == b.part
                    && a.permanent == b.permanent
                    && a.intensity >= b.intensity.min(3)
                    && (a.permanent && a.seconds >= b.seconds || !a.permanent && end(a) >= end(b))
            })
        })
}

/// Parsed `bandaged`/`disinfected` affliction moved into survival dressings.
pub(super) struct Dressing {
    part: BodyPart,
    disinfect: bool,
    seconds: u32,
}

impl World<'_> {
    /// Lose health on one body part. Without health per part it is the single
    /// number. With `hurt_part` and [`World::heal_resident`] nobody else
    /// writes the health of a resident in play.
    pub(in crate::world) fn hurt_part(&mut self, id: u32, part: BodyPart, damage: u16) {
        if self.vanish_hallu_npc(id) {
            return;
        }
        let n = self.npc_mut(id);
        let scale = n.max_hp();
        let profile = n.features.profile.as_deref_mut();
        match profile.and_then(|p| p.parts.as_mut()) {
            Some(parts) => {
                parts.hurt(part.main(), damage);
                n.hp = parts.vital(scale);
            }
            None => n.hp = n.hp.saturating_sub(damage),
        }
        if !n.alive() {
            n.features.ails = None;
            n.features.profile = None;
            n.features.defense = None;
            self.release_resident_gear(id);
        } else {
            if damage > 0 {
                self.wake_resident(id);
            }
            self.resident_harmed(id, part, damage);
        }
    }

    /// Heal one part of a living resident. Without health per part it is the
    /// single number, which stands for the torso.
    pub(in crate::world) fn heal_part(&mut self, id: u32, part: BodyPart, amount: u16) {
        let n = self.npc_mut(id);
        let scale = n.max_hp();
        let profile = n.features.profile.as_deref_mut();
        match profile.and_then(|p| p.parts.as_mut()) {
            Some(parts) => {
                let pool = &mut parts.0[part.main_index()];
                pool.hp = pool.hp.saturating_add(amount).min(pool.max);
                pool.broken &= pool.hp < pool.max;
                n.hp = parts.vital(scale);
            }
            None if part.main() == BodyPart::Torso => {
                n.hp = n.hp.saturating_add(amount).min(scale.max(n.hp));
            }
            None => {}
        }
    }

    /// BN `hurtall` of rot: every part loses the same, and no dressing.
    pub(in crate::world) fn rot_resident(&mut self, id: u32, amount: u16) {
        let n = self.npc_mut(id);
        let scale = n.max_hp();
        let profile = n.features.profile.as_deref_mut();
        match profile.and_then(|p| p.parts.as_mut()) {
            Some(parts) => {
                for part in BodyPart::MAIN {
                    parts.hurt(part, amount);
                }
                n.hp = parts.vital(scale);
            }
            None => n.hp = n.hp.saturating_sub(amount),
        }
        if !n.alive() {
            n.features.profile = None;
            self.release_resident_gear(id);
        }
    }

    /// Take away an effect of one main part. Returns when the longest of them
    /// was read and the name of the part.
    pub(in crate::world) fn remove_affliction(
        &mut self,
        id: u32,
        effect: &str,
        part: BodyPart,
    ) -> Option<(u64, String)> {
        let name = PARTS[part_number(part)];
        let npc = self.npc_mut(id);
        let profile = npc.features.profile.as_deref_mut()?;
        let found = |a: &Affliction| a.id == effect && a.part == name;
        let start = profile.afflictions.iter().find(|a| found(a))?.start;
        profile.afflictions.retain(|a| !found(a));
        if *profile == Profile::default() {
            npc.features.profile = None;
        }
        Some((start, name.to_owned()))
    }

    /// Returns the health gained, on the best healed part.
    pub(in crate::world) fn heal_resident(&mut self, id: u32, amount: u16) -> u16 {
        let n = self.npc_mut(id);
        let scale = n.max_hp();
        let profile = n.features.profile.as_deref_mut();
        match profile.and_then(|p| p.parts.as_mut()) {
            Some(parts) => {
                let gain = parts.heal(amount);
                n.hp = parts.vital(scale);
                gain
            }
            None => {
                let gain = amount.min(scale.saturating_sub(n.hp));
                n.hp += gain;
                gain
            }
        }
    }

    /// Give a resident of a new game what an import brought. Effects are
    /// sorted and, unless permanent, limited to the longest time of their kind.
    // The import of BN saves is the package that calls this.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::world) fn install_profile(&mut self, id: u32, profile: Profile) -> Result<()> {
        self.install_profile_inner(id, profile, false)
    }

    pub(in crate::world) fn install_distant_profile(
        &mut self,
        id: u32,
        profile: Profile,
    ) -> Result<()> {
        self.install_profile_inner(id, profile, true)
    }

    pub(super) fn normalize_profile(
        mut profile: Profile,
        data: &crate::Catalog,
        survival: bool,
    ) -> Result<(Profile, Vec<Dressing>)> {
        profile
            .afflictions
            .sort_by(|a, b| (&a.id, &a.part).cmp(&(&b.id, &b.part)));
        for a in &mut profile.afflictions {
            let kind = data
                .effect_kind(&a.id)
                .with_context(|| format!("unknown resident effect {}", a.id))?;
            ensure!(
                !OWNED_EFFECTS.contains(&a.id.as_str())
                    && PARTS.contains(&a.part.as_str())
                    && a.start == 0
                    && a.intensity > 0
                    && (a.permanent || !kind.permanent),
                "invalid resident effect {}",
                a.id
            );
            if !a.permanent && kind.max_duration > 0 {
                a.seconds = a.seconds.min(kind.max_duration);
            }
        }
        check_values(&profile, data)?;
        // In games with resident recovery the two dressings are state of
        // their own for every part the resident keeps health for.
        let mut dressings = Vec::new();
        let has_parts = profile.parts.is_some();
        if survival {
            profile.afflictions.retain(|a| {
                let disinfect = match a.id.as_str() {
                    "bandaged" => false,
                    "disinfected" => true,
                    _ => return true,
                };
                let part = BodyPart::MAIN
                    .into_iter()
                    .find(|&p| PARTS[part_number(p)] == a.part);
                match part.filter(|&p| has_parts || p == BodyPart::Torso) {
                    Some(part) => {
                        dressings.push(Dressing {
                            part,
                            disinfect,
                            seconds: a.seconds,
                        });
                        false
                    }
                    None => true,
                }
            });
        }
        Ok((profile, dressings))
    }

    fn install_profile_inner(&mut self, id: u32, profile: Profile, distant: bool) -> Result<()> {
        ensure!(
            self.in_wave(gates::NPC_IMPORTED_BODY_BODY)
                && (self.elapsed_moves == 0
                    || (distant && self.in_wave(gates::NPC_DISTANT_FOLLOWERS))),
            "a resident profile needs a new game with its rules"
        );
        let npc = self.npc(id).context("unknown resident")?;
        ensure!(
            npc.alive() && npc.profile().is_none(),
            "a resident takes one profile while alive"
        );
        let (profile, dressings) = Self::normalize_profile(
            profile,
            self.map.catalog(),
            self.in_wave(gates::NPC_SURVIVAL),
        )?;
        if profile == Profile::default() {
            for d in dressings {
                self.keep_dressing(id, d.part, d.disinfect, d.seconds);
            }
            return Ok(());
        }
        // Residents already placed on a parked floor at the start leave
        // the list of distant imports, so keep their baseline here too.
        if self.elapsed_moves == 0 && self.in_wave(gates::NPC_SURVIVAL) {
            let bleeds: Vec<_> = profile
                .afflictions
                .iter()
                .filter(|a| a.id == "bleed")
                .cloned()
                .collect();
            if !bleeds.is_empty() {
                self.community
                    .as_mut()
                    .expect("enabled")
                    .starting_bleeds
                    .insert(id, bleeds);
            }
        }
        let npc = self.npc_mut(id);
        if let Some(parts) = &profile.parts {
            npc.hp = parts.vital(npc.max_hp());
        }
        npc.features.profile = Some(Box::new(profile));
        for d in dressings {
            self.keep_dressing(id, d.part, d.disinfect, d.seconds);
        }
        Ok(())
    }

    fn end_afflictions(&mut self, id: u32) {
        let now = self.elapsed_moves;
        let npc = self.npc_mut(id);
        let Some(profile) = &mut npc.features.profile else {
            return;
        };
        profile.afflictions.retain(|a| a.lasts(now));
        if **profile == Profile::default() {
            npc.features.profile = None;
        }
    }

    /// The effects of a resident at the moment.
    pub fn resident_effects(&self, id: u32) -> Vec<ResidentEffect<'_>> {
        let now = self.elapsed_moves;
        let profile = self.npc(id).and_then(Npc::profile);
        let afflictions = profile.into_iter().flat_map(|p| &p.afflictions);
        let dressings = self.dressing_effects(id).into_iter();
        let dressings = dressings.filter_map(|(second, part, seconds, level)| {
            let id = if second { "disinfected" } else { "bandaged" };
            let kind = self.map.catalog().effect_kind(id)?;
            Some(ResidentEffect {
                id,
                part: PARTS[part_number(part)],
                seconds: Some(seconds),
                level,
                name: kind.name(level),
                single_name: kind.names.len() == 1,
                rated: kind.rated,
            })
        });
        let others = afflictions.filter(|a| a.lasts(now)).filter_map(|a| {
            let kind = self.map.catalog().effect_kind(&a.id)?;
            let level = a.level(kind, now);
            Some(ResidentEffect {
                id: &a.id,
                part: &a.part,
                seconds: a.left(now),
                level,
                name: kind.name(level),
                single_name: kind.names.len() == 1,
                rated: kind.rated,
            })
        });
        let doses = self
            .npc(id)
            .and_then(|n| n.features.survival.as_deref())
            .into_iter()
            .flat_map(|state| state.dose_effects(now))
            .filter_map(|(id, seconds)| {
                let kind = self.map.catalog().effect_kind(id)?;
                Some(ResidentEffect {
                    id,
                    part: "num_bp",
                    seconds: Some(seconds),
                    level: 1,
                    name: kind.name(1),
                    single_name: kind.names.len() == 1,
                    rated: kind.rated,
                })
            });
        dressings.chain(others).chain(doses).collect()
    }
}

/// Everything about a new profile but its effects.
fn check_values(profile: &Profile, data: &crate::Catalog) -> Result<()> {
    let id = |s: &str| (1..=256).contains(&s.len()) && !s.chars().any(char::is_control);
    let coordinates = |[x, y, z]: [i32; 3]| {
        let flat = 1 << 30;
        (-flat..=flat).contains(&x) && (-flat..=flat).contains(&y) && (-10..=10).contains(&z)
    };
    let rows = [
        profile.afflictions.len(),
        profile.implants.len(),
        profile.mutations.len(),
        profile.rules.as_ref().map_or(0, |r| r.pickup.len()),
    ];
    let unique = profile
        .afflictions
        .windows(2)
        .all(|a| (&a[0].id, &a[0].part) != (&a[1].id, &a[1].part));
    let implants = profile.implants.iter().all(|i| {
        data.bionic(&i.id).is_some()
            && i.ammo.as_ref().map_or(true, |a| id(&a.id))
            && i.auto_start.map_or(true, |percent| percent <= 100)
    });
    // `Npc::web_walker` holds that trait.
    let mutations = profile.mutations.iter().all(|(name, m)| {
        data.mutation(name).is_some()
            && name != "WEB_WALKER"
            && (m.base || m.current)
            && (m.current || (!m.active && m.charge == 0))
    });
    if !(rows.iter().all(|&n| n <= MAX_ROWS)
        && unique
        && implants
        && mutations
        && profile.parts.as_ref().map_or(true, Parts::valid)
        && profile.power.map_or(true, |p| p.joules <= p.limit)
        && profile
            .rules
            .as_ref()
            .map_or(true, |r| r.reserve <= 100 && r.recharge <= 100)
        && profile.post.map_or(true, coordinates)
        && profile.restock.map_or(true, |t| t <= MAX_RESTOCK_WAIT)
        && profile
            .errand
            .as_ref()
            .map_or(true, |e| id(&e.mission) && coordinates(e.place)))
    {
        bail!("invalid resident profile");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
