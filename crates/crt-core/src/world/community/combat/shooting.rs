//! Resident shooting, aiming, reloading and friendly-fire avoidance
//! (`npc::method_of_attack`, `ranged::aim_per_move`, `npc::confident_gun_mode_range`).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::super::super::{
    combat::{Marksman, ResidentShot, Target},
    gates,
    items::CargoSupply,
    ranged::{burst_penalty, logistic_rate, Dispersion},
    World,
};
use super::super::{Aim, Engagement, Npc, NpcGear};
use super::{Combat, Step};
use crate::{GunStats, Item, Point, ShotStats, MOVES_PER_TURN};

pub(super) const UNAIMED: f64 = 3000.0;
const MAX_AIMED: u32 = 3_000_000;

/// Resident aiming and gear delta inside `Combat`. All fields omit their
/// default so untouched saves stay unchanged.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Gunner {
    /// Thousandths taken off `UNAIMED` (3_000_000 - recoil * 1000).
    #[serde(skip_serializing_if = "super::super::is_zero")]
    pub aimed: u32,
    /// Items from the start or trade that went into a gun or were spent.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub spent: BTreeSet<u64>,
    /// Magazines ejected from a gun that were not in the starting carried list.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub freed: BTreeSet<u64>,
}

impl Gunner {
    pub(super) fn recoil(&self) -> f64 {
        f64::from(MAX_AIMED.saturating_sub(self.aimed)) / 1000.0
    }

    pub(super) fn set_recoil(&mut self, recoil: f64) {
        let clamped = (recoil * 1000.0).round().clamp(0.0, f64::from(MAX_AIMED)) as u32;
        self.aimed = MAX_AIMED - clamped;
    }

    pub(super) fn put_in(&mut self, gear: &mut NpcGear, id: u64) {
        gear.carried.retain(|&x| x != id);
        if !self.freed.remove(&id) {
            self.spent.insert(id);
        }
    }

    pub(super) fn take_out(&mut self, gear: &mut NpcGear, id: u64) {
        if !gear.carried.contains(&id) {
            gear.carried.push(id);
            gear.carried.sort_unstable();
        }
        if !self.spent.remove(&id) {
            self.freed.insert(id);
        }
    }
}

/// Apply `Gunner`'s `spent`/`freed` delta to a gear snapshot before `regrip`.
pub(super) fn restock(gear: &mut NpcGear, gunner: &Gunner) {
    if gunner.spent.is_empty() && gunner.freed.is_empty() {
        return;
    }
    gear.carried.retain(|id| !gunner.spent.contains(id));
    for &id in &gunner.freed {
        if !gear.carried.contains(&id) {
            gear.carried.push(id);
        }
    }
    gear.carried.sort_unstable();
}

/// The person behind the gun. Encumbrance is 0 until residents carry one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shooter {
    pub strength: u8,
    pub dexterity: u8,
    pub perception: u8,
    pub weapon: u8,
    pub marksmanship: u8,
}

/// One gun as currently configured.
#[derive(Clone, Copy, Debug)]
pub(super) struct Arm<'a> {
    pub gun: &'a GunStats,
    pub shot: &'a ShotStats,
    pub ammo_dispersion: i32,
    pub volume_ml: u64,
    pub iron: bool,
}

/// BN `ranged::effective_dispersion` with zero eye encumbrance.
fn sight_limit(perception: u8, sight_dispersion: u16) -> f64 {
    let penalty = (f64::from(20_u8.saturating_sub(perception)) * 1.2).max(0.0) as i32;
    (i32::from(sight_dispersion) + penalty).max(0) as f64
}

/// BN `ranged::get_most_accurate_sight`: best dispersion limit of iron and
/// fitted optic sights.
fn best_sight(perception: u8, gun: &GunStats) -> f64 {
    let mut best = sight_limit(perception, gun.sight_dispersion);
    for &(sight, _) in &gun.mounts.sights {
        best = best.min(sight_limit(perception, sight));
    }
    best
}

impl Shooter {
    /// BN `ranged::effective_dispersion` with zero eye encumbrance.
    fn limit(&self, sight_dispersion: u16) -> f64 {
        sight_limit(self.perception, sight_dispersion)
    }

    /// BN `ranged::get_most_accurate_sight`: best dispersion limit of iron and
    /// fitted optic sights.
    pub(super) fn sight(&self, arm: &Arm<'_>) -> f64 {
        best_sight(self.perception, arm.gun)
    }

    /// Strength bonus from weapon skill (BN: +1 at 4, +2 at 8, +3 at 10).
    pub(super) fn effective_strength(&self) -> u8 {
        let bonus =
            u8::from(self.weapon >= 4) + u8::from(self.weapon >= 8) + u8::from(self.weapon >= 10);
        self.strength.saturating_add(bonus)
    }

    /// BN `ranged::aim_per_move` with zero hand/eye encumbrance.
    pub(super) fn aim_per_move(&self, arm: &Arm<'_>, recoil: f64) -> f64 {
        let iron_speed = if arm.gun.mounts.disable_sights || !arm.iron {
            0.0
        } else {
            6.0
        };
        let iron_limit = self.limit(arm.gun.sight_dispersion);
        let (mut sight_speed, mut sight_limit) = if iron_limit < recoil {
            (iron_speed, iron_limit)
        } else {
            (-1.0, self.sight(arm))
        };
        for &(sight, bonus) in &arm.gun.mounts.sights {
            let floor = self.limit(sight);
            if floor < recoil && f64::from(bonus) > sight_speed {
                sight_speed = f64::from(bonus);
                sight_limit = floor;
            }
        }
        if sight_speed < 0.0 {
            return 0.0;
        }
        let skill_factor = match arm.gun.skill.as_str() {
            "pistol" => 2.0,
            "rifle" => 0.9,
            _ => 1.0,
        };
        let volume_mult = if arm.volume_ml >= 9000 {
            0.1
        } else {
            (10_000.0 - arm.volume_ml as f64) / 10_000.0
        };
        let speed = (10.0
            + skill_factor * f64::from(self.weapon.min(10))
            + (f64::from(self.dexterity) - 8.0)
            + sight_speed)
            * volume_mult
            * 6.5;
        let point_shoot = (if self.weapon >= 6 {
            i32::from(self.weapon) - 4
        } else {
            0
        }) + (if self.marksmanship >= 8 {
            i32::from(self.marksmanship) - 6
        } else {
            0
        });
        if point_shoot > 0 && recoil > UNAIMED / 2.0 {
            (speed * f64::from(point_shoot)).clamp(5.0, UNAIMED * 0.5)
        } else {
            let step = (speed * logistic_rate(recoil)).max(5.0);
            step.min((recoil - sight_limit).max(0.0))
        }
    }

    /// Aim for up to `moves`. Returns `(moves_used, new_recoil)`.
    pub(super) fn aim(&self, arm: &Arm<'_>, mut recoil: f64, moves: u32) -> (u32, f64) {
        let mut used = 0;
        while used < moves && recoil > 0.0 {
            let step = self.aim_per_move(arm, recoil);
            if step <= 0.0 {
                break;
            }
            recoil = (recoil - step).max(0.0);
            used += 1;
        }
        (used, recoil)
    }

    fn is_amateur(&self) -> bool {
        self.weapon < 2 && self.marksmanship < 4
    }

    fn draw_too_weak(&self, gun: &GunStats) -> bool {
        gun.str_draw && u16::from(self.effective_strength()) * 4 < u16::from(gun.min_strength) * 3
    }

    /// BN `npc_ai` skill dispersion penalty.
    pub(super) fn from_skill(s: f64, w: f64) -> f64 {
        if s >= 10.0 {
            0.0
        } else if s >= 5.0 {
            3.0 * (10.0 - s) + w * (10.0 - s) * 1.25 / 5.0
        } else {
            3.0 * (10.0 - s) + w * (1.25 + (5.0 - s) * 3.75 / 5.0)
        }
    }

    /// Dispersion model for an actual shot (ammo dispersion is NOT doubled).
    pub(super) fn dispersion(
        &self,
        arm: &Arm<'_>,
        recoil: f64,
        burst: u16,
        weather: f64,
    ) -> Dispersion {
        let weapon = f64::from(arm.shot.dispersion);
        let skill = ((f64::from(self.marksmanship) + f64::from(self.weapon)) / 2.0).min(10.0);
        let penalty = if burst > 1 {
            burst_penalty(arm.shot.recoil, self.strength, self.dexterity, self.weapon)
        } else {
            0
        };
        let mult = if self.is_amateur() || self.draw_too_weak(arm.gun) {
            2.0
        } else {
            1.0
        };
        Dispersion {
            weapon,
            linear: [
                f64::from(20_u8.saturating_sub(self.dexterity) / 2),
                0.0,
                Self::from_skill(skill, weapon) + weather,
                0.0,
                recoil + f64::from(penalty),
            ],
            multiplier: mult,
        }
    }

