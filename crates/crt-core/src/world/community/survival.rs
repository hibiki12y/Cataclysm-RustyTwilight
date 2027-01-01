//! Recovery, pain, care, meals and pickup of residents (N08). The rules are
//! those of BN `Character::regen`, `npc::address_needs`, `npc::find_item` and
//! `heal_actor`. A resident gets through the five-minute ticks of its needs
//! here, also on floors the player has left, and on the player's floor spends
//! turns on care, painkillers and things on the ground.

mod rules;
#[cfg(test)]
mod tests;
mod treatment;

use super::super::{gates, vehicles::Walker};
use super::features::{Actor, Case, Feature, Turn};
use super::{distance, Duty, Npc, NpcGear, World, MAX_STOCK};
use crate::{
    community::AllyRule, world::needs, AttackReport, BodyPart, DamageType, Freshness, Heal, Item,
    MonsterAttitude, MutationModifiers, Point, UseRule, MOVES_PER_TURN,
};
use anyhow::{ensure, Result};
pub(in crate::world) use rules::healing_rate;
use rules::CARE_ORDER;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const TICK: u64 = needs::TICK as u64;
const MOVES: u64 = MOVES_PER_TURN as u64;
const DAY: u64 = 86_400 * MOVES;
/// BN `Character::eat`.
const MEAL_MOVES: u32 = 250;
/// BN `npc::pick_up_item`.
const PICKUP_MOVES: u32 = 100;
/// `closest_points_first` of `npc::find_item`.
const SIGHT: u16 = 6;
/// The longest dressing of BN, four days.
const LONGEST_DRESSING: u64 = 4 * DAY;
const INVALID: &str = "invalid resident survival state";

fn is_zero<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// What a resident went through since the start. Absent while nothing happened.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::world) struct Survival {
    /// Parts that recovered by themselves since the last midnight, one bit
    /// each in the order of [`BodyPart::MAIN`].
    #[serde(skip_serializing_if = "is_zero")]
    mended: u8,
    /// Keyed by the place of the part in [`BodyPart::MAIN`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    dressings: BTreeMap<u8, Dressing>,
    #[serde(skip_serializing_if = "is_zero")]
    pain: u16,
    #[serde(skip_serializing_if = "is_zero")]
    painkiller: u16,
    /// Painkiller and infection recovery effects with their time limits.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    doses: BTreeMap<String, Dose>,
    /// Uses left in the one opened pack of a kind from `stock`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    opened: BTreeMap<String, u16>,
    /// Things from the start that are used up.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    spent: BTreeSet<u64>,
    /// Things picked up since, in that order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    found: Vec<u64>,
    /// Wounds from the start that were treated away: effect and part.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    cured: BTreeSet<(String, String)>,
}

/// One dressing with its end on the world clock in moves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct DressingState {
    /// The place of the part in [`BodyPart::MAIN`].
    pub part: u8,
    pub bandaged_until: u64,
    pub bandage_wounds: u16,
    pub disinfected_until: u64,
    pub disinfect_wounds: u16,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Dressing {
    /// On the world clock in moves. Zero: none.
    #[serde(skip_serializing_if = "is_zero")]
    bandaged_until: u64,
    /// Healing that the bandage still has to do.
    #[serde(skip_serializing_if = "is_zero")]
    bandage_wounds: u16,
    #[serde(skip_serializing_if = "is_zero")]
    disinfected_until: u64,
    #[serde(skip_serializing_if = "is_zero")]
    disinfect_wounds: u16,
}

impl Dressing {
    fn end(&mut self, disinfect: bool) {
        if disinfect {
            (self.disinfected_until, self.disinfect_wounds) = (0, 0);
        } else {
            (self.bandaged_until, self.bandage_wounds) = (0, 0);
        }
    }

    fn until(&self, disinfect: bool) -> u64 {
        if disinfect {
            self.disinfected_until
        } else {
            self.bandaged_until
        }
    }

    /// Seconds left at `now`.
    fn left(&self, disinfect: bool, now: u64) -> Option<u32> {
        let until = self.until(disinfect);
        (until > now).then(|| u32::try_from((until - now) / MOVES).unwrap_or(u32::MAX))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Dose {
    from: u64,
    until: u64,
}

/// Pain and dressings of one body in the form of a resident, for the
/// exchange of bodies in `control`.
impl Survival {
    pub(super) fn pain(&self) -> u16 {
        self.pain
    }

    pub(super) fn is_blank(&self) -> bool {
        *self == Self::default()
    }

    /// A body brings its own pain and dressings. What the resident took from
    /// its stock stays with the resident's record.
    pub(super) fn set_body(&mut self, pain: u16, dressings: &[DressingState]) {
        // The new outfit already lists every physical item. Replaying
        // pickups or losses of the previous outfit would mix the two bodies.
        self.found.clear();
        self.spent.clear();
        self.pain = pain;
        self.dressings = dressings
            .iter()
            .map(|d| {
                let value = Dressing {
                    bandaged_until: d.bandaged_until,
                    bandage_wounds: d.bandage_wounds,
                    disinfected_until: d.disinfected_until,
                    disinfect_wounds: d.disinfect_wounds,
                };
                (d.part, value)
            })
            .collect();
    }

    pub(super) fn dressings(&self) -> Vec<DressingState> {
        self.dressings
            .iter()
            .map(|(&part, d)| DressingState {
                part,
                bandaged_until: d.bandaged_until,
                bandage_wounds: d.bandage_wounds,
                disinfected_until: d.disinfected_until,
                disinfect_wounds: d.disinfect_wounds,
            })
            .collect()
    }

    pub(super) fn dose_effects(&self, now: u64) -> impl Iterator<Item = (&str, u32)> {
        self.doses.iter().filter_map(move |(id, dose)| {
            let left = dose.until.checked_sub(now)?;
            (left > 0).then_some((id.as_str(), (left / MOVES) as u32))
        })
    }

    pub(super) fn cured(&self) -> &BTreeSet<(String, String)> {
        &self.cured
    }
}

impl Npc {
    /// On load, survival pickups are appended in pickup order after kit
    /// and weapon changes. Restore that order after sorting a live outfit,
    /// without adding items that have already left the inventory.
    pub(super) fn order_survival_pickups(&self, gear: &mut NpcGear) {
        let Some(state) = self
            .features
            .survival
            .as_ref()
            .filter(|s| !s.found.is_empty())
        else {
            return;
        };
        let positions: BTreeMap<_, _> = state
            .found
            .iter()
            .copied()
            .enumerate()
            .map(|(index, item)| (item, index))
            .collect();
        gear.carried
            .sort_by_key(|item| positions.get(item).copied());
    }

    /// A consumed item cannot also be another resident's loss.
    pub(super) fn spent_gear(&self, item: u64) -> bool {
        self.features
            .survival
            .as_ref()
            .is_some_and(|s| s.spent.contains(&item))
    }
}

/// Bounded BFS over open walkable tiles so companions cannot drink across
/// closed doors or solid walls (#356). Diagonal steps require at least one
/// passable orthogonal neighbor to avoid squeezing through wall corners.
fn water_reachable(map: &crate::Map<'_>, from: Point, to: Point, reach: u16) -> bool {
    if from == to {
        return true;
    }
    let open = |p: Point| {
        map.at(p).is_some_and(|cell| {
            cell.move_cost().is_some() && !super::super::items::has_flag(cell, "SEALED")
        })
    };
    let mut seen = BTreeSet::new();
    let mut queue = std::collections::VecDeque::new();
    seen.insert(from);
    queue.push_back(from);
    while let Some(cur) = queue.pop_front() {
        for dir in crate::Direction::ALL {
            let Some(next) = cur.neighbor(dir) else {
                continue;
            };
            if distance(from, next) > reach {
                continue;
            }
            if next.x != cur.x && next.y != cur.y {
                let side_a = Point {
                    x: cur.x,
                    y: next.y,
                };
                let side_b = Point {
                    x: next.x,
                    y: cur.y,
                };
                if !open(side_a) && !open(side_b) {
                    continue;
                }
            }
            if next == to {
                return true;
            }
            if seen.insert(next) && open(next) {
                queue.push_back(next);
            }
        }
    }
    false
}

impl World<'_> {
    /// Remove an item picked up by survival if present. Returns whether it was found there.
    pub(super) fn take_survival_found(&mut self, id: u32, item: u64) -> bool {
        self.npc_mut(id).forget_found(item)
    }
}

impl Npc {
    pub(super) fn forget_found(&mut self, item: u64) -> bool {
        let Some(state) = &mut self.features.survival else {
            return false;
        };
        let Some(pos) = state.found.iter().position(|&x| x == item) else {
            return false;
        };
        state.found.remove(pos);
        if **state == Survival::default() {
            self.features.survival = None;
        }
        true
    }
}

/// Something a resident did that a survivor who sees it is told. It is never
/// saved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResidentDeed {
    pub who: u32,
    pub act: Deed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Deed {
    /// `patient` `None` is the survivor.
    Treats {
        patient: Option<u32>,
        item: Item,
    },
    Coming {
        patient: Option<u32>,
    },
    Eats {
        item: Item,
    },
    Takes {
        items: Vec<Item>,
    },
    Wants {
        item: Item,
    },
    Medicates {
        item: Item,
    },
}

/// Where a supply of a resident is.
#[derive(Clone, Debug, Eq, PartialEq)]
enum Supply {
    Stock(String),
    Held(u64),
}

#[derive(Clone, Debug)]
enum Plan {
    Care {
        /// `None` is the survivor.
        patient: Option<u32>,
        supply: Supply,
        kind: Item,
        part: BodyPart,
    },
    Relieve {
        supply: Supply,
        kind: Item,
    },
    Fetch {
        at: Point,
        walk_square: Point,
        item: Item,
    },
}

#[derive(Clone, Copy, Default)]
struct Wanted {
    bleed: bool,
    bite: bool,
    infect: bool,
    bandage: bool,
    disinfect: bool,
}

impl Wanted {
    fn any(self) -> bool {
        self.bleed || self.bite || self.infect || self.bandage || self.disinfect
    }

