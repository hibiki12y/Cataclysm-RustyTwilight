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
    pub fn allows(&self, rule: AllyRule) -> bool {
        self.forced
            .get(&rule)
            .copied()
            .unwrap_or_else(|| self.on.contains(&rule))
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
    fn vital(&self, scale: u16) -> u16 {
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

    /// A resident without rules of their own follows the defaults of BN.
    pub fn rules(&self) -> Cow<'_, Rules> {
        let own = self.profile().and_then(|p| p.rules.as_ref());
        own.map_or_else(Cow::default, Cow::Borrowed)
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
    let expected = start.and_then(|p| p.remaining(now));
    let fought = case.world.residents_defend() && npc.alive();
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
                && saved.rules == start.rules
                && saved.post == start.post
                && saved.restock == start.restock
                && saved.errand == start.errand
        }
        // A fight made this profile: parts and maybe bleeding.
        (Some(saved), None) if fought => {
            let empty = Profile {
                parts: saved.parts.clone(),
                afflictions: saved.afflictions.clone(),
                ..Profile::default()
            };
            saved.parts.as_ref().is_some_and(|p| new_parts(p, npc))
                && *saved == empty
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

impl World<'_> {
    /// Lose health on one body part. Without health per part it is the single
    /// number. With `hurt_part` and [`World::heal_resident`] nobody else
    /// writes the health of a resident in play.
    pub(in crate::world) fn hurt_part(&mut self, id: u32, part: BodyPart, damage: u16) {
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
            n.features.profile = None;
            n.features.defense = None;
            self.release_resident_gear(id);
        }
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
    pub(in crate::world) fn install_profile(
        &mut self,
        id: u32,
        mut profile: Profile,
    ) -> Result<()> {
        ensure!(
            self.in_wave(gates::NPC_IMPORTED_BODY_BODY) && self.elapsed_moves == 0,
            "a resident profile needs a new game with its rules"
        );
        let npc = self.npc(id).context("unknown resident")?;
        ensure!(
            npc.alive() && npc.profile().is_none(),
            "a resident takes one profile while alive"
        );
        let data = self.map.catalog();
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
        if profile == Profile::default() {
            return Ok(());
        }
        let npc = self.npc_mut(id);
        if let Some(parts) = &profile.parts {
            npc.hp = parts.vital(npc.max_hp());
        }
        npc.features.profile = Some(Box::new(profile));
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
        afflictions
            .filter(|a| a.lasts(now))
            .filter_map(|a| {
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
            })
            .collect()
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