    /// BN `npc::confident_gun_mode_range`: truncates `recoil` to whole MoA and
    /// adds `ammo_dispersion` once more outside the multiplier.
    pub(super) fn confident(
        &self,
        arm: &Arm<'_>,
        table: &[i32],
        recoil: f64,
        burst: u16,
        factor: f64,
    ) -> u16 {
        let weapon = f64::from(arm.shot.dispersion);
        let skill = ((f64::from(self.marksmanship) + f64::from(self.weapon)) / 2.0).min(10.0);
        let penalty = if burst > 1 {
            burst_penalty(arm.shot.recoil, self.strength, self.dexterity, self.weapon)
        } else {
            0
        };
        let mult = if self.is_amateur() || self.draw_too_weak(arm.gun) {
            2.0
        } else {
            1.0
        };
        let base = weapon
            + f64::from(20_u8.saturating_sub(self.dexterity) / 2)
            + Self::from_skill(skill, weapon)
            + f64::from(recoil.trunc() as i32)
            + f64::from(penalty);
        let total = (base * mult + f64::from(arm.ammo_dispersion)) as i32;
        let even = table.iter().take_while(|&&entry| entry > total).count();
        ((even as f64 * factor) as u16).max(1)
    }

    /// BN `ranged::time_to_attack` for a gun skill.
    pub(super) fn attack_cost(&self, gun: &GunStats) -> u32 {
        let (minimum, reduction) = gun.attack_time;
        gun.fire_time
            .saturating_sub(reduction.saturating_mul(u32::from(self.weapon)))
            .max(minimum)
    }

    /// BN `item::ideal_ranged_dps`. When `loaded` is true, `extra_ammo_damage`
    /// is added (BN adds ammo damage once in `gun_damage()` and once again).
    pub(super) fn ranged_value(
        &self,
        arm: &Arm<'_>,
        burst: u16,
        capacity: u16,
        loaded: bool,
        ammo_damage: f64,
    ) -> f64 {
        let burst = burst.max(1);
        let base_damage: f64 = arm.shot.damage.iter().map(|u| f64::from(u.amount)).sum();
        let damage = base_damage + if loaded { ammo_damage } else { 0.0 };
        let sight = self.sight(arm);
        let target_recoil = ((UNAIMED - sight) / 10.0 + sight).trunc();
        let mut moves = self.attack_cost(arm.gun);
        if !loaded {
            let shots_per_reload = if arm.gun.integral() || arm.gun.reload_and_shoot {
                1
            } else {
                (capacity / burst).max(1)
            };
            moves += arm.gun.reload_time / u32::from(shots_per_reload);
        }
        let mut recoil = UNAIMED;
        let mut aim_moves = 0_u32;
        while recoil > target_recoil {
            let step = self.aim_per_move(arm, recoil);
            if step <= 0.0 {
                break;
            }
            recoil = (recoil - step).max(0.0);
            aim_moves += 1;
        }
        moves += aim_moves;
        damage * f64::from(burst) / (f64::from(moves.max(1)) / 100.0)
    }

    /// BN `npc_ai::gun_value` for `wielded_value` / `character_danger`.
    pub(super) fn gun_value(
        &self,
        arm: &Arm<'_>,
        burst: u16,
        capacity: u16,
        ammo_damage: f64,
    ) -> f64 {
        let dps = self.ranged_value(arm, burst, capacity, false, ammo_damage);
        let weapon = f64::from(arm.shot.dispersion);
        let skill = ((f64::from(self.marksmanship) + f64::from(self.weapon)) / 2.0).min(10.0);
        let mult = if self.is_amateur() || self.draw_too_weak(arm.gun) {
            2.0
        } else {
            1.0
        };
        let total = (weapon
            + f64::from(20_u8.saturating_sub(self.dexterity) / 2)
            + Self::from_skill(skill, weapon))
            * mult
            + f64::from(arm.ammo_dispersion);
        (dps * dispersion_factor(total)).max(0.0)
    }
}

fn dispersion_factor(total: f64) -> f64 {
    const TABLE: [(f64, f64); 8] = [
        (0.0, 2.0),
        (100.0, 1.8),
        (200.0, 1.6),
        (300.0, 1.45),
        (450.0, 1.3),
        (700.0, 1.15),
        (1000.0, 1.0),
        (2000.0, 0.1),
    ];
    if total <= TABLE[0].0 {
        return TABLE[0].1;
    }
    for w in TABLE.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        if total <= x1 {
            return y0 + (y1 - y0) * (total - x0) / (x1 - x0);
        }
    }
    TABLE[TABLE.len() - 1].1
}

/// BN `npc::confidence_mult`.
pub(super) fn confidence(aim: Aim, ally: bool, emergency: bool) -> f64 {
    if !ally {
        return 1.0;
    }
    match aim {
        Aim::WhenConvenient => {
            if emergency {
                1.5
            } else {
                1.0
            }
        }
        Aim::Spray => 2.0,
        Aim::Precise => {
            if emergency {
                1.0
            } else {
                0.75
            }
        }
        Aim::StrictlyPrecise => 0.5,
    }
}

/// Largest burst mode that fits `shots` and satisfies `fits(burst)`.
/// Ties break by the earliest mode name (BTreeMap order).
pub(super) fn best_mode(
    modes: &BTreeMap<String, u16>,
    shots: u16,
    fits: impl Fn(u16) -> bool,
) -> Option<(&str, u16)> {
    let mut best: Option<(&str, u16)> = None;
    for (name, &qty) in modes {
        if qty == 0 || qty > shots || !fits(qty) {
            continue;
        }
        if best.map_or(true, |(_, prev)| qty > prev) {
            best = Some((name.as_str(), qty));
        }
    }
    best
}

fn smallest_burst(modes: &BTreeMap<String, u16>) -> u16 {
    modes
        .values()
        .copied()
        .filter(|&q| q > 0)
        .min()
        .unwrap_or(1)
}

fn heading_deg(from: Point, to: Point) -> f64 {
    let dx = f64::from(to.x) - f64::from(from.x);
    let dy = f64::from(to.y) - f64::from(from.y);
    dy.atan2(dx).to_degrees().rem_euclid(360.0)
}

/// BN `npc::wont_hit_friend` inverted: returns true when firing at `target`
/// endangers at least one friend in the cone.
pub(super) fn endangers(
    from: Point,
    target: Point,
    friends: &[Point],
    distance: impl Fn(Point, Point) -> u16,
) -> bool {
    if distance(from, target) <= 1 {
        return false;
    }
    let aim_angle = heading_deg(from, target);
    friends.iter().any(|&friend| {
        let dist = distance(from, friend);
        if dist <= 1 {
            return false;
        }
        let diff = (heading_deg(from, friend) - aim_angle).abs();
        let angle = diff.min(360.0 - diff);
        let limit = if dist <= 2 { 60.0 } else { 30.0 };
        angle < limit
    })
}