    fn helped_by(self, heal: &Heal) -> bool {
        self.bandage && heal.bandage.at(0) > 0
            || self.disinfect && heal.disinfect.at(0) > 0
            || self.bleed && heal.bleed.ppm > 0
            || self.bite && heal.bite.ppm > 0
            || self.infect && heal.infect.ppm > 0
    }
}

/// One part of a patient as the choice of care sees it.
#[derive(Clone, Copy)]
struct Limb {
    part: BodyPart,
    hp: u16,
    max: u16,
    /// Seconds left of the three wounds, zero without.
    bleed: u32,
    bite: u32,
    infected: u32,
    bandaged: bool,
    disinfected: bool,
}

/// `patient_assessment`.
fn assess(limbs: &[Limb]) -> Wanted {
    let mut wanted = Wanted::default();
    for limb in limbs {
        wanted.bleed |= limb.bleed > 0;
        wanted.bite |= limb.bite > 0;
        wanted.infect |= limb.infected > 0;
        if limb.hp <= rules::threshold(limb.part, limb.max) {
            wanted.bandage |= !limb.bandaged;
            wanted.disinfect |= !limb.disinfected;
        }
    }
    wanted
}

/// The part that `heal_actor::use_healing_item` of a resident takes.
fn choose_part(limbs: &[Limb], heal: &Heal) -> Option<BodyPart> {
    let mut best = (0, None);
    for part in CARE_ORDER {
        let Some(limb) = limbs.iter().find(|l| l.part == part) else {
            continue;
        };
        if !(!limb.bandaged && heal.bandage.at(0) > 0
            || !limb.disinfected && heal.disinfect.at(0) > 0)
        {
            continue;
        }
        let mut damage = i32::from(limb.max) - i32::from(limb.hp);
        if damage > 0 && part.is_vital() {
            damage += 10;
        }
        for (ppm, seconds, per) in [
            (heal.bleed.ppm, limb.bleed, 300.0),
            (heal.bite.ppm, limb.bite, 600.0),
            (heal.infect.ppm, limb.infected, 600.0),
        ] {
            damage = (damage as f32 + ppm as f32 / 1e6 * seconds as f32 / per) as i32;
        }
        if damage > best.0 {
            best = (damage, Some(part));
        }
    }
    best.1
}

pub(super) const SURVIVAL: Feature = Feature {
    name: "survival",
    wave: gates::NPC_SURVIVAL,
    check: Some(check),
    gear: repeat_gear,
    busy: |w, npc| {
        w.in_wave(gates::NPC_SURVIVAL)
            && !(w.in_wave(gates::NPC_WORK) && npc.features.labor.is_some())
            && w.resident_plan(npc).is_some()
    },
    act: |w, actor| w.look_after(actor),
    ..Feature::NONE
};

fn repeat_gear(npc: &Npc, gear: &mut NpcGear) {
    let Some(state) = &npc.features.survival else {
        return;
    };
    let keep = |id: &u64| !state.spent.contains(id);
    gear.weapon = gear.weapon.filter(keep);
    gear.worn.retain(keep);
    gear.carried.retain(keep);
    gear.carried.extend(&state.found);
}

/// Refuse what play cannot have made.
fn check(case: &Case<'_, '_>) -> Result<()> {
    let (npc, world) = (case.npc, case.world);
    let Some(state) = &npc.features.survival else {
        return Ok(());
    };
    let now = world.elapsed_moves;
    let limbs = world.limbs(npc);
    ensure!(
        npc.alive() && **state != Survival::default() && state.mended < 64,
        INVALID
    );
    let has = |index: u8| limbs.iter().any(|l| l.part.main_index() as u8 == index);
    ensure!(
        (0..6).all(|bit| state.mended & (1 << bit) == 0 || has(bit)),
        INVALID
    );
    for (&index, d) in &state.dressings {
        let max = limbs
            .iter()
            .find(|l| l.part.main_index() as u8 == index)
            .map(|l| l.max);
        let valid = |until: u64, wounds: u16| {
            if until == 0 {
                wounds == 0
            } else {
                until > now && until <= now + LONGEST_DRESSING && max.is_some_and(|m| wounds <= m)
            }
        };
        ensure!(
            max.is_some()
                && (d.bandaged_until > 0 || d.disinfected_until > 0)
                && valid(d.bandaged_until, d.bandage_wounds)
                && valid(d.disinfected_until, d.disinfect_wounds),
            INVALID
        );
    }
    ensure!(state.opened.len() <= MAX_STOCK, INVALID);
    for (name, &uses) in &state.opened {
        let kind = world.map.catalog().item_kind(name);
        ensure!(
            kind.is_some_and(|k| uses > 0 && uses < world.uses_in_pack(k)),
            INVALID
        );
    }
    let start = case.start.and_then(|s| s.gear.as_ref());
    for &id in &state.spent {
        ensure!(
            (start.is_some_and(|g| g.ids().any(|i| i == id)) || case.late_gear_loss(id))
                && world.instance(id).is_none()
                && world.cargo_item(id).is_none(),
            INVALID
        );
    }
    let mut seen = BTreeSet::new();
    for &id in &state.found {
        ensure!(
            seen.insert(id)
                && id > 0
                && !start.is_some_and(|g| g.ids().any(|i| i == id))
                && world.cargo_item(id).is_some(),
            INVALID
        );
    }
    let distant = case
        .start
        .is_none()
        .then(|| world.distant_profile_baseline(npc))
        .flatten();
    let afflictions = case
        .start
        .and_then(Npc::profile)
        .or(distant.as_ref())
        .map_or(&[][..], |p| &p.afflictions);
    for (effect, part) in &state.cured {
        ensure!(
            matches!(effect.as_str(), "bleed" | "bite" | "infected")
                && afflictions
                    .iter()
                    .any(|a| &a.id == effect && &a.part == part),
            INVALID
        );
    }
    // Pain relief is integrated at five-minute ticks. A dose that ended
    // since the last tick still has to contribute its final few seconds.
    for (effect, dose) in &state.doses {
        let limit = if effect == "recover" {
            afflictions
                .iter()
                .filter(|a| {
                    a.id == "infected" && state.cured.contains(&(a.id.clone(), a.part.clone()))
                })
                .map(|a| u64::from(a.seconds.max(1)))
                .sum::<u64>()
                .min(i32::MAX as u64)
                * MOVES
        } else {
            ensure!(rules::is_painkiller_effect(effect), INVALID);
            DAY
        };
        ensure!(
            dose.from <= now
                && dose.until > dose.from
                && dose.until > now / TICK * TICK
                && dose.until - dose.from <= limit,
            INVALID
        );
    }
    Ok(())
}

impl<'a> World<'a> {
    /// The mutations that a resident has now.
    fn resident_mutations(&self, npc: &Npc) -> Vec<&'a crate::Mutation> {
        let data = self.map.catalog();
        let rows = npc.profile().into_iter().flat_map(|p| &p.mutations);
        rows.filter(|(_, m)| m.current)
            .filter_map(|(id, _)| data.mutation(id))
            .collect()
    }

    /// The traits that change how a body recovers: the highest value above
    /// zero and the lowest below it.
    fn resident_body(&self, npc: &Npc) -> (MutationModifiers, f32) {
        let traits = self.resident_mutations(npc);
        let extreme = |get: &dyn Fn(&crate::Mutation) -> f32| {
            let (low, high) = traits.iter().fold((0_f32, 0_f32), |(low, high), m| {
                (low.min(get(m)), high.max(get(m)))
            });
            low + high
        };
        let body = MutationModifiers {
            healing_awake: extreme(&|m| m.modifiers.healing_awake),
            healing_resting: extreme(&|m| m.modifiers.healing_resting),
            hp_modifier: extreme(&|m| m.modifiers.hp_modifier),
            ..MutationModifiers::default()
        };
        let mending = 0.25 + extreme(&|m| m.traits.values.mending_modifier);
        (body, mending.clamp(0.0, 1.0))
    }