/// BN `npc::avoid_friendly_fire`: candidate neighbour squares, sorted stably
/// in order NW, N, NE, E, SE, S, SW, W by `dist(p, target) - dist(p, centre)`.
pub(super) fn sidesteps(
    from: Point,
    target: Point,
    friends: &[Point],
    distance: impl Fn(Point, Point) -> u16,
) -> Vec<Point> {
    if friends.is_empty() {
        return Vec::new();
    }
    let count = friends.len() as f64;
    let sum_x: f64 = friends.iter().map(|p| f64::from(p.x)).sum();
    let sum_y: f64 = friends.iter().map(|p| f64::from(p.y)).sum();
    let centre = Point {
        x: (sum_x / count).round().clamp(0.0, f64::from(u16::MAX)) as u16,
        y: (sum_y / count).round().clamp(0.0, f64::from(u16::MAX)) as u16,
    };
    let mut ring: Vec<(i32, Point)> = super::threat::RING
        .iter()
        .filter_map(|&(dx, dy)| {
            Some(Point {
                x: u16::try_from(i32::from(from.x) + dx).ok()?,
                y: u16::try_from(i32::from(from.y) + dy).ok()?,
            })
        })
        .map(|p| {
            let score = i32::from(distance(p, target)) - i32::from(distance(p, centre));
            (score, p)
        })
        .collect();
    ring.sort_by_key(|&(score, _)| score);
    ring.into_iter().map(|(_, p)| p).collect()
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Need {
    pub rounds: u16,
    pub capacity: u16,
    pub required: u16,
    pub integral: bool,
}

/// BN `reload_selection.cpp`: loaded magazines before loose rounds, then
/// fewest moves, most rounds, lowest id.
pub(super) fn select(state: Need, danger: bool, supplies: &[CargoSupply]) -> Option<(u64, u16)> {
    if state.rounds >= state.capacity && state.rounds >= state.required {
        return None;
    }
    let best = supplies
        .iter()
        .filter(|s| {
            if s.magazine {
                s.rounds > state.rounds && (!danger || s.rounds > state.required)
            } else {
                state.rounds < state.capacity && (danger || state.integral)
            }
        })
        .min_by_key(|s| (!s.magazine, s.cost, std::cmp::Reverse(s.rounds), s.id))?;
    let qty = if best.magazine {
        best.rounds
    } else if danger {
        state
            .required
            .saturating_sub(state.rounds)
            .max(1)
            .min(best.rounds)
            .min(state.capacity.saturating_sub(state.rounds))
    } else {
        state.capacity.saturating_sub(state.rounds).min(best.rounds)
    };
    (qty > 0).then_some((best.id, qty))
}

/// Validate `Combat::gunner` against the saved world.
pub(super) fn check_gunner(
    case: &super::super::features::Case<'_, '_>,
    gunner: &Gunner,
) -> Result<()> {
    let w = case.world;
    let npc = case.npc;
    let held = npc.gear.as_ref().and_then(|g| g.weapon);
    let carried = npc.gear.as_ref().map_or(&[][..], |g| g.carried.as_slice());
    let has_gun = held.is_some_and(|id| w.cargo_gun(id).is_some());
    ensure!(
        w.in_wave(gates::NPC_COMBAT_SHOOTING)
            && npc.alive()
            && *gunner != Gunner::default()
            && gunner.aimed <= MAX_AIMED
            && (gunner.aimed == 0 || has_gun),
        "invalid resident gunner"
    );
    let last_id = w.last_item_id();
    for &id in &gunner.freed {
        ensure!(
            carried.contains(&id)
                && w.cargo_item(id).is_some_and(|it| w
                    .map
                    .catalog()
                    .magazine_stats(it.kind)
                    .is_some())
                && !gunner.spent.contains(&id),
            "invalid resident gunner"
        );
    }
    let own_ids: BTreeSet<u64> = npc.gear.iter().flat_map(|g| g.ids()).collect();
    let installed_mags: BTreeSet<u64> = own_ids
        .iter()
        .filter_map(|&id| w.cargo_gun(id).and_then(|(h, _)| h.magazine))
        .collect();
    for &id in &gunner.spent {
        ensure!(
            (1..=last_id).contains(&id)
                && !own_ids.contains(&id)
                && (installed_mags.contains(&id)
                    || (w.cargo_item(id).is_none() && w.instance(id).is_none())),
            "invalid resident gunner"
        );
    }
    Ok(())
}

impl World<'_> {
    pub(super) fn resident_guns(&self) -> bool {
        self.in_wave(gates::NPC_COMBAT_SHOOTING) && self.resident_combat() && self.ranged_enabled()
    }

    fn shooter_with_skill(&self, id: u32, gun_skill: Option<&str>) -> Shooter {
        let npc = self.npc(id).expect("registered NPC");
        let c = self.community.as_ref().expect("enabled");
        let seed = c.teacher_seed.unwrap_or(0);
        let mut marksmanship = 0;
        let mut weapon = 0;
        for (skill, _, level) in c.skill_levels(npc, seed).into_iter().flatten() {
            if skill == "gun" {
                marksmanship = level;
            }
            if gun_skill == Some(skill) {
                weapon = level;
            }
        }
        let class = c
            .data
            .templates()
            .get(&npc.template)
            .and_then(|t| c.data.classes().get(&t.class));
        let strength = npc.strength.saturating_add(self.companion_bonuses(id).1);
        Shooter {
            strength: strength.min(255) as u8,
            dexterity: self.resident_dexterity(id).clamp(0, 255) as u8,
            perception: class.map_or(8, |k| k.instructor.stats(seed, id).1),
            weapon,
            marksmanship,
        }
    }

    pub(super) fn shooter(&self, id: u32) -> Shooter {
        let weapon_skill = self
            .npc(id)
            .expect("registered NPC")
            .gear
            .as_ref()
            .and_then(|g| g.weapon)
            .and_then(|wid| self.cargo_gun(wid))
            .map(|(_, gun)| gun.skill.clone());
        self.shooter_with_skill(id, weapon_skill.as_deref())
    }

    pub(super) fn shooter_for(&self, id: u32, gun: &GunStats) -> Shooter {
        self.shooter_with_skill(id, Some(gun.skill.as_str()))
    }

    /// Build `Arm` and effective `ShotStats` for a resident's cargo gun.
    pub(super) fn cargo_arm(
        &self,
        id: u32,
        gun_id: u64,
        ammo_override: Option<Item>,
    ) -> Option<(
        Shooter,
        crate::ShotStats,
        Item,
        u64,
        bool,
        std::borrow::Cow<'_, GunStats>,
    )> {
        let (held, gun) = self.cargo_gun(gun_id)?;
        let ammo = ammo_override
            .or(held.ammo)
            .or_else(|| self.default_ammo_for(&gun))?;
        let shooter = self.shooter_for(id, &gun);
        let shot = self
            .map
            .catalog()
            .configured_shot(&gun, ammo, shooter.effective_strength())?;
        let volume_ml = self.cargo_dimensions(gun_id).map_or(0, |(_, v)| v);
        let iron = true;
        Some((shooter, shot, ammo, volume_ml, iron, gun))
    }

    pub(super) fn resident_recoil(&self, id: u32) -> f64 {
        self.npc(id)
            .and_then(|n| n.features.combat.as_ref())
            .and_then(|c| c.gunner.as_ref())
            .map_or(UNAIMED, Gunner::recoil)
    }

    pub(in crate::world::community) fn set_resident_recoil(&mut self, id: u32, recoil: f64) {
        let npc = self.npc_mut(id);
        let state = npc.features.combat.get_or_insert_with(Default::default);
        let gunner = state.gunner.get_or_insert_with(Default::default);
        gunner.set_recoil(recoil);
        if *gunner == Gunner::default() {
            state.gunner = None;
        }
        if *state == Combat::default() {
            npc.features.combat = None;
        }
    }

    /// Reset a resident's aim to `UNAIMED`, clearing empty `Gunner`/`Combat`.
    pub(in crate::world) fn spoil_aim(&mut self, id: u32) {
        if !self.resident_guns() {
            return;
        }
        let Some(npc) = self
            .community
            .as_mut()
            .and_then(|c| c.state.npcs.get_mut(id.checked_sub(1)? as usize))
        else {
            return;
        };
        if let Some(state) = &mut npc.features.combat {
            if let Some(gunner) = &mut state.gunner {
                gunner.aimed = 0;
                if *gunner == Gunner::default() {
                    state.gunner = None;
                }
            }
            if *state == Combat::default() {
                npc.features.combat = None;
            }
        }
    }

    /// Apply recoil jolt when a resident is hit by an attack (BN `character.cpp:10362-10381`).
    pub(in crate::world) fn jolt(&mut self, id: u32, part: crate::BodyPart) {
        if !self.resident_guns() {
            return;
        }
        let Some(npc) = self.npc(id).filter(|n| n.alive()) else {
            return;
        };
        let Some(wid) = npc.gear.as_ref().and_then(|g| g.weapon) else {
            return;
        };
        let Some((_, ml)) = self.cargo_dimensions(wid) else {
            return;
        };
        let mul = match part {
            crate::BodyPart::ArmL | crate::BodyPart::ArmR => 200_u64,
            _ => 100_u64,
        };
        let bump = ((mul * ml) / 250).saturating_mul(1000) as u32;
        let npc = self.npc_mut(id);
        if let Some(state) = &mut npc.features.combat {
            if let Some(gunner) = &mut state.gunner {
                gunner.aimed = gunner.aimed.saturating_sub(bump);
                if *gunner == Gunner::default() {
                    state.gunner = None;
                }
            }
            if *state == Combat::default() {
                npc.features.combat = None;
            }
        }
    }

    /// All friend positions for friendly-fire cone checks: faction guards,
    /// the player (twice for allies when seen), and friendly monsters within 100.
    pub(super) fn gun_friends_of(&self, id: u32) -> Vec<Point> {
        let mut friends: Vec<Point> = self.friends_of(id).into_iter().map(|(_, p)| p).collect();
        let npc = self.npc(id).expect("registered NPC");
        let ally = self.is_resident_ally_of(npc);
        if ally && self.hp > 0 && self.resident_sees(id, self.player) {
            friends.push(self.player);
            friends.push(self.player);
        }
        let at = npc.position;
        if ally {
            for m in &self.zombies {
                if m.attitude(self.player) == crate::MonsterAttitude::Friend
                    && self.distance_to(at, m.position) <= super::AWARENESS
                {
                    friends.push(m.position);
                }
            }
        }
        friends
    }

    /// Whether a resident with fewer than `MOVES_PER_TURN` moves can still run
    /// a combat gun action.
    pub(in crate::world::community) fn resident_holds_gun(&self, id: u32) -> bool {
        self.npc(id)
            .and_then(|n| n.gear.as_ref()?.weapon)
            .is_some_and(|wid| self.cargo_gun(wid).is_some())
    }

    pub(in crate::world::community) fn gun_ready(&self, id: u32) -> bool {
        if !self.resident_guns() {
            return false;
        }
        let Some(npc) = self.npc(id) else {
            return false;
        };
        if !npc.alive() || npc.moves == 0 || npc.moves >= MOVES_PER_TURN {
            return false;
        }
        let Some(wid) = npc.gear.as_ref().and_then(|g| g.weapon) else {
            return false;
        };
        if self.cargo_gun(wid).is_none() {
            return false;
        }
        let danger = npc.features.combat.as_ref().is_some_and(|c| c.danger != 0);
        danger || !self.resident_fully_aimed(id, wid) || self.resident_has_reload_work(id)
    }

    pub(super) fn resident_fully_aimed(&self, id: u32, wid: u64) -> bool {
        let Some((shooter, shot, ammo, volume_ml, iron, gun)) = self.cargo_arm(id, wid, None)
        else {
            return true;
        };
        let ammo_disp = self
            .map
            .catalog()
            .ammo_stats(ammo)
            .map_or(0, |a| a.gun_dispersion_raw());
        let arm = Arm {
            gun: &gun,
            shot: &shot,
            ammo_dispersion: ammo_disp,
            volume_ml,
            iron,
        };
        shooter.aim_per_move(&arm, self.resident_recoil(id)) <= 0.0
    }

    pub(super) fn resident_has_reload_work(&self, id: u32) -> bool {
        let Some(npc) = self.npc(id) else {
            return false;
        };
        let Some(gear) = npc.gear.as_ref() else {
            return false;
        };
        let shooter = self.shooter(id);
        if let Some(wid) = gear.weapon {
            if let Some((held, gun)) = self.cargo_gun(wid) {
                let want_loose = held.integral;
                let supplies = self.cargo_supplies(
                    wid,
                    &gear.carried,
                    shooter.effective_strength(),
                    shooter.weapon,
                    want_loose,
                );
                let need = Need {
                    rounds: held.rounds,
                    capacity: held.capacity,
                    required: gun.ammo_to_fire,
                    integral: held.integral,
                };
                if select(need, false, &supplies).is_some() {
                    return true;
                }
            }
        }
        gear.carried.iter().any(|&mid| {
            let Some(batch) = self.cargo_item(mid) else {
                return false;
            };
            let Some(mag) = self.map.catalog().magazine_stats(batch.kind) else {
                return false;
            };
            let cur = self.cargo_magazine_load(mid).map_or(0, |(_, r)| r);
            let supplies = self.cargo_magazine_supplies(mid, &gear.carried, shooter.marksmanship);
            let need = Need {
                rounds: cur,
                capacity: mag.capacity,
                required: mag.capacity,
                integral: true,
            };
            select(need, false, &supplies).is_some()
        })
    }

    /// Whether a resident's gun needs `busy` to stay true even with no foe.
    pub(super) fn resident_gun_busy(&self, npc: &Npc) -> bool {
        if !self.resident_guns() {
            return false;
        }
        let Some(wid) = npc.gear.as_ref().and_then(|g| g.weapon) else {
            return false;
        };
        if self.cargo_gun(wid).is_none() {
            return false;
        }
        !self.resident_fully_aimed(npc.id, wid) || self.resident_has_reload_work(npc.id)
    }

    /// Perform one gun action (shoot, avoid friendly fire, reload, or aim)
    /// inside `combat_action`. Returns `None` to fall through to melee/walk.
    pub(super) fn gun_round(
        &mut self,
        id: u32,
        foe: Target,
        danger: f32,
        reach_ready: bool,
    ) -> Option<Step> {
        if !self.resident_guns() {
            return None;
        }
        let npc = self.npc(id)?;
        let at = npc.position;
        let to = self.target_square(foe)?;
        let dist = self.distance_to(at, to);
        let wid = npc.gear.as_ref().and_then(|g| g.weapon)?;
        let (held, gun) = self.cargo_gun(wid)?;
        let gun = gun.into_owned();
        let ally = self.is_resident_ally_of(npc);
        let rules = npc.rules().into_owned();
        let engagement = if ally {
            rules.engagement
        } else {
            Engagement::All
        };
        let fighter = self.fighter(id);
        let old_danger = npc
            .features
            .combat
            .as_ref()
            .map_or(0.0, |c| (f64::from(c.danger) / 1000.0) as f32);
        let emergency = super::threat::emergency(old_danger, fighter.bravery, self.health_of(id).0);
        let can_use_gun = (!ally || rules.allows(super::super::AllyRule::UseGuns))
            && (danger >= 3.0 || emergency);
        let use_silent = ally && rules.allows(super::super::AllyRule::UseSilent);
        let ammo_item = held.ammo.or_else(|| self.default_ammo_for(&gun));
        let ammo_stats = ammo_item.and_then(|a| self.map.catalog().ammo_stats(a));
        let silent_ok = !use_silent || gun.volume(ammo_stats) < 50;
        let loaded_rounds = self.cargo_gun_rounds(wid, &[], false);
        let has_loaded = loaded_rounds >= gun.ammo_to_fire;
        let shooter = self.shooter_for(id, &gun);
        let gun_in_play = can_use_gun && dist > 0 && silent_ok && has_loaded;
        if reach_ready {
            return None;
        }
        let line = self.clear_reach(at, to, false);
        let sees = self.resident_sees(id, to);
        let factor = confidence(rules.aim, ally, emergency);
        let table = self.map.catalog().even_good();
        let cur_recoil = self.resident_recoil(id);
        if gun_in_play && sees && line {
            if let Some((ammo, shot, ammo_disp, volume_ml)) =
                self.cargo_gun_shot(wid, held.ammo, &gun, &shooter)
            {
                let arm = Arm {
                    gun: &gun,
                    shot: &shot,
                    ammo_dispersion: ammo_disp,
                    volume_ml,
                    iron: true,
                };
                if shot.range >= dist {
                    // BN chooses the mode in wield_better_weapon using sight
                    // recoil, then fires only when current recoil meets that
                    // chosen mode's confident range (never downgrading mid-aim).
                    let sight = shooter.sight(&arm);
                    let chosen = best_mode(&gun.modes, loaded_rounds / gun.ammo_to_fire, |qty| {
                        shooter.confident(&arm, table, sight, qty, factor) >= dist
                    })
                    .filter(|&(_, qty)| {
                        shooter.confident(&arm, table, cur_recoil, qty, factor) >= dist
                    });
                    if let Some((mode_name, burst_qty)) = chosen {
                        let friends = self.gun_friends_of(id);
                        if !endangers(at, to, &friends, |a, b| self.distance_to(a, b)) {
                            return Some(self.resident_shoot(
                                id, wid, foe, to, mode_name, burst_qty, ammo, &gun, &shot,
                                &shooter, ammo_disp, volume_ml, &friends,
                            ));
                        }
                        if engagement != Engagement::NoMove {
                            let moves = self.npc(id)?.moves;
                            if moves < MOVES_PER_TURN {
                                return Some(Step::Idle);
                            }
                            if let Some(step) =
                                sidesteps(at, to, &friends, |a, b| self.distance_to(a, b))
                                    .into_iter()
                                    .find(|&p| {
                                        self.can_enter(p)
                                            && p != self.player
                                            && self.npc_at(p).is_none()
                                            && !self.zombies.iter().any(|z| z.position == p)
                                            && !self.vehicle_wall(at, p)
                                    })
                            {
                                self.step_npc(id, at, step);
                                return Some(Step::Acted);
                            }
                        }
                    }
                }
            }
        }
        // Step 7: reload if loaded rounds < ammo_to_fire and usable ammo exists.
        if held.rounds < gun.ammo_to_fire && self.try_reload_resident_gun(id, wid, danger > 0.0) {
            return Some(Step::Acted);
        }
        // Step 8: adjacent melee fallback.
        if dist == 1 {
            return None;
        }
        // Step 9: aim even without clear line or range (BN parity).
        if gun_in_play && sees {
            if let Some((_, shot, ammo_disp, volume_ml)) =
                self.cargo_gun_shot(wid, held.ammo, &gun, &shooter)
            {
                let arm = Arm {
                    gun: &gun,
                    shot: &shot,
                    ammo_dispersion: ammo_disp,
                    volume_ml,
                    iron: true,
                };
                let sight = shooter.sight(&arm);
                let min_burst = smallest_burst(&gun.modes);
                if shooter.aim_per_move(&arm, cur_recoil) > 0.0
                    && shooter.confident(&arm, table, sight, min_burst, factor) >= dist
                {
                    let moves = self.npc(id)?.moves;
                    let (used, next_recoil) = shooter.aim(&arm, cur_recoil, moves);
                    if used > 0 {
                        self.npc_mut(id).moves -= used;
                        self.set_resident_recoil(id, next_recoil);
                        return Some(Step::Acted);
                    }
                }
            }
        }
        None
    }

    fn cargo_gun_shot(
        &self,
        wid: u64,
        ammo: Option<Item>,
        gun: &GunStats,
        shooter: &Shooter,
    ) -> Option<(Item, ShotStats, i32, u64)> {
        let ammo = ammo.or_else(|| self.default_ammo_for(gun))?;
        let shot = self
            .map
            .catalog()
            .configured_shot(gun, ammo, shooter.effective_strength())?;
        let ammo_disp = self
            .map
            .catalog()
            .ammo_stats(ammo)
            .map_or(0, |a| a.gun_dispersion_raw());
        let volume_ml = self.cargo_dimensions(wid).map_or(0, |(_, v)| v);
        Some((ammo, shot, ammo_disp, volume_ml))
    }

    #[allow(clippy::too_many_arguments)]
    fn resident_shoot(
        &mut self,
        id: u32,
        wid: u64,
        foe: Target,
        aim: Point,
        mode: &str,
        burst_qty: u16,
        ammo: Item,
        gun: &GunStats,
        shot: &ShotStats,
        shooter: &Shooter,
        ammo_disp: i32,
        volume_ml: u64,
        friends: &[Point],
    ) -> Step {
        let arm = Arm {
            gun,
            shot,
            ammo_dispersion: ammo_disp,
            volume_ml,
            iron: true,
        };
        let moves = self.npc(id).expect("shooter").moves;
        let cur_recoil = self.resident_recoil(id);
        let (aim_used, aimed_recoil) = shooter.aim(&arm, cur_recoil, moves);
        self.npc_mut(id).moves -= aim_used;
        let weather = self.weather().map_or(0.0, |w| f64::from(w.ranged_penalty));
        let dispersion = shooter.dispersion(&arm, aimed_recoil, burst_qty, weather);
        let mut cost = shooter.attack_cost(gun);
        if self.gun_condition(wid).is_some_and(|c| c.spent) {
            cost = cost.saturating_add(50);
        }
        let now = self.elapsed_moves;
        let percent = self.health_of(id).0;
        let by = Marksman::resident(
            u16::from(shooter.dexterity) + u16::from(shooter.perception),
            shooter.weapon,
            percent,
        );
        let mut event = crate::GunEvent {
            weapon: wid,
            ..Default::default()
        };
        let origin = self.npc(id).expect("shooter").position;
        let mut fired = 0_u16;
        let mut last_ammo = ammo;
        for _ in 0..burst_qty {
            let Some(npc) = self.npc(id) else {
                break;
            };
            if !npc.alive()
                || npc.zone != self.active_zone()
                || npc.gear.as_ref().and_then(|g| g.weapon) != Some(wid)
            {
                break;
            }
            let mut rolls = self.combat_state().rolls;
            let ok = self.check_cargo_gun(wid, last_ammo, &mut rolls, &mut event);
            self.combat_state().rolls = rolls;
            if !ok {
                break;
            }
            let Some(spent) = self.spend_cargo_round(wid) else {
                break;
            };
            last_ammo = spent;
            event.fired += 1;
            fired += 1;
            let req = ResidentShot {
                id,
                foe,
                aim,
                mode,
                weapon: self.cargo_item(wid).expect("held gun").kind,
                ammo: spent,
                stats: shot,
                dispersion,
                by,
                friends,
            };
            self.fire_resident(&req, now);
            if self.hp == 0 && foe == Target::Player {
                break;
            }
        }
        if fired > 0 {
            let ammo_stats = self.map.catalog().ammo_stats(last_ammo);
            self.noise(origin, gun.volume(ammo_stats), now);
        }
        if self.npc(id).is_some_and(Npc::alive) {
            let remaining = self.cargo_gun(wid).map_or(0, |(h, _)| h.rounds);
            let next_recoil = if gun.reload_and_shoot {
                UNAIMED
            } else if remaining == 0 {
                aimed_recoil
            } else {
                (aimed_recoil + f64::from(shot.recoil)).min(UNAIMED)
            };
            self.set_resident_recoil(id, next_recoil);
            self.spend_moves(id, cost);
            if let Some(state) = &mut self.npc_mut(id).features.combat {
                state.weighed = None;
            }
        }
        if self.hp == 0 {
            Step::Murder
        } else {
            Step::Acted
        }
    }

    fn try_reload_resident_gun(&mut self, id: u32, wid: u64, danger: bool) -> bool {
        let Some((held, gun)) = self.cargo_gun(wid) else {
            return false;
        };
        if held.rounds >= held.capacity && held.rounds >= gun.ammo_to_fire {
            return false;
        }
        let gun = gun.into_owned();
        let shooter = self.shooter_for(id, &gun);
        let carried = self
            .npc(id)
            .and_then(|n| n.gear.as_ref())
            .map_or(&[][..], |g| g.carried.as_slice());
        let want_loose = danger || held.integral;
        let supplies = self.cargo_supplies(
            wid,
            carried,
            shooter.effective_strength(),
            shooter.weapon,
            want_loose,
        );
        let need = Need {
            rounds: held.rounds,
            capacity: held.capacity,
            required: gun.ammo_to_fire,
            integral: held.integral,
        };
        let Some((supply_id, qty)) = select(need, danger, &supplies) else {
            return false;
        };
        let base_cost = supplies
            .iter()
            .find(|s| s.id == supply_id)
            .map_or(25, |s| s.cost);
        let loaded = self.load_cargo_gun(wid, supply_id, qty);
        // Compute put-away cost after ejecting the old magazine back into
        // `items.cargo`, where `cargo_dimensions` can read its volume.
        let put_away = loaded
            .came_out
            .map_or(0, |old_mag| self.cargo_put_away_cost(old_mag));
        let npc = self.npc_mut(id);
        let state = npc.features.combat.get_or_insert_with(Default::default);
        let gunner = state.gunner.get_or_insert_with(Default::default);
        if let Some(gear) = &mut npc.gear {
            if loaded.used_up {
                gunner.put_in(gear, supply_id);
            }
            if let Some(old_mag) = loaded.came_out {
                gunner.take_out(gear, old_mag);
            }
        }
        gunner.aimed = 0;
        if *gunner == Gunner::default() {
            state.gunner = None;
        }
        state.weighed = None;
        self.spend_moves(id, base_cost.saturating_add(put_away));
        let npc = self.npc_mut(id);
        if npc
            .features
            .combat
            .as_ref()
            .is_some_and(|s| *s == Combat::default())
        {
            npc.features.combat = None;
        }
        true
    }

    /// Out-of-combat maintenance called from `advance_npc_turn` when all
    /// rows returned `None`: reload one gun or magazine, then aim with the
    /// remaining moves.
    pub(in crate::world::community) fn idle_gun_work(&mut self, id: u32) {
        if !self.resident_guns() {
            return;
        }
        let Some(npc) = self.npc(id) else {
            return;
        };
        let Some(wid) = npc.gear.as_ref().and_then(|g| g.weapon) else {
            return;
        };
        if self.cargo_gun(wid).is_none() {
            return;
        }
        let mut reloaded = self.try_reload_resident_gun(id, wid, false);
        if !reloaded {
            let needs_mag = self.npc(id).and_then(|n| n.gear.as_ref()).is_some_and(|g| {
                g.carried.iter().any(|&mid| {
                    let Some(batch) = self.cargo_item(mid) else {
                        return false;
                    };
                    let Some(mag) = self.map.catalog().magazine_stats(batch.kind) else {
                        return false;
                    };
                    let cur = self.cargo_magazine_load(mid).map_or(0, |(_, r)| r);
                    cur < mag.capacity
                })
            });
            if needs_mag {
                let carried: Vec<u64> = self
                    .npc(id)
                    .and_then(|n| n.gear.as_ref())
                    .map_or_else(Vec::new, |g| g.carried.clone());
                let gun_skill = self.shooter(id).marksmanship;
                for mid in carried {
                    let Some(batch) = self.cargo_item(mid) else {
                        continue;
                    };
                    let Some(mag) = self.map.catalog().magazine_stats(batch.kind) else {
                        continue;
                    };
                    let cur = self.cargo_magazine_load(mid).map_or(0, |(_, r)| r);
                    if cur >= mag.capacity {
                        continue;
                    }
                    let others = self
                        .npc(id)
                        .and_then(|n| n.gear.as_ref())
                        .map_or(&[][..], |g| g.carried.as_slice());
                    let supplies = self.cargo_magazine_supplies(mid, others, gun_skill);
                    let need = Need {
                        rounds: cur,
                        capacity: mag.capacity,
                        required: mag.capacity,
                        integral: true,
                    };
                    if let Some((supply_id, qty)) = select(need, false, &supplies) {
                        let cost = supplies
                            .iter()
                            .find(|s| s.id == supply_id)
                            .map_or(25, |s| s.cost);
                        let loaded = self.fill_cargo_magazine(mid, supply_id, qty);
                        if loaded.used_up {
                            let npc = self.npc_mut(id);
                            if let Some(gear) = &mut npc.gear {
                                let state =
                                    npc.features.combat.get_or_insert_with(Default::default);
                                let gunner = state.gunner.get_or_insert_with(Default::default);
                                gunner.put_in(gear, supply_id);
                            }
                        }
                        self.spend_moves(id, cost);
                        let npc = self.npc_mut(id);
                        if npc
                            .features
                            .combat
                            .as_ref()
                            .is_some_and(|s| *s == Combat::default())
                        {
                            npc.features.combat = None;
                        }
                        reloaded = true;
                        break;
                    }
                }
            }
        }
        if reloaded {
            return;
        }
        let moves = self.npc(id).map_or(0, |n| n.moves);
        if moves == 0 {
            return;
        }
        let recoil = self.resident_recoil(id);
        if recoil == 0.0 {
            return;
        }
        if let Some((held, gun)) = self.cargo_gun(wid) {
            let perception = self
                .npc(id)
                .zip(self.community.as_ref())
                .and_then(|(npc, c)| {
                    let seed = c.teacher_seed.unwrap_or(0);
                    let k = c
                        .data
                        .templates()
                        .get(&npc.template)
                        .and_then(|t| c.data.classes().get(&t.class))?;
                    Some(k.instructor.stats(seed, id).1)
                })
                .unwrap_or(8);
            if recoil <= best_sight(perception, &gun) {
                return;
            }
            let gun = gun.into_owned();
            let shooter = self.shooter_for(id, &gun);
            if let Some((_, shot, ammo_disp, volume_ml)) =
                self.cargo_gun_shot(wid, held.ammo, &gun, &shooter)
            {
                let arm = Arm {
                    gun: &gun,
                    shot: &shot,
                    ammo_dispersion: ammo_disp,
                    volume_ml,
                    iron: true,
                };
                let (used, next) = shooter.aim(&arm, recoil, moves);
                if used > 0 {
                    self.set_resident_recoil(id, next);
                }
            }
        }
    }

    /// Hostile resident aiming at the player with a loaded usable gun in
    /// sight and within confident range, for the map warning.
    pub fn resident_aiming_at_survivor(&self) -> Option<&Npc> {
        if !self.resident_guns() {
            return None;
        }
        let zone = self.active_zone();
        self.npcs().find(|npc| {
            if !npc.alive()
                || !npc.hostile
                || npc.zone != zone
                || !self.can_see(npc.position)
                || !self.resident_sees(npc.id, self.player)
            {
                return false;
            }
            let aimed = npc
                .features
                .combat
                .as_ref()
                .and_then(|c| c.gunner.as_ref())
                .is_some_and(|g| g.aimed > 0);
            if !aimed {
                return false;
            }
            let Some(wid) = npc.gear.as_ref().and_then(|g| g.weapon) else {
                return false;
            };
            let Some((held, gun)) = self.cargo_gun(wid) else {
                return false;
            };
            if held.rounds < gun.ammo_to_fire {
                return false;
            }
            let shooter = self.shooter_for(npc.id, &gun);
            let Some((_, shot, ammo_disp, volume_ml)) =
                self.cargo_gun_shot(wid, held.ammo, &gun, &shooter)
            else {
                return false;
            };
            let arm = Arm {
                gun: &gun,
                shot: &shot,
                ammo_dispersion: ammo_disp,
                volume_ml,
                iron: true,
            };
            let sight = shooter.sight(&arm);
            let min_burst = smallest_burst(&gun.modes);
            let dist = self.distance_to(npc.position, self.player);
            shooter.confident(&arm, self.map.catalog().even_good(), sight, min_burst, 1.0) >= dist
        })
    }

    /// Whether a hostile resident is actively aiming at the player (talk view).
    pub fn resident_aiming_at_player(&self, id: u32) -> bool {
        if !self.resident_guns() {
            return false;
        }
        let Some(npc) = self.npc(id) else {
            return false;
        };
        npc.alive()
            && npc.hostile
            && self.resident_sees(id, self.player)
            && npc
                .features
                .combat
                .as_ref()
                .and_then(|c| c.gunner.as_ref())
                .is_some_and(|g| g.aimed > 0)
    }

    /// `(loaded, capacity)` for the talk screen if a resident holds a usable gun.
    pub fn resident_loaded_rounds(&self, id: u32) -> Option<(u16, u16)> {
        if !self.resident_guns() {
            return None;
        }
        let wid = self.npc(id)?.gear.as_ref()?.weapon?;
        let (held, _) = self.cargo_gun(wid)?;
        Some((held.rounds, held.capacity))
    }

    /// Whether a resident holds a usable gun with nothing loaded and nothing
    /// in their pack to reload it with.
    pub fn resident_out_of_ammo(&self, id: u32) -> bool {
        if !self.resident_guns() {
            return false;
        }
        let Some(npc) = self.npc(id) else {
            return false;
        };
        let Some(gear) = npc.gear.as_ref() else {
            return false;
        };
        let Some(wid) = gear.weapon else {
            return false;
        };
        let Some((held, gun)) = self.cargo_gun(wid) else {
            return false;
        };
        if held.rounds >= gun.ammo_to_fire {
            return false;
        }
        let shooter = self.shooter_for(id, &gun);
        let supplies = self.cargo_supplies(
            wid,
            &gear.carried,
            shooter.effective_strength(),
            shooter.weapon,
            true,
        );
        let need = Need {
            rounds: held.rounds,
            capacity: held.capacity,
            required: gun.ammo_to_fire,
            integral: held.integral,
        };
        select(need, true, &supplies).is_none()
    }
}