    /// The main parts of a resident. Without health per part it is the torso.
    fn limbs(&self, npc: &Npc) -> Vec<Limb> {
        let now = self.elapsed_moves;
        let parts = npc.profile().and_then(|p| p.parts.as_ref());
        let rows: Vec<_> = match parts {
            Some(parts) => parts.iter().map(|(part, p)| (part, p.hp, p.max)).collect(),
            None => vec![(BodyPart::Torso, npc.hp, npc.max_hp())],
        };
        let state = npc.features.survival.as_deref();
        rows.into_iter()
            .map(|(part, hp, max)| {
                let wound = |effect| npc.wound(effect, part, now);
                let dressing = state
                    .and_then(|s| s.dressings.get(&(part.main_index() as u8)))
                    .copied()
                    .unwrap_or_default();
                Limb {
                    part,
                    hp,
                    max,
                    bleed: wound("bleed"),
                    bite: wound("bite"),
                    infected: wound("infected"),
                    bandaged: dressing.bandaged_until > now,
                    disinfected: dressing.disinfected_until > now,
                }
            })
            .collect()
    }

    fn survivor_limbs(&self) -> Vec<Limb> {
        let Some(health) = self.injuries.as_ref().filter(|_| self.hp > 0) else {
            return Vec::new();
        };
        health
            .parts()
            .map(|(part, p)| Limb {
                part,
                hp: p.hp,
                max: p.max_hp,
                bleed: if p.bleeding > 0 {
                    p.bleed_seconds.max(1)
                } else {
                    0
                },
                bite: if p.bitten { p.wound_seconds.max(1) } else { 0 },
                infected: if p.infected {
                    p.wound_seconds.max(1)
                } else {
                    0
                },
                bandaged: p.bandaged,
                disinfected: p.disinfected_seconds > 0,
            })
            .collect()
    }

    /// Faction, companion and recruited residents follow the player.
    fn player_ally(&self, npc: &Npc) -> bool {
        self.is_ally(npc) || npc.alive() && !npc.hostile && npc.duty == Duty::Follow
    }

    fn threatened(&self, npc: &Npc) -> bool {
        npc.zone == self.active_zone()
            && self.zombies.iter().any(|z| {
                z.attitude(npc.position) == MonsterAttitude::Attack
                    && self.sees(z.position, npc.position)
            })
    }

    fn heal_rule(&self, kind: Item) -> Option<&'a Heal> {
        let data = self.map.catalog();
        let uses = &data.item_definition(self.item_id(kind))?.uses;
        uses.values().find_map(|a| match &a.rule {
            UseRule::Heal(heal) => Some(&**heal),
            _ => None,
        })
    }

    /// Uses in a new pack of a kind from `stock`.
    fn uses_in_pack(&self, kind: Item) -> u16 {
        if let Some(bottle) = self.bottle(self.item_id(kind)) {
            return bottle.charges;
        }
        let portions = self.map.catalog().food_stats(kind).map(|s| s.portions);
        let charges = self.item_definition(kind).map_or(1, |d| {
            if d.count_by_charges {
                d.default_charges
            } else {
                1
            }
        });
        portions.unwrap_or(charges).max(1)
    }

    /// Stock first, in the order of the names, then weapon, worn and carried.
    /// What is in a vessel counts instead of the vessel.
    fn supplies(&self, npc: &Npc) -> Vec<(Supply, Item)> {
        let data = self.map.catalog();
        let opened = npc.features.survival.as_deref().map(|s| &s.opened);
        let names: BTreeSet<&String> = npc
            .stock
            .keys()
            .chain(opened.into_iter().flat_map(BTreeMap::keys))
            .collect();
        let mut rows: Vec<_> = names
            .into_iter()
            .filter_map(|name| Some((Supply::Stock(name.clone()), data.item_kind(name)?)))
            .collect();
        for id in npc.gear.iter().flat_map(NpcGear::ids) {
            if let Some(item) = self.cargo_item(id) {
                let kind = self.contents(id).map_or(item.kind, |c| c.kind);
                rows.push((Supply::Held(id), kind));
            }
        }
        rows
    }

    fn first_aid(&self, npc: &Npc) -> u8 {
        let levels = self
            .community
            .as_ref()
            .and_then(|c| c.skill_levels(npc, c.teacher_seed.unwrap_or(0)))
            .and_then(|mut rows| rows.find(|row| row.0 == "firstaid"));
        levels.map_or(0, |row| row.2)
    }

    /// The last thing that helps and finds a part, as `get_healing_item`.
    fn care_for(&self, limbs: &[Limb], supplies: &[(Supply, Item)]) -> Option<(usize, BodyPart)> {
        let wanted = assess(limbs);
        if !wanted.any() {
            return None;
        }
        supplies
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, &(_, kind))| {
                let heal = self.heal_rule(kind).filter(|h| wanted.helped_by(h))?;
                Some((i, choose_part(limbs, heal)?))
            })
    }

    fn can_walk(&self, from: Point, to: Point) -> bool {
        self.can_walk_with(from, to, &std::cell::OnceCell::new())
    }

    fn can_walk_with(
        &self,
        from: Point,
        to: Point,
        decks: &std::cell::OnceCell<BTreeMap<Point, crate::map::Deck>>,
    ) -> bool {
        if distance(from, to) <= 1 {
            return !self.vehicle_wall(from, to);
        }
        let decks = decks.get_or_init(|| self.vehicle_decks(Walker::Npc));
        self.map
            .route_with(
                from,
                to,
                self.distance,
                MOVES_PER_TURN,
                None,
                self.in_wave(gates::W_LOCKS),
                |cost, _, _| cost,
                (decks, &|a, b| self.vehicle_wall(a, b)),
            )
            .is_some()
    }

    /// The square to walk to for something on `at`: `at` or a neighbor of it.
    fn way_to(&self, from: Point, at: Point) -> Option<Point> {
        if distance(from, at) <= 1 && !self.vehicle_wall(from, at) {
            return Some(at);
        }
        let decks = std::cell::OnceCell::new();
        std::iter::once(at)
            .chain(
                crate::Direction::ALL
                    .into_iter()
                    .filter_map(|d| at.neighbor(d))
                    .filter(|&p| !self.vehicle_wall(p, at)),
            )
            .find(|&p| p != from && self.can_walk_with(from, p, &decks))
    }

    /// Care for itself, then for the survivor, then for allies.
    fn care_plan(&self, npc: &Npc, supplies: &[(Supply, Item)]) -> Option<Plan> {
        if !supplies.iter().any(|&(_, k)| self.heal_rule(k).is_some()) {
            return None;
        }
        let plan = |patient, limbs: &[Limb]| {
            self.care_for(limbs, supplies).map(|(i, part)| Plan::Care {
                patient,
                supply: supplies[i].0.clone(),
                kind: supplies[i].1,
                part,
            })
        };
        if let Some(own) = plan(Some(npc.id), &self.limbs(npc)) {
            return Some(own);
        }
        let ally = self.player_ally(npc);
        let here = |at: Point| self.sees(npc.position, at) && self.can_walk(npc.position, at);
        let survivor = (ally && here(self.player))
            .then(|| plan(None, &self.survivor_limbs()))
            .flatten();
        let other = || {
            self.npcs()
                .filter(|o| {
                    o.id != npc.id
                        && o.alive()
                        && o.zone == npc.zone
                        && (o.faction == npc.faction || ally && self.player_ally(o))
                })
                .find_map(|o| plan(Some(o.id), &self.limbs(o)).filter(|_| here(o.position)))
        };
        let found = survivor.or_else(other)?;
        // Only the care for others asks for the skill, and it is asked last.
        (self.first_aid(npc) > 0).then_some(found)
    }

    fn resident_pain_of(&self, npc: &Npc) -> (u16, u16) {
        npc.features
            .survival
            .as_ref()
            .map_or((0, 0), |s| (s.pain, s.painkiller))
    }

    /// Pain and painkiller of a resident.
    pub fn resident_pain(&self, id: u32) -> (u16, u16) {
        self.npc(id).map_or((0, 0), |n| self.resident_pain_of(n))
    }

    /// BN `took_painkiller`.
    fn took_painkiller(&self, npc: &Npc) -> bool {
        let now = self.elapsed_moves;
        let own = npc.features.survival.as_ref();
        own.is_some_and(|s| {
            s.doses
                .iter()
                .any(|(effect, d)| rules::is_painkiller_effect(effect) && d.until > now)
        }) || ["pkill1", "pkill2", "pkill3", "pkill_l"]
            .iter()
            .any(|id| npc.wound(id, BodyPart::Torso, now) > 0)
    }

    /// The painkiller that a resident in pain takes now.
    fn relief_plan(&self, npc: &Npc, supplies: &[(Supply, Item)]) -> Option<Plan> {
        let (pain, painkiller) = self.resident_pain_of(npc);
        if pain.saturating_sub(painkiller) < 15 || self.took_painkiller(npc) {
            return None;
        }
        let names: Vec<_> = supplies.iter().map(|&(_, k)| self.item_id(k)).collect();
        if !names.iter().any(|n| rules::enough_painkiller(n, pain)) {
            return None;
        }
        let syringe = names.contains(&"syringe");
        supplies
            .iter()
            .zip(&names)
            .filter(|(_, &name)| syringe || name != "heroin")
            .filter_map(|(row, name)| Some((rules::painkiller_distance(name, pain)?, row)))
            .min_by_key(|row| row.0)
            .map(|(_, (supply, kind))| Plan::Relieve {
                supply: supply.clone(),
                kind: *kind,
            })
    }

    /// Weight in milligrams and volume in milliliters that the resident still
    /// takes. None with no room at all.
    fn pickup_room(&self, npc: &Npc) -> Option<(u64, u64)> {
        let gear = npc.gear.as_ref()?;
        let storage: i64 = gear
            .worn
            .iter()
            .filter_map(|&id| self.item_definition(self.cargo_item(id)?.kind))
            .map(|d| d.storage_ml as i64)
            .sum();
        let mut weight = 0_u64;
        let mut volume = 0_u64;
        for id in gear.ids() {
            let (w, v) = self.cargo_dimensions(id).unwrap_or_default();
            weight = weight.saturating_add(w);
            if gear.carried.contains(&id) {
                volume = volume.saturating_add(v);
            }
        }
        let opened = npc.features.survival.as_deref().map(|s| &s.opened);
        let data = self.map.catalog();
        let stock = npc
            .stock
            .iter()
            .map(|(name, &n)| (name, n))
            .chain(opened.into_iter().flat_map(|o| o.keys().map(|k| (k, 1))));
        for (name, count) in stock {
            let count = u64::from(count);
            if let Some((ml, mg)) = self.bottle(name).map(|b| b.size()) {
                weight = weight.saturating_add((mg as u64).saturating_mul(count));
                volume = volume.saturating_add((ml as u64).saturating_mul(count));
            } else if let Some(def) = data.item_definition(name) {
                weight = weight.saturating_add(def.weight_mg.max(0) as u64 * count);
                volume = volume.saturating_add(def.volume_ml.max(0) as u64 * count);
            }
        }
        let capacity = (13 + 4 * u64::from(npc.strength)) * 1_000_000;
        let room = (
            capacity.saturating_sub(weight),
            (storage.max(0) as u64).saturating_sub(volume),
        );
        (room.0 > 0 && room.1 > 0).then_some(room)
    }

    /// The names of an active pickup rule. None without one that includes.
    fn pickup_list(&self, npc: &Npc) -> Option<Vec<(String, bool)>> {
        let rules = npc.rules();
        let active: Vec<_> = rules
            .pickup
            .iter()
            .filter(|r| r.active)
            .map(|r| (r.rule.clone(), r.exclude))
            .collect();
        active.iter().any(|r| !r.1).then_some(active)
    }

    /// The worth of a thing on the ground for this resident, or None if it is
    /// nothing to take.
    fn ground_worth(&self, npc: &Npc, id: u64, list: Option<&[(String, bool)]>) -> Option<i32> {
        let item = self.instance(id)?;
        let def = self.item_definition(item.kind)?;
        let name = self.item_id(item.kind);
        if def.liquid
            || self.holds_standing_drink(id)
            || def.flags.contains("NO_DROP")
            || name == "generic_folded_vehicle"
            || self.conjured_seconds(id).is_some()
            || self.caged_cat(id).is_some()
            || self.is_rescued_carrier(id)
        {
            return None;
        }
        if let Some(list) = list {
            let last = list
                .iter()
                .rev()
                .find(|r| rules::matches_rule(&r.0, &def.name) || rules::matches_rule(&r.0, name));
            return last.filter(|r| !r.1).map(|_| 1000);
        }
        let food = self.food_for_npc(id);
        let mut points = 0;
        if let Some(food) = food {
            let (poison, _) = self.taint_of(id);
            let serving = crate::world::consumption::Serving {
                item: Some(id),
                kind: food.kind,
                stats: food.stats,
                freshness: food.freshness,
                age_seconds: food.age_seconds,
                poison: poison.clamp(0, i32::from(u8::MAX)) as u8,
                marks: self.marks_of(id, food.kind),
            };
            let missing = npc.needs.healthy_kcal - npc.needs.stored_kcal;
            let value = rules::food_worth(
                food.stats.effective_kcal(),
                food.stats.quench,
                missing,
                npc.needs.thirst,
            );
            if value > 0 && !self.refuses(npc, &serving) {
                points += value;
            }
        }
        let mut price = def.price_postapoc.unwrap_or(def.price).max(0);
        price -= price
            * i64::from(crate::catalog::damage_level(
                self.ground_damage(id),
                def.max_damage,
            ))
            / 10;
        if def.count_by_charges && def.default_charges > 0 {
            price = price * i64::from(self.pack_charges(id).unwrap_or(1))
                / i64::from(def.default_charges);
        }
        if food.is_some_and(|f| f.freshness == Freshness::Rotten) {
            price = 0;
        }
        let owned = npc
            .gear
            .iter()
            .flat_map(NpcGear::ids)
            .any(|i| self.cargo_item(i).is_some_and(|c| c.kind == item.kind))
            || npc.stock.contains_key(name);
        let price = i32::try_from(price.max(0)).unwrap_or(i32::MAX);
        Some(rules::worth(points, price, def.tool_capacity > 0 && !owned))
    }

    /// Whether a resident may take what lies on a square.
    fn pickup_square(&self, npc: &Npc, at: Point) -> bool {
        let owned = self.map.faction_owner(at).is_some_and(|f| f != npc.faction);
        let sealed = self
            .map
            .at(at)
            .is_some_and(|cell| super::super::items::has_flag(cell, "SEALED"));
        !owned && !sealed && at != self.player
    }

    /// Things on a square that a resident may take, the oldest first.
    fn lying(&self, npc: &Npc, at: Point) -> Vec<u64> {
        if !self.pickup_square(npc, at) {
            return Vec::new();
        }
        let mut ids: Vec<_> = self
            .instances()
            .filter(|i| i.position == Some(at))
            .map(|i| i.id)
            .collect();
        ids.sort_unstable();
        ids
    }

    fn room_left(&self, id: u64, room: (u64, u64)) -> Option<(u64, u64)> {
        let item = self.instance(id)?;
        let (w, v) = self.physical_dimensions(id, item.kind, item.count, self.contents(id));
        (w <= room.0 && v <= room.1).then(|| (room.0 - w, room.1 - v))
    }
}