/// Pure helper used by `combat.rs` to compute a gun's `wielded_value` and
/// ranged candidate score.
pub(super) fn gun_mode_score(
    world: &World<'_>,
    id: u32,
    wid: u64,
    dist: u16,
    held_weapon: bool,
    factor: f64,
) -> Option<(u16, f64)> {
    let (held, gun) = world.cargo_gun(wid)?;
    let shooter = world.shooter_for(id, &gun);
    let carried = world
        .npc(id)
        .and_then(|n| n.gear.as_ref())
        .map_or(&[][..], |g| g.carried.as_slice());
    let loaded = world.cargo_gun_rounds(wid, &[], false);
    let shots = if held_weapon && loaded >= gun.ammo_to_fire {
        loaded
    } else if held_weapon {
        world.cargo_gun_rounds(wid, carried, true)
    } else {
        loaded
    };
    if shots < gun.ammo_to_fire {
        return None;
    }
    let ammo = held.ammo.or_else(|| world.default_ammo_for(&gun))?;
    let shot = world
        .map
        .catalog()
        .configured_shot(&gun, ammo, shooter.effective_strength())?;
    let ammo_disp = world
        .map
        .catalog()
        .ammo_stats(ammo)
        .map_or(0, |a| a.gun_dispersion_raw());
    let volume_ml = world.cargo_dimensions(wid).map_or(0, |(_, v)| v);
    let arm = Arm {
        gun: &gun,
        shot: &shot,
        ammo_dispersion: ammo_disp,
        volume_ml,
        iron: true,
    };
    let sight = shooter.sight(&arm);
    let table = world.map.catalog().even_good();
    let min_burst = smallest_burst(&gun.modes);
    if dist > shooter.confident(&arm, table, sight, min_burst, factor) {
        return None;
    }
    let (_, burst) = best_mode(&gun.modes, shots / gun.ammo_to_fire, |qty| {
        dist == 0 || shooter.confident(&arm, table, sight, qty, factor) >= dist
    })?;
    let ammo_damage: f64 = world
        .map
        .catalog()
        .ammo_stats(ammo)
        .map_or(0.0, |a| a.total_base_damage());
    let value = shooter.ranged_value(&arm, burst, held.capacity, held.rounds > 0, ammo_damage);
    Some((shot.range, value))
}

/// Gun component of `wielded_value` (`npc_ai::gun_value`).
pub(super) fn threat_gun_value(world: &World<'_>, id: u32, wid: u64) -> Option<f64> {
    let (held, gun) = world.cargo_gun(wid)?;
    let carried = world
        .npc(id)
        .and_then(|n| n.gear.as_ref())
        .map_or(&[][..], |g| g.carried.as_slice());
    if world.cargo_gun_rounds(wid, carried, true) == 0 {
        return None;
    }
    let ammo = world.default_ammo_for(&gun).or(held.ammo)?;
    let shooter = world.shooter_for(id, &gun);
    let shot = world
        .map
        .catalog()
        .configured_shot(&gun, ammo, shooter.effective_strength())?;
    let ammo_disp = world
        .map
        .catalog()
        .ammo_stats(ammo)
        .map_or(0, |a| a.gun_dispersion_raw());
    let ammo_damage = world
        .map
        .catalog()
        .ammo_stats(ammo)
        .map_or(0.0, |a| a.total_base_damage());
    let volume_ml = world.cargo_dimensions(wid).map_or(0, |(_, v)| v);
    let arm = Arm {
        gun: &gun,
        shot: &shot,
        ammo_dispersion: ammo_disp,
        volume_ml,
        iron: true,
    };
    let max_burst = gun.modes.values().copied().max().unwrap_or(1).max(1);
    Some(shooter.gun_value(&arm, max_burst, held.capacity, ammo_damage))
}