/// Speculatively computed `SURVIVAL` `way_to` route (`[SAFE-PARALLEL-6]`).
#[derive(Clone, Copy, Debug)]
pub(super) struct WayToSpec {
    topology: (u64, u64),
    from: Point,
    at: Point,
    walk_square: Option<Point>,
}

impl World<'_> {
    /// Precompute the pure `&World` `way_to` path for a resident's fetch target.
    pub(super) fn speculate_way_to(&self, id: u32) -> Option<WayToSpec> {
        if !self.in_wave(gates::NPC_SURVIVAL) {
            return None;
        }
        let npc = self.npc(id)?;
        if !npc.alive() || npc.hostile || npc.zone != self.active_zone() || self.threatened(npc) {
            return None;
        }
        let (at, _) = self.fetch_target(npc)?;
        let walk_square = self.way_to(npc.position, at);
        Some(WayToSpec {
            topology: self.topology_epoch_pair(),
            from: npc.position,
            at,
            walk_square,
        })
    }

    fn fetch_target(&self, npc: &Npc) -> Option<(Point, Item)> {
        let may = if self.player_ally(npc) {
            npc.duty == Duty::Follow && npc.rules().allows(AllyRule::AllowPickUp)
        } else {
            // Shopkeepers, guards of a post and mission givers stay put.
            npc.profile().map_or(true, |p| p.post.is_none())
                && npc.quest.is_none()
                && npc.features.restock.is_none()
                && npc.profile().map_or(true, |p| p.restock.is_none())
        };
        if !may || self.is_vehicle_passenger(npc.id) {
            return None;
        }
        let room = self.pickup_room(npc)?;
        let list = self.pickup_list(npc);
        // The nearest square first and there the oldest thing, in one pass.
        let mut near: Vec<_> = self
            .instances()
            .filter_map(|i| {
                let at = i.position?;
                let far = distance(npc.position, at);
                (far <= SIGHT).then_some(((far, at.y, at.x, i.id), at, i.kind))
            })
            .collect();
        near.sort_unstable_by_key(|row| row.0);
        // Collector is zero: an import does not read the personality.
        let mut best = 20;
        let mut wanted = None;
        for ((.., id), at, item) in near {
            if !self.pickup_square(npc, at) || !self.sees(npc.position, at) {
                continue;
            }
            let Some(value) = self.ground_worth(npc, id, list.as_deref()) else {
                continue;
            };
            if value > best && self.room_left(id, room).is_some() {
                best = value;
                wanted = Some((at, item));
            }
        }
        wanted
    }

    /// The best thing in sight that is worth fetching.
    fn fetch_plan(&self, npc: &Npc, way: Option<&WayToSpec>) -> Option<Plan> {
        let (at, item) = self.fetch_target(npc)?;
        let walk_square = match way.filter(|w| {
            w.topology == self.topology_epoch_pair() && w.from == npc.position && w.at == at
        }) {
            Some(w) => {
                #[cfg(test)]
                debug_assert_eq!(w.walk_square, self.way_to(npc.position, at));
                w.walk_square?
            }
            None => self.way_to(npc.position, at)?,
        };
        Some(Plan::Fetch {
            at,
            walk_square,
            item,
        })
    }

    /// What this resident would do now. It draws nothing.
    fn resident_plan(&self, npc: &Npc) -> Option<Plan> {
        self.resident_plan_with(npc, None)
    }

    fn resident_plan_with(&self, npc: &Npc, way: Option<&WayToSpec>) -> Option<Plan> {
        if !npc.alive() || npc.hostile || npc.zone != self.active_zone() || self.threatened(npc) {
            return None;
        }
        let (pain, painkiller) = self.resident_pain_of(npc);
        let wants_relief = pain.saturating_sub(painkiller) >= 15 && !self.took_painkiller(npc);
        let wants_care = assess(&self.limbs(npc)).any()
            || (self.first_aid(npc) > 0 && {
                let ally = self.player_ally(npc);
                let here =
                    |at: Point| self.sees(npc.position, at) && self.can_walk(npc.position, at);
                (ally && here(self.player) && assess(&self.survivor_limbs()).any())
                    || self.npcs().any(|o| {
                        o.id != npc.id
                            && o.alive()
                            && o.zone == npc.zone
                            && (o.faction == npc.faction || ally && self.player_ally(o))
                            && assess(&self.limbs(o)).any()
                            && here(o.position)
                    })
            });
        if wants_care || wants_relief {
            let supplies = self.supplies(npc);
            if let Some(plan) = self
                .care_plan(npc, &supplies)
                .or_else(|| self.relief_plan(npc, &supplies))
            {
                return Some(plan);
            }
        }
        self.fetch_plan(npc, way)
    }

    fn state_mut(&mut self, id: u32) -> &mut Survival {
        self.npc_mut(id)
            .features
            .survival
            .get_or_insert_with(Default::default)
    }

    fn tidy(&mut self, id: u32) {
        let npc = self.npc_mut(id);
        if npc
            .features
            .survival
            .as_ref()
            .is_some_and(|s| **s == Survival::default())
        {
            npc.features.survival = None;
        }
    }

    /// Tell an awake survivor who sees `at` or the patient on the same floor.
    fn tell(&mut self, who: u32, at: Point, act: Deed) {
        let same_zone = self
            .npc(who)
            .is_some_and(|npc| npc.zone == self.active_zone());
        let other = match &act {
            Deed::Treats { patient, .. } | Deed::Coming { patient } => {
                Some(patient.map_or(self.player, |p| self.npc(p).map_or(at, |n| n.position)))
            }
            _ => None,
        };
        let seen = self.can_see(at) || other.is_some_and(|p| self.can_see(p));
        if self.asleep() || !same_zone || !seen {
            return;
        }
        let community = self.community.as_mut().expect("enabled");
        if community.deeds.len() < 8 {
            community.deeds.push(ResidentDeed { who, act });
        }
    }

    /// What residents did during the last action.
    pub fn resident_deeds(&self) -> &[ResidentDeed] {
        self.community.as_ref().map_or(&[], |c| &c.deeds)
    }

    pub(super) fn look_after(&mut self, actor: &Actor) -> Option<Turn> {
        self.look_after_with(actor, None)
    }

    pub(super) fn look_after_with(
        &mut self,
        actor: &Actor,
        way: Option<&WayToSpec>,
    ) -> Option<Turn> {
        if !self.in_wave(gates::NPC_SURVIVAL) {
            return None;
        }
        let &Actor { id, at, .. } = actor;
        let npc = self.npc(id).expect("resident");
        if self.in_wave(gates::NPC_WORK) && npc.features.labor.is_some() {
            self.community
                .as_mut()
                .expect("enabled")
                .errands
                .remove(&id);
            return None;
        }
        let Some(plan) = self.resident_plan_with(npc, way) else {
            self.community
                .as_mut()
                .expect("enabled")
                .errands
                .remove(&id);
            return None;
        };
        match plan {
            Plan::Care {
                patient,
                supply,
                kind,
                part,
            } => {
                let target =
                    patient.map_or(self.player, |p| self.npc(p).expect("patient").position);
                if patient != Some(id) && distance(at, target) > 1 {
                    if !self.npc_mut(id).needs.one_in(3) {
                        return None;
                    }
                    let community = self.community.as_mut().expect("enabled");
                    if community.errands.insert(id) {
                        self.tell(id, at, Deed::Coming { patient });
                    }
                    self.walk_npc(id, at, target);
                } else {
                    let moves = self.heal_rule(kind)?.moves;
                    let npc = self.npc_mut(id);
                    if npc.moves < moves {
                        return Some(Turn::Done);
                    }
                    if !npc.needs.one_in(3) {
                        npc.moves = moves;
                        return Some(Turn::Done);
                    }
                    npc.moves -= moves;
                    self.treat_patient(id, patient, &supply, kind, part);
                }
            }
            Plan::Relieve { supply, kind } => {
                if !self.npc_mut(id).needs.one_in(3) {
                    return None;
                }
                self.take_painkiller(id, &supply, kind, self.elapsed_moves);
            }
            Plan::Fetch {
                at: thing,
                walk_square,
                item,
            } => {
                if distance(at, thing) > 1 || self.vehicle_wall(at, thing) {
                    let community = self.community.as_mut().expect("enabled");
                    if community.errands.insert(id) {
                        self.tell(id, at, Deed::Wants { item });
                    }
                    self.walk_npc(id, at, walk_square);
                } else {
                    self.take_things(id, thing);
                }
            }
        }
        self.tidy(id);
        Some(Turn::Done)
    }

    /// Everything on the square that fits and is worth enough.
    fn take_things(&mut self, id: u32, at: Point) {
        let npc = self.npc(id).expect("resident");
        let list = self.pickup_list(npc);
        let Some(mut room) = self.pickup_room(npc) else {
            return;
        };
        let mut taken = Vec::new();
        for item in self.lying(npc, at) {
            let worth = self.ground_worth(npc, item, list.as_deref());
            if !worth.is_some_and(|v| v >= 20) {
                continue;
            }
            if let Some(left) = self.room_left(item, room) {
                room = left;
                taken.push(item);
            }
        }
        let mut kinds = Vec::new();
        for item in taken {
            kinds.push(self.instance(item).expect("lying item").kind);
            self.shelve(item);
            let npc = self.npc_mut(id);
            let gear = npc.gear.get_or_insert_with(Default::default);
            gear.carried.push(item);
            self.state_mut(id).found.push(item);
        }
        let npc = self.npc_mut(id);
        npc.moves = npc.moves.saturating_sub(PICKUP_MOVES);
        let position = npc.position;
        self.community
            .as_mut()
            .expect("enabled")
            .errands
            .remove(&id);
        if !kinds.is_empty() {
            self.tell(id, position, Deed::Takes { items: kinds });
        }
    }

    /// Spend one use of a supply. `food` names the portion of a meal.
    fn spend_supply(
        &mut self,
        id: u32,
        supply: &Supply,
        food: Option<crate::world::items::FoodState>,
    ) {
        match supply {
            Supply::Stock(name) => {
                let kind = self.map.catalog().item_kind(name).expect("stock kind");
                let size = self.uses_in_pack(kind);
                let npc = self.npc_mut(id);
                let left = npc
                    .features
                    .survival
                    .as_ref()
                    .and_then(|s| s.opened.get(name).copied());
                let left = match left {
                    Some(left) => left - 1,
                    None => {
                        if let Some(count) = npc.stock.get_mut(name) {
                            *count -= 1;
                            if *count == 0 {
                                npc.stock.remove(name);
                            }
                        }
                        size - 1
                    }
                };
                let opened = &mut self.state_mut(id).opened;
                if left == 0 {
                    opened.remove(name);
                } else {
                    opened.insert(name.clone(), left);
                }
            }
            &Supply::Held(item) => {
                if !self.spend_stored(item, food) {
                    self.drop_spent_gear(id, item);
                }
            }
        }
    }

    /// Take an item that no longer exists out of the resident's gear, and
    /// update the feature that owns it so save/restore stays consistent.
    pub(in crate::world) fn drop_spent_gear(&mut self, id: u32, item: u64) {
        if self.take_fetched(id, item) {
            return;
        }
        let in_found = self
            .npc(id)
            .and_then(|n| n.features.survival.as_ref())
            .is_some_and(|s| s.found.contains(&item));
        let in_kit_got = self
            .npc(id)
            .and_then(|n| n.features.kit.as_ref())
            .is_some_and(|k| k.got.contains(&item));
        let npc = self.npc_mut(id);
        if let Some(gear) = &mut npc.gear {
            gear.weapon = gear.weapon.filter(|&i| i != item);
            gear.worn.retain(|&i| i != item);
            gear.carried.retain(|&i| i != item);
            if gear.ids().next().is_none() {
                npc.gear = None;
            }
        }
        self.refresh_companion_layers(id);
        if in_found {
            let state = self.state_mut(id);
            state.found.retain(|&i| i != item);
            self.tidy(id);
        } else if in_kit_got {
            if let Some(kit) = &mut self.npc_mut(id).features.kit {
                kit.lose(item, false);
                if kit.is_empty() {
                    self.npc_mut(id).features.kit = None;
                }
            }
        } else if !self.npc(id).expect("resident").exchanged() {
            // A controlled body's equipment is restored directly.
            self.state_mut(id).spent.insert(item);
        }
    }

    /// `heal_actor::finish_using` with the skill of the healer.
    fn treat_patient(
        &mut self,
        healer: u32,
        patient: Option<u32>,
        supply: &Supply,
        kind: Item,
        part: BodyPart,
    ) {
        let Some(heal) = self.heal_rule(kind) else {
            return;
        };
        let level = self.first_aid(self.npc(healer).expect("healer"));
        match patient {
            Some(patient) => {
                self.dress_resident(Some(healer), patient, heal, part, level);
            }
            None => {
                self.apply_heal_at(heal, part, level, false);
            }
        }
        self.spend_supply(healer, supply, None);
        if let Some(left) = &heal.leaves {
            if self.trade_base(&left.id).is_some() {
                let npc = self.npc_mut(healer);
                if npc.stock.contains_key(&left.id) || npc.stock.len() < MAX_STOCK {
                    let count = npc.stock.entry(left.id.clone()).or_default();
                    *count = count.saturating_add(left.quantity);
                }
            }
        }
        self.tidy(healer);
        let at = self.npc(healer).expect("healer").position;
        self.tell(
            healer,
            at,
            Deed::Treats {
                patient,
                item: kind,
            },
        );
        self.community
            .as_mut()
            .expect("enabled")
            .errands
            .remove(&healer);
    }

    /// Share the patient's effects, while each healer draws from their own
    /// stream. None means the survivor, who also receives the care report.
    fn dress_resident(
        &mut self,
        healer: Option<u32>,
        id: u32,
        heal: &Heal,
        part: BodyPart,
        level: u8,
    ) -> crate::CareReport {
        let mut report = crate::CareReport::new(part);
        let value = treatment::power(heal, part, level);
        let before = self.npc(id).expect("patient").part_hp(part);
        if before >= 1 {
            if value > 0 {
                self.heal_part(id, part, value.min(i32::from(u16::MAX)) as u16);
            } else if value < 0 {
                let damage = value.unsigned_abs().min(u32::from(u16::MAX)) as u16;
                self.hurt_part(id, part, damage);
            }
        }
        let patient = self.npc(id).expect("patient");
        if !patient.alive() {
            return report;
        }
        report.gained = patient.part_hp(part).saturating_sub(before);
        for (effect, ppm, result) in [
            ("bleed", heal.bleed.ppm, &mut report.bleed),
            ("bite", heal.bite.ppm, &mut report.bite),
            ("infected", heal.infect.ppm, &mut report.infection),
        ] {
            let patient = self.npc(id).expect("patient");
            let duration = patient.wound(effect, part, self.elapsed_moves);
            if duration == 0 {
                continue;
            }
            let cured = match healer {
                Some(other) => self.npc_mut(other).needs.chance(ppm),
                None => crate::world::injuries::remedies::chance(&mut self.injury_rolls, ppm),
            };
            *result = Some(cured);
            if cured {
                self.end_wound(id, effect, part);
                if effect == "infected" {
                    let now = self.elapsed_moves;
                    let doses = &mut self.state_mut(id).doses;
                    let left = doses
                        .get("recover")
                        .map_or(0, |d| d.until.saturating_sub(now));
                    let length = (left + u64::from(duration) * MOVES).min(i32::MAX as u64 * MOVES);
                    doses.insert(
                        "recover".into(),
                        Dose {
                            from: now,
                            until: now + length,
                        },
                    );
                }
            }
        }
        let dressings = *self.map.catalog().dressing_rules();
        let now = self.elapsed_moves;
        let limbs = self.limbs(self.npc(id).expect("patient"));
        let missing = limbs
            .iter()
            .find(|l| l.part == part)
            .map_or(0, |l| l.max - l.hp);
        for disinfect in [false, true] {
            let strength = if disinfect {
                heal.disinfect
            } else {
                heal.bandage
            };
            let power = strength.at(level);
            let seconds = dressings.duration(power, disinfect);
            if power <= 0 || seconds == 0 {
                continue;
            }
            let until = now + u64::from(seconds) * MOVES;
            let row = self
                .state_mut(id)
                .dressings
                .entry(part.main_index() as u8)
                .or_default();
            let shown = u16::try_from(power).unwrap_or(u16::MAX);
            if disinfect {
                report.disinfect = shown;
                (row.disinfected_until, row.disinfect_wounds) = (until, missing);
            } else {
                report.bandage = shown;
                (row.bandaged_until, row.bandage_wounds) = (until, missing);
            }
        }
        for effect in &heal.effects {
            if let Ok(seconds) = u32::try_from(effect.seconds) {
                self.dose_resident(id, &effect.id, seconds, now);
            }
        }
        report
    }

    /// A painkiller effect of a dose, cut to the longest time of its kind.
    fn dose_resident(&mut self, id: u32, effect: &str, seconds: u32, now: u64) {
        if !rules::is_painkiller_effect(effect) || seconds == 0 {
            return;
        }
        let longest = self
            .map
            .catalog()
            .effect_rule(effect)
            .map_or(0, |r| r.max_duration);
        let seconds = if longest > 0 {
            seconds.min(longest)
        } else {
            seconds
        };
        let until = now + u64::from(seconds.min(86_400)) * MOVES;
        self.state_mut(id)
            .doses
            .insert(effect.to_owned(), Dose { from: now, until });
    }

    fn take_painkiller(&mut self, id: u32, supply: &Supply, kind: Item, now: u64) {
        let effects: Vec<_> = self
            .item_definition(kind)
            .into_iter()
            .flat_map(|d| d.uses.values())
            .filter_map(|a| match &a.rule {
                UseRule::Drug(drug) => Some(drug.effects.clone()),
                _ => None,
            })
            .flatten()
            .collect();
        let health = self.map.catalog().food_stats(kind).map_or(0, |s| s.healthy);
        for effect in effects {
            if let Ok(seconds) = u32::try_from(effect.seconds) {
                self.dose_resident(id, &effect.id, seconds, now);
            }
        }
        let npc = self.npc_mut(id);
        npc.needs.medication(health, 0);
        npc.moves = 0;
        let at = npc.position;
        self.spend_supply(id, supply, None);
        self.tell(id, at, Deed::Medicates { item: kind });
    }

    fn serving(
        &self,
        npc: &Npc,
        supply: &Supply,
        kind: Item,
    ) -> Option<(
        crate::world::consumption::Serving,
        Option<crate::world::items::FoodState>,
    )> {
        match supply {
            Supply::Stock(_) => {
                let stats = *self.map.catalog().food_stats(kind)?;
                let serving = crate::world::consumption::Serving {
                    item: None,
                    kind,
                    stats,
                    freshness: Freshness::Stable,
                    age_seconds: 0,
                    poison: 0,
                    marks: Default::default(),
                };
                Some((serving, None))
            }
            &Supply::Held(id) => {
                // Weapon and worn things are no meals.
                if !npc.gear.as_ref()?.carried.contains(&id) {
                    return None;
                }
                // A world without weather has no temperature of the air.
                let temperature = if self.weather().is_some() {
                    self.food_temperature_at(&npc.zone, Some(npc.position), false)
                } else {
                    crate::FoodStorage::Ambient.at(20., false)
                };
                let food = self.cargo_food(id, temperature)?;
                let (poison, _) = self.taint_of(id);
                let serving = crate::world::consumption::Serving {
                    item: Some(id),
                    kind: food.kind,
                    stats: food.stats,
                    freshness: food.freshness,
                    age_seconds: food.age_seconds,
                    poison: poison.clamp(0, i32::from(u8::MAX)) as u8,
                    marks: self.marks_of(id, food.kind),
                };
                Some((serving, Some(food)))
            }
        }
    }

    fn refuses(&self, npc: &Npc, serving: &crate::world::consumption::Serving) -> bool {
        let needs = &npc.needs;
        let room = (
            needs.healthy_kcal - needs.stored_kcal - needs.stomach_kcal,
            needs.thirst,
        );
        serving.item.is_some_and(|id| self.resident_refuses(id))
            || self.diet_refuses(serving, &self.resident_mutations(npc), room)
    }

    /// BN `consume_food`: the serving with the highest rating.
    fn best_meal(
        &self,
        npc: &Npc,
    ) -> Option<(
        Supply,
        crate::world::consumption::Serving,
        Option<crate::world::items::FoodState>,
    )> {
        let needs = &npc.needs;
        let want_hunger = ((needs.healthy_kcal - needs.stored_kcal) / 10).max(0);
        let want_quench = needs.thirst.max(0);
        let mut best = (0.0, None);
        for (supply, kind) in self.supplies(npc) {
            let Some((serving, food)) = self.serving(npc, &supply, kind) else {
                continue;
            };
            let (Some(def), Some(details)) = (
                self.item_definition(serving.kind),
                self.map.catalog().food_details(serving.kind),
            ) else {
                continue;
            };
            let shelf = serving.stats.spoils_seconds;
            let morsel = rules::Morsel {
                kcal: serving.stats.kcal,
                quench: serving.stats.quench,
                fun: details.fun,
                healthy: serving.stats.healthy,
                parasites: serving.stats.parasites > 0 && !def.flags.contains("NO_PARASITES"),
                used: !def.uses.is_empty() || !def.use_actions.is_empty(),
                rot: if shelf == 0 {
                    0.0
                } else {
                    serving.age_seconds as f32 / shelf as f32
                },
            };
            let weight = rules::rate_food(&morsel, want_hunger, want_quench);
            if weight > best.0 && !self.refuses(npc, &serving) {
                best = (weight, Some((supply, serving, food)));
            }
        }
        best.1
    }

    /// Nearby clean potable water vessel on the ground of `npc.zone` (active or
    /// parked) so posted shelter allies can drink during off-zone catch-up.
    fn nearby_water(
        &self,
        npc: &Npc,
    ) -> Option<(
        u64,
        crate::world::consumption::Serving,
        crate::world::items::FoodState,
    )> {
        struct Candidate {
            key: (bool, u16, u64),
            id: u64,
            serving: crate::world::consumption::Serving,
            food: crate::world::items::FoodState,
        }
        const REACH: u16 = 4;
        let map = self.zone_map(&npc.zone)?;
        let candidates = self.ground_liquid_vessels(&npc.zone, npc.position, REACH);
        let mut best: Option<Candidate> = None;
        for (id, batch) in candidates {
            let Some(pos) = batch.position else {
                continue;
            };
            let dist = distance(npc.position, pos);
            if dist > REACH {
                continue;
            }
            if self.in_wave(gates::W_COMPANION_WATER_REACH)
                && !water_reachable(map, npc.position, pos, REACH)
            {
                continue;
            }
            if map.faction_owner(pos).is_some_and(|f| f != npc.faction)
                || self
                    .item_owner(id)
                    .is_some_and(|owner| owner != npc.faction)
                || map
                    .at(pos)
                    .is_some_and(|cell| super::super::items::has_flag(cell, "SEALED"))
            {
                continue;
            }
            let Some(liquid) = batch.contents.filter(|l| l.charges > 0 && l.poison == 0) else {
                continue;
            };
            let Some(food) = self.ground_vessel_food(&npc.zone, id, batch) else {
                continue;
            };
            if food.stats.quench <= 0
                || food.stats.healthy < 0
                || food.stats.parasites > 0
                || food.freshness == Freshness::Rotten
            {
                continue;
            }
            let serving = crate::world::consumption::Serving {
                item: Some(id),
                kind: food.kind,
                stats: food.stats,
                freshness: food.freshness,
                age_seconds: food.age_seconds,
                poison: 0,
                marks: liquid.marks,
            };
            if self.refuses(npc, &serving) {
                continue;
            }
            let sealed = self
                .item_definition(batch.kind)
                .is_some_and(|d| d.unseals_into.is_some());
            let key = (sealed, dist, id);
            if best.as_ref().map_or(true, |b| key < b.key) {
                best = Some(Candidate {
                    key,
                    id,
                    serving,
                    food,
                });
            }
        }
        best.map(|c| (c.id, c.serving, c.food))
    }

    /// Eat while hungry or thirsty. Far from danger the limits are higher.
    fn dine(&mut self, id: u32) {
        let rates = self.map.catalog().needs_rates();
        for _ in 0..100 {
            let npc = self.npc(id).expect("resident");
            let needs = &npc.needs;
            let cap = needs.healthy_kcal;
            let held = needs.stored_kcal + needs.stomach_kcal;
            let thirsty = if self.threatened(npc) {
                needs.thirst > 480
            } else {
                needs.thirst > 120
            };
            let hungry = if self.threatened(npc) {
                held < cap / 4 * 3
            } else {
                held < cap / 20 * 19
            };
            if !thirsty && !hungry {
                return;
            }
            let at = npc.position;
            let ally = self.player_ally(npc);
            let meal = self.best_meal(npc);
            if thirsty && ally && !meal.as_ref().is_some_and(|(_, s, _)| s.stats.quench > 0) {
                let nearby = self
                    .nearby_water(npc)
                    .map(|(vessel, serving, food)| (npc.zone.clone(), vessel, serving, food));
                if let Some((zone, vessel, serving, food)) = nearby {
                    if self.drink_from_ground_vessel(&zone, vessel, food) {
                        let npc = self.npc_mut(id);
                        npc.needs.ingest(serving.stats, false, rates);
                        npc.moves = npc.moves.saturating_sub(MEAL_MOVES);
                        self.tell(id, at, Deed::Eats { item: serving.kind });
                        continue;
                    }
                }
            }
            let Some((supply, serving, food)) = meal else {
                if !ally {
                    // BN feeds those who follow nobody.
                    let needs = &mut self.npc_mut(id).needs;
                    needs.stored_kcal = cap;
                    needs.thirst = 0;
                    needs.hunger = 0;
                }
                return;
            };
            self.spend_supply(id, &supply, food);
            let npc = self.npc_mut(id);
            npc.needs.ingest(serving.stats, false, rates);
            npc.moves = npc.moves.saturating_sub(MEAL_MOVES);
            self.tell(id, at, Deed::Eats { item: serving.kind });
        }
    }

    /// Pain decays and painkiller comes and goes in five minutes.
    fn recover_pain(&mut self, id: u32, now: u64) {
        let npc = self.npc(id).expect("resident");
        let Some(state) = npc.features.survival.as_deref() else {
            return;
        };
        let from = now - TICK;
        let mut painkiller = state.painkiller;
        for (effect, dose) in &state.doses {
            let (start, end) = (dose.from.max(from), dose.until.min(now));
            if end > start {
                painkiller = rules::relieve(effect, painkiller, start / MOVES, end / MOVES);
            }
        }
        let pain = state.pain;
        let less = if pain > 0 {
            let value = 0.2 + f32::from(pain) / 50.0;
            self.npc_mut(id).needs.share(value)
        } else {
            0
        };
        let state = self.state_mut(id);
        state.pain = pain.saturating_sub(less.max(0) as u16);
        state.painkiller = painkiller.saturating_sub(1);
        state.doses.retain(|_, d| d.until > now);
    }

    /// `Character::regen` for one tick.
    fn recover_tick(&mut self, id: u32, now: u64, slept: bool) {
        self.recover_pain(id, now);
        let npc = self.npc(id).expect("resident");
        let rate = self.map.catalog().resident_healing_rate();
        let health = npc.needs.health;
        let (body, mending) = self.resident_body(npc);
        let natural = rules::natural(rate, slept, body, health);
        if natural > 0.0 {
            let heal = self.npc_mut(id).needs.share(natural).max(0);
            if heal > 0 {
                for part in CARE_ORDER {
                    let Some(broken) = self.limb_state(id, part) else {
                        continue;
                    };
                    let amount = if broken {
                        self.npc_mut(id).needs.share(heal as f32 * mending)
                    } else {
                        heal
                    };
                    if amount > 0 {
                        self.heal_part(id, part, amount.min(i32::from(u16::MAX)) as u16);
                        self.state_mut(id).mended |= 1 << part.main_index();
                    }
                }
            }
        } else if natural < 0.0 {
            let rot = self.npc_mut(id).needs.share(-natural).max(0);
            if rot > 0 {
                self.rot_resident(id, rot.min(i32::from(u16::MAX)) as u16);
                if !self.npc(id).expect("resident").alive() {
                    return;
                }
                self.feel_resident_pain(id, rot.min(i32::from(u16::MAX)) as u16);
            }
        }
        self.recover_by_medicine(id, now, slept);
    }

    /// Whether a part that the resident has is broken.
    fn limb_state(&self, id: u32, part: BodyPart) -> Option<bool> {
        let npc = self.npc(id).expect("resident");
        match npc.profile().and_then(|p| p.parts.as_ref()) {
            Some(parts) => parts.iter().find(|p| p.0 == part).map(|p| p.1.broken),
            None => (part == BodyPart::Torso).then_some(false),
        }
    }

    fn recover_by_medicine(&mut self, id: u32, now: u64, slept: bool) {
        let dressings = *self.map.catalog().dressing_rules();
        for part in CARE_ORDER {
            let npc = self.npc(id).expect("resident");
            let key = part.main_index() as u8;
            let Some(mut row) = npc
                .features
                .survival
                .as_ref()
                .and_then(|s| s.dressings.get(&key).copied())
            else {
                continue;
            };
            let (body, mending) = self.resident_body(npc);
            let factor = rules::medicine_factor(slept, body, npc.needs.health).max(0.0);
            let (bandage, disinfect) = (row.left(false, now), row.left(true, now));
            let rate = dressings.rate_x100(part, bandage, disinfect);
            // Hundredths of HP a day, for one of 288 ticks.
            let mut share = rate as f32 / 100.0 / 288.0 * factor;
            if self.limb_state(id, part) == Some(true) {
                share *= mending;
            }
            let amount = self.npc_mut(id).needs.share(share).max(0);
            let amount = amount.min(i32::from(u16::MAX)) as u16;
            self.heal_part(id, part, amount);
            let full = self
                .limbs(self.npc(id).expect("resident"))
                .iter()
                .any(|l| l.part == part && l.hp >= l.max);
            for second in [false, true] {
                let wounds = if second {
                    &mut row.disinfect_wounds
                } else {
                    &mut row.bandage_wounds
                };
                let healed = *wounds > 0 && amount >= *wounds;
                *wounds = wounds.saturating_sub(amount);
                if healed || full || row.until(second) <= now {
                    row.end(second);
                }
            }
            let rows = &mut self.state_mut(id).dressings;
            if row == Dressing::default() {
                rows.remove(&key);
            } else {
                rows.insert(key, row);
            }
        }
    }

    /// `enforce_minimum_healing`: a part that did not recover by itself gets
    /// one point.
    fn minimum_healing(&mut self, id: u32) {
        let npc = self.npc(id).expect("resident");
        let mended = npc.features.survival.as_ref().map_or(0, |s| s.mended);
        for part in CARE_ORDER {
            if mended & (1 << part.main_index()) == 0 {
                self.heal_part(id, part, 1);
            }
        }
        if let Some(state) = &mut self.npc_mut(id).features.survival {
            state.mended = 0;
        }
    }

    /// The five-minute ticks of a resident in games of this wave.
    pub(super) fn live(&mut self, id: u32, start: u64) {
        let mut rates = self.map.catalog().needs_rates();
        let fed = !self.map.catalog().resident_food();
        // BN residents burn a quarter.
        rates.hunger *= if fed { 0.0 } else { 0.25 };
        rates.thirst *= if fed { 0.0 } else { 0.25 };
        let mut now = (start / TICK + 1) * TICK;
        while now <= self.elapsed_moves {
            let asleep = self.companion_sleep_state(id);
            let state = &mut self.community.as_mut().expect("enabled").state;
            let n = &mut state.npcs[id as usize - 1];
            if n.hp == 0 {
                return;
            }
            let (food, water) = match n.duty {
                Duty::Settled | Duty::Forage => state.camps.get_mut(&n.zone),
                Duty::Guard | Duty::Follow => None,
            }
            .map_or((&mut n.food_kcal, &mut n.water), |camp| {
                (&mut camp.food_kcal, &mut camp.water)
            });
            let slept = n.needs.settle_tick(rates, food, water, asleep);
            if fed {
                n.needs.stored_kcal = n.needs.healthy_kcal;
                n.needs.stomach_kcal = 0;
                n.needs.thirst = 0;
                n.needs.hunger = 0;
                n.needs.fatigue = n.needs.fatigue.min(192);
                n.needs.death = None;
            }
            if n.needs.death.is_some() {
                return self.hurt_npc(id, u16::MAX);
            }
            self.recover_tick(id, now, slept);
            if !self.npc(id).expect("resident").alive() {
                return;
            }
            self.companion_sleep_tick(id, now);
            if now % DAY == 0 {
                self.minimum_healing(id);
            }
            self.dine(id);
            let npc = self.npc(id).expect("resident");
            // A resident away from the player's floor takes no turns.
            if npc.zone != self.active_zone() {
                let supplies = self.supplies(npc);
                if let Some(Plan::Relieve { supply, kind }) = self.relief_plan(npc, &supplies) {
                    self.take_painkiller(id, &supply, kind, now);
                }
            }
            self.tidy(id);
            now += TICK;
        }
        // A dressing can end between recovery ticks. Process earlier ticks
        // before dropping it so long waits heal just like shorter waits.
        let now = self.elapsed_moves;
        if let Some(state) = &mut self.npc_mut(id).features.survival {
            if !state.dressings.is_empty() {
                state.dressings.retain(|_, row| {
                    for disinfect in [false, true] {
                        if row.until(disinfect) <= now {
                            row.end(disinfect);
                        }
                    }
                    *row != Dressing::default()
                });
                self.tidy(id);
            }
        }
    }

    /// `Character::mod_pain` of a resident.
    pub(in crate::world) fn feel_resident_pain(&mut self, id: u32, amount: u16) {
        if !self.in_wave(gates::NPC_SURVIVAL) || amount == 0 {
            return;
        }
        let npc = self.npc(id).expect("resident");
        if !npc.alive() {
            return;
        }
        let traits = self.resident_mutations(npc);
        if traits.iter().any(|m| m.id == "NOPAIN") {
            return;
        }
        let gain: f32 = traits.iter().map(|m| m.traits.values.pain_gain).sum();
        let felt = (f32::from(amount) * (1.0 + gain)).max(0.0) as u16;
        if felt > 0 {
            let state = self.state_mut(id);
            state.pain = state.pain.saturating_add(felt);
        }
    }

    /// `Creature::deal_damage_handle_type`: the pain of each damage type.
    fn pain_of_damage(&mut self, id: u32, kind: DamageType, damage: u16) {
        let divisor = match kind {
            DamageType::Bash => 5.0,
            DamageType::Acid => 3.0,
            _ => 4.0,
        };
        let value = f32::from(damage) / divisor;
        let amount = self.npc_mut(id).needs.share(value).max(0);
        self.feel_resident_pain(id, amount.min(i32::from(u16::MAX)) as u16);
    }

    /// The pain of a blow, before the health goes.
    pub(super) fn pain_of_blow(&mut self, id: u32, report: &AttackReport) {
        if !self.in_wave(gates::NPC_SURVIVAL) {
            return;
        }
        for row in &report.damage {
            let damage = row.dealt.min(self.npc(id).expect("resident").hp);
            self.pain_of_damage(id, row.kind, damage);
        }
    }

    /// The pain of a loss of health without a report, taken as a bash.
    pub(super) fn pain_of_loss(&mut self, id: u32, damage: u16) {
        let hp = self.npc(id).map_or(0, |n| n.hp);
        if self.in_wave(gates::NPC_SURVIVAL) && damage < hp {
            self.pain_of_damage(id, DamageType::Bash, damage);
        }
    }

    /// `Character::apply_damage` of a resident who lives on: pain, and damage
    /// spoils a dressing.
    pub(super) fn resident_harmed(&mut self, id: u32, part: BodyPart, damage: u16) {
        if !self.in_wave(gates::NPC_SURVIVAL) {
            return;
        }
        self.feel_resident_pain(id, damage / 2);
        let now = self.elapsed_moves;
        let rules = *self.map.catalog().dressing_rules();
        let key = part.main_index() as u8;
        let Some(mut row) = self
            .npc(id)
            .and_then(|n| n.features.survival.as_ref())
            .and_then(|s| s.dressings.get(&key).copied())
        else {
            return;
        };
        let value = f32::from(damage) / 5.0;
        let mut spoiled = self.npc_mut(id).needs.share(value).max(0) as u64;
        for second in [false, true] {
            let Some(left) = row.left(second, now).filter(|_| spoiled > 0) else {
                continue;
            };
            let level = u64::from(rules.intensity(second, left));
            let lost = spoiled.saturating_mul(6 * 3600 * MOVES);
            let until = row.until(second).saturating_sub(lost);
            if until <= now {
                row.end(second);
            } else if second {
                row.disinfected_until = until;
            } else {
                row.bandaged_until = until;
            }
            spoiled = spoiled.saturating_sub(level);
        }
        let rows = &mut self.state_mut(id).dressings;
        if row == Dressing::default() {
            rows.remove(&key);
        } else {
            rows.insert(key, row);
        }
        self.tidy(id);
    }

    /// The dressings of a resident as BN's effects, for the screens.
    pub(super) fn dressing_effects(&self, id: u32) -> Vec<(bool, BodyPart, u32, u16)> {
        let now = self.elapsed_moves;
        let Some(state) = self.npc(id).and_then(|n| n.features.survival.as_ref()) else {
            return Vec::new();
        };
        let rules = self.map.catalog().dressing_rules();
        let mut rows = Vec::new();
        for second in [false, true] {
            for part in BodyPart::MAIN {
                let row = state.dressings.get(&(part.main_index() as u8));
                if let Some(left) = row.and_then(|r| r.left(second, now)) {
                    let level = rules.intensity(second, left).min(u32::from(u16::MAX));
                    rows.push((second, part, left, level as u16));
                }
            }
        }
        rows
    }

    /// Dressings of a new resident from a save: seconds left and the healing
    /// still to do, `None` for one that BN did not write.
    pub(super) fn keep_dressing(&mut self, id: u32, part: BodyPart, disinfect: bool, seconds: u32) {
        let limbs = self.limbs(self.npc(id).expect("resident"));
        let Some(limb) = limbs.iter().find(|l| l.part == part) else {
            return;
        };
        let missing = limb.max - limb.hp;
        let longest = (LONGEST_DRESSING / MOVES) as u32;
        if seconds == 0 {
            return;
        }
        let until = self.elapsed_moves + u64::from(seconds.min(longest)) * MOVES;
        let row = self
            .state_mut(id)
            .dressings
            .entry(part.main_index() as u8)
            .or_default();
        if disinfect {
            (row.disinfected_until, row.disinfect_wounds) = (until, missing);
        } else {
            (row.bandaged_until, row.bandage_wounds) = (until, missing);
        }
    }

    /// Record that a wound of the start is gone.
    fn end_wound(&mut self, id: u32, effect: &str, part: BodyPart) {
        let Some((start, name)) = self.remove_affliction(id, effect, part) else {
            return;
        };
        // Combat advances the clock of an imported bleed every turn and
        // can also start a new one at move zero. Only the original profile
        // tells us which cures the loader needs to replay.
        let original = if effect == "bleed" {
            let npc = self.npc(id).expect("patient");
            let community = self.community.as_ref().expect("enabled");
            let active = |a: &super::body::Affliction| {
                a.id == effect && a.part == name && a.lasts(self.elapsed_moves)
            };
            !npc.exchanged()
                && (community
                    .starting_bleeds
                    .get(&id)
                    .is_some_and(|rows| rows.iter().any(active))
                    || self
                        .distant_profile_baseline(npc)
                        .is_some_and(|p| p.afflictions.iter().any(active)))
        } else {
            start == 0
        };
        if original {
            self.state_mut(id).cured.insert((effect.to_owned(), name));
        }
    }
}