/// Maximum confident range of a resident's held gun, or `None` if not a gun.
pub(super) fn gun_max_range(world: &World<'_>, id: u32, wid: u64, factor: f64) -> Option<u16> {
    let (held, gun) = world.cargo_gun(wid)?;
    let shooter = world.shooter_for(id, &gun);
    let (_, shot, ammo_disp, volume_ml) = world.cargo_gun_shot(wid, held.ammo, &gun, &shooter)?;
    let arm = Arm {
        gun: &gun,
        shot: &shot,
        ammo_dispersion: ammo_disp,
        volume_ml,
        iron: true,
    };
    let sight = shooter.sight(&arm);
    let min_burst = smallest_burst(&gun.modes);
    Some(shooter.confident(
        &arm,
        world.map.catalog().even_good(),
        sight,
        min_burst,
        factor,
    ))
}

#[cfg(test)]
#[path = "shooting/tests.rs"]
mod acceptance;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, Distance};
    use serde_json::json;

    pub(super) fn gun_catalog() -> Catalog {
        let data = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"skill","id":"pistol","name":"handguns","description":"pistol",
             "time_to_attack":{"min_time":10,"base_time":80,"time_reduction_per_level":7}},
            {"type":"skill","id":"rifle","name":"rifles","description":"rifle",
             "time_to_attack":{"min_time":15,"base_time":75,"time_reduction_per_level":6}},
            {"type":"skill","id":"shotgun","name":"shotguns","description":"shotgun",
             "time_to_attack":{"min_time":15,"base_time":75,"time_reduction_per_level":6}},
            {"type":"AMMO","id":"9mm","name":"9mm","symbol":"=","ammo_type":"9mm",
             "range":14,"damage":{"damage_type":"bullet","amount":31},"dispersion":60,"recoil":500,"count":50},
            {"type":"AMMO","id":"223","name":"223","symbol":"=","ammo_type":"223",
             "range":36,"damage":{"damage_type":"bullet","amount":42},"dispersion":30,"recoil":1500,"count":30},
            {"type":"AMMO","id":"shot_00","name":"00 shot","symbol":"=","ammo_type":"shot",
             "range":12,"damage":{"damage_type":"bullet","amount":50},"dispersion":20,"recoil":1000,
             "shot":{"damage":{"damage_type":"bullet","amount":10},"count":5,"half_angle":3},"count":25},
            {"type":"AMMO","id":"shot_bean","name":"beanbag","symbol":"=","ammo_type":"shot",
             "range":12,"damage":{"damage_type":"bash","amount":8},"dispersion":20,"recoil":300,
             "effects":["BEANBAG"],"count":25},
            {"type":"MAGAZINE","id":"glockmag","name":"glockmag","symbol":"#","ammo_type":"9mm",
             "capacity":15,"volume":"250 ml","weight":"100 g","reload_time":100},
            {"type":"MAGAZINE","id":"stanag30","name":"stanag30","symbol":"#","ammo_type":"223",
             "capacity":30,"volume":"500 ml","weight":"150 g","reload_time":100},
            {"type":"GUN","id":"glock_19","name":"glock","symbol":"(","skill":"pistol","ammo":["9mm"],
             "ranged_damage":{"damage_type":"bullet","amount":-1},"dispersion":480,"sight_dispersion":30,
             "handling":15,"reload":100,"magazine_well":"250 ml","volume":"500 ml","weight":"600 g",
             "flags":["NEVER_JAMS"],"magazines":[["9mm",["glockmag"]]]},
            {"type":"GUN","id":"m16a4","name":"m16a4","symbol":"(","skill":"rifle","ammo":["223"],
             "dispersion":150,"sight_dispersion":30,"handling":20,"reload":100,"magazine_well":"500 ml",
             "volume":"1750 ml","weight":"3000 g","modes":[["DEFAULT","semi",1],["BURST","burst",3]],
             "flags":["NEVER_JAMS"],"magazines":[["223",["stanag30"]]]},
            {"type":"GUN","id":"remington_870","name":"remington","symbol":"(","skill":"shotgun","ammo":["shot"],
             "clip_size":5,"dispersion":305,"sight_dispersion":30,"handling":30,"reload":100,
             "volume":"2500 ml","weight":"3000 g","flags":["NEVER_JAMS"]},
            {"type":"MONSTER","id":"log","name":"log","hp":200,"speed":100,"attack_cost":100,
             "aggression":100,"vision_night":9,"diff":0,"flags":["SEES","IMMOBILE"]},
            {"type":"MONSTER","id":"ogre","name":"ogre","hp":200,"speed":100,"attack_cost":100,
             "aggression":100,"vision_night":9,"diff":300,"flags":["SEES","IMMOBILE"]}
        ]);
        Catalog::from_json(&data.to_string()).unwrap()
    }

    fn shooter(skill: u8) -> Shooter {
        Shooter {
            strength: 8,
            dexterity: 8,
            perception: 8,
            weapon: skill,
            marksmanship: skill,
        }
    }

    fn arm<'a>(cat: &'a Catalog, gun_id: &str, ammo_id: &str, ml: u64) -> (Arm<'a>, ShotStats) {
        let g = cat.item_kind(gun_id).unwrap();
        let a = cat.item_kind(ammo_id).unwrap();
        let gun = cat.gun_stats(g).unwrap();
        let shot = cat.configured_shot(gun, a, 8).unwrap();
        let ammo_disp = cat.ammo_stats(a).unwrap().gun_dispersion_raw();
        let _ = shot;
        let shot = cat.configured_shot(gun, a, 8).unwrap();
        (
            Arm {
                gun,
                shot: Box::leak(Box::new(shot.clone())),
                ammo_dispersion: ammo_disp,
                volume_ml: ml,
                iron: true,
            },
            shot,
        )
    }

    /// Checks `aim_per_move` and `aim` against the BN formula table for
    /// glock_19 and m16a4 across skill 0/4/8 and recoil 3000..44.
    #[test]
    fn aim_per_move_and_aim_match_bn_numbers() {
        let cat = gun_catalog();
        let (glock, _) = arm(&cat, "glock_19", "9mm", 500);
        let (m16, _) = arm(&cat, "m16a4", "223", 1750);
        let check = |actual: f64, want: f64, label: &str| {
            assert!(
                (actual - want).abs() < 0.002,
                "{label}: got {actual}, want {want}"
            );
        };
        for (skill, r3000, r1500, r800) in [
            (0, 98.8, 49.4, 11.8825),
            (4, 148.2, 74.1, 17.8237),
            (8, 1185.6, 98.8, 23.765),
        ] {
            let s = shooter(skill);
            check(s.aim_per_move(&glock, 3000.0), r3000, "glock 3000");
            check(s.aim_per_move(&glock, 1500.0), r1500, "glock 1500");
            check(s.aim_per_move(&glock, 800.0), r800, "glock 800");
            check(s.aim_per_move(&glock, 100.0), 5.0, "glock 100");
            check(s.aim_per_move(&glock, 46.0), 2.0, "glock 46");
            check(s.aim_per_move(&glock, 44.0), 0.0, "glock 44");
        }
        check(shooter(0).aim_per_move(&m16, 3000.0), 85.8, "m16 0");
        check(shooter(4).aim_per_move(&m16, 3000.0), 105.105, "m16 4");
        check(shooter(8).aim_per_move(&m16, 3000.0), 746.46, "m16 8");
        assert_eq!(shooter(0).aim(&glock, 3000.0, 1000), (178, 44.0));
        assert_eq!(shooter(4).aim(&glock, 3000.0, 1000), (146, 44.0));
        assert_eq!(shooter(8).aim(&glock, 3000.0, 1000), (95, 44.0));
        let (used, recoil) = shooter(4).aim(&glock, 3000.0, 100);
        assert_eq!(used, 100);
        check(recoil, 269.089, "glock 100 moves skill 4");
    }

    /// Checks `from_skill` at the branch point 5 and across 0..=10.
    #[test]
    fn from_skill_matches_both_branches() {
        for (s, want) in [
            (0.0, 180.0),
            (2.0, 129.0),
            (4.0, 78.0),
            (5.0, 52.5),
            (8.0, 21.0),
            (10.0, 0.0),
        ] {
            assert!((Shooter::from_skill(s, 30.0) - want).abs() < 1e-9);
        }
    }

    /// Checks `confident` ranges across skills, recoil levels, burst penalty,
    /// confidence multipliers, and the amateur doubling threshold.
    #[test]
    fn confident_matches_bn_table_and_amateur_rule() {
        let cat = gun_catalog();
        let table = cat.even_good();
        let (glock, _) = arm(&cat, "glock_19", "9mm", 500);
        let (m16, _) = arm(&cat, "m16a4", "223", 1750);
        let (rem, _) = arm(&cat, "remington_870", "shot_00", 2500);
        for (skill, want) in [(0, 2), (2, 6), (4, 7), (6, 9), (8, 10)] {
            assert_eq!(shooter(skill).confident(&glock, table, 44.0, 1, 1.0), want);
        }
        for (skill, want) in [(0, 4), (2, 9), (4, 11), (8, 15)] {
            assert_eq!(shooter(skill).confident(&rem, table, 44.0, 1, 1.0), want);
        }
        let s4 = shooter(4);
        assert_eq!(s4.confident(&glock, table, 3000.0, 1, 1.0), 1);
        assert_eq!(s4.confident(&glock, table, 377.0, 1, 1.0), 3);
        assert_eq!(s4.confident(&glock, table, 200.0, 1, 1.0), 4);
        assert_eq!(s4.confident(&glock, table, 44.0, 1, 1.0), 7);
        assert_eq!(s4.confident(&m16, table, 44.0, 1, 1.0), 12);
        assert_eq!(s4.confident(&m16, table, 44.0, 3, 1.0), 4);
        for (f, want) in [(0.5, 3), (0.75, 5), (1.0, 7), (1.5, 10), (2.0, 14)] {
            assert_eq!(s4.confident(&glock, table, 44.0, 1, f), want);
        }
        let non_amateur = Shooter {
            weapon: 1,
            marksmanship: 4,
            ..shooter(0)
        };
        let amateur = Shooter {
            weapon: 1,
            marksmanship: 3,
            ..shooter(0)
        };
        assert!(
            non_amateur.confident(&glock, table, 44.0, 1, 1.0)
                > amateur.confident(&glock, table, 44.0, 1, 1.0)
        );
    }

    /// Checks attack cost, reload cost, and friendly-fire cone including the
    /// 360-degree angle wrap.
    #[test]
    fn attack_cost_reload_cost_and_endangers() {
        let cat = gun_catalog();
        let glock = cat.gun_stats(cat.item_kind("glock_19").unwrap()).unwrap();
        let m16 = cat.gun_stats(cat.item_kind("m16a4").unwrap()).unwrap();
        let rem = cat
            .gun_stats(cat.item_kind("remington_870").unwrap())
            .unwrap();
        for (skill, p, r) in [(0, 80, 75), (2, 66, 63), (4, 52, 51), (8, 24, 27)] {
            assert_eq!(shooter(skill).attack_cost(glock), p);
            assert_eq!(shooter(skill).attack_cost(m16), r);
        }
        assert_eq!(glock.reload_cost_with_skill(8, 12, 0), 112);
        assert_eq!(glock.reload_cost_with_skill(8, 12, 2), 95);
        assert_eq!(glock.reload_cost_with_skill(8, 12, 4), 83);
        assert_eq!(rem.reload_cost_with_skill(8, 0, 0), 100);
        assert_eq!(rem.reload_cost_with_skill(8, 0, 4), 71);
        let d = |a: Point, b: Point| {
            let dx = a.x.abs_diff(b.x);
            let dy = a.y.abs_diff(b.y);
            match Distance::Circular {
                Distance::Circular => f64::from(dx).hypot(f64::from(dy)).round() as u16,
                Distance::Square => dx.max(dy),
            }
        };
        let p = |x, y| Point { x, y };
        assert!(endangers(p(4, 10), p(10, 10), &[p(7, 10)], d));
        assert!(endangers(p(4, 10), p(10, 10), &[p(6, 11)], d));
        assert!(!endangers(p(4, 10), p(10, 10), &[p(7, 12)], d));
        assert!(!endangers(p(4, 10), p(10, 10), &[p(5, 10)], d));
        assert!(endangers(p(4, 10), p(10, 10), &[p(13, 10)], d));
        assert!(!endangers(p(4, 10), p(5, 10), &[p(7, 10)], d));
        // Angle wrap across 180 degrees (west).
        assert!(endangers(p(10, 10), p(4, 11), &[p(4, 9)], d));
    }

    /// Checks `select` priority, danger magazine threshold, and `best_mode`.
    #[test]
    fn select_and_best_mode_follow_bn_rules() {
        let s = |id, rounds, magazine, cost| CargoSupply {
            id,
            rounds,
            magazine,
            cost,
        };
        let mags = [s(1, 1, true, 100), s(2, 7, true, 100), s(3, 15, true, 100)];
        let empty = Need {
            rounds: 0,
            capacity: 15,
            required: 1,
            integral: false,
        };
        assert_eq!(select(empty, true, &mags), Some((3, 15)));
        assert_eq!(select(empty, true, &[s(1, 1, true, 100)]), None);
        assert_eq!(select(empty, false, &[s(1, 1, true, 100)]), Some((1, 1)));
        let partial = Need {
            rounds: 3,
            capacity: 15,
            required: 1,
            integral: false,
        };
        assert_eq!(select(partial, false, &[s(1, 3, true, 100)]), None);
        let tube = Need {
            rounds: 0,
            capacity: 5,
            required: 1,
            integral: true,
        };
        assert_eq!(select(tube, true, &[s(9, 20, false, 70)]), Some((9, 1)));
        assert_eq!(select(tube, false, &[s(9, 20, false, 70)]), Some((9, 5)));
        let modes = BTreeMap::from([("DEFAULT".into(), 1), ("BURST".into(), 3)]);
        let cat = gun_catalog();
        let (m16, _) = arm(&cat, "m16a4", "223", 1750);
        let s4 = shooter(4);
        let table = cat.even_good();
        let pick = |shots, dist| {
            best_mode(&modes, shots, |qty| {
                s4.confident(&m16, table, 44.0, qty, 1.0) >= dist
            })
        };
        assert_eq!(pick(30, 4), Some(("BURST", 3)));
        assert_eq!(pick(30, 5), Some(("DEFAULT", 1)));
        assert_eq!(pick(2, 4), Some(("DEFAULT", 1)));
        assert_eq!(pick(30, 13), None);
    }

    /// Checks `ranged_value` and `gun_value` for glock_19 (skills 0/2/4/8) and
    /// m16a4 (skill 4 single and burst) against BN `ideal_ranged_dps`.
    #[test]
    fn ranged_value_and_gun_value_match_bn_numbers() {
        let cat = gun_catalog();
        let (glock, _) = arm(&cat, "glock_19", "9mm", 500);
        let (m16, _) = arm(&cat, "m16a4", "223", 1750);
        let close = |actual: f64, want: f64, label: &str| {
            assert!(
                (actual - want).abs() < 0.02,
                "{label}: got {actual}, want {want}"
            );
        };
        for (skill, loaded, threat) in [
            (0, 30.653, 18.656),
            (2, 36.527, 27.095),
            (4, 43.885, 34.179),
            (8, 101.667, 80.273),
        ] {
            let s = shooter(skill);
            close(
                s.ranged_value(&glock, 1, 15, true, 31.0),
                loaded,
                "glock loaded",
            );
            close(s.gun_value(&glock, 1, 15, 31.0), threat, "glock threat");
        }
        let s4 = shooter(4);
        close(
            s4.ranged_value(&m16, 1, 30, true, 42.0),
            50.909,
            "m16 single",
        );
        close(
            s4.ranged_value(&m16, 3, 30, true, 42.0),
            152.727,
            "m16 burst",
        );
    }
}
