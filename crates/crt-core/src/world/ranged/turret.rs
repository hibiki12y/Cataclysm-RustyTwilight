//! Firing vehicle turrets by the survivor, after BN `turret_data::fire`,
//! `vehicle::turrets_aim` and `avatar_action::fire_turret_manual`. From the
//! controls a targeting computer shoots; on the turret square the survivor
//! does, with empty hands.

use serde::{Deserialize, Serialize};

use super::{
    burst_penalty,
    flight::{Muzzle, Strikes, Volley},
    Dispersion, RangedPreview, Shot,
};
use crate::{
    vehicles::{TurretFault, TurretPost, TurretRef},
    world::{combat::Marksman, vehicles::TurretGun},
    Point, ShotStats, World,
};

/// BN `get_targeting_npc`: the computer at the controls.
const COMPUTER_STRENGTH: u8 = 20;
const COMPUTER_DEXTERITY: u8 = 10;
/// Only the grading of a hit reads it.
const COMPUTER_PERCEPTION: u8 = 15;
const COMPUTER_SKILL: u8 = 10;
const COMPUTER_GUN_SKILL: u8 = 5;
/// The laser designator draws one battery charge for each turret it guides.
const DESIGNATOR_J: u64 = 1000;

/// What one turret did.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TurretShot {
    pub vehicle: u32,
    pub part: usize,
    pub requested: u16,
    pub fired: u16,
    pub hits: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<crate::GunFailure>,
    /// Whether the laser designator had power, or `None` without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub designator: Option<bool>,
}

/// One trigger pull on one turret or on several.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TurretReport {
    /// One row for each turret that was in range, in part order.
    pub shots: Vec<TurretShot>,
}

/// One turret, ready to shoot at a square.
struct Aimed<'a> {
    gun: TurretGun<'a>,
    post: TurretPost,
    shot: Shot,
    requested: u16,
    designator: Option<bool>,
}

impl<'a> World<'a> {
    fn turret_muzzle(&self, at: TurretRef) -> Option<Muzzle> {
        Some(Muzzle {
            from: self.turret_square(at)?,
            own: Some(at.vehicle),
        })
    }

    /// The squares that a shot of this turret crosses toward `target`.
    pub fn turret_path(&self, at: TurretRef, target: Point) -> Vec<Point> {
        self.turret_muzzle(at)
            .map_or_else(Vec::new, |muzzle| self.muzzle_path(muzzle, target))
    }

    /// The targeting computer takes BN's `100 - 5 * INT` moves, and no time
    /// for a clever survivor.
    fn controls_cost(&self) -> u32 {
        let intelligence = self.training().map_or(8, |t| t.stats.intelligence);
        100_u32.saturating_sub(5 * u32::from(self.effective_intelligence(intelligence)))
    }

    /// The spread and speed of one turret at `target`. `power_left` is what
    /// the laser designator finds in the batteries.
    fn aim_turret(
        &self,
        at: TurretRef,
        target: Point,
        post: TurretPost,
        power_left: bool,
    ) -> Result<Aimed<'a>, TurretFault> {
        let gun = self.turret_gun(at)?;
        let survivor = self.spell_survivor().ok_or(TurretFault::Blocked)?;
        let computer = post == TurretPost::Controls;
        let strength = if computer {
            COMPUTER_STRENGTH
        } else {
            survivor.strength
        };
        let ammo = self.turret_round(at, &gun).unwrap_or(gun.kind);
        let mut stats: ShotStats = if gun.required() == 0 {
            gun.stats.powered_shot()
        } else {
            self.map
                .catalog()
                .configured_shot(&gun.stats, ammo, strength)
                .ok_or(TurretFault::NoAmmo)?
        };
        stats.range = self.turret_range(at, &gun);
        let requested = self.turret_shots(&gun);
        let required = u64::from(gun.required());
        // A gun that takes no rounds is not limited by them.
        let shots = self
            .turret_rounds(at, &gun)
            .checked_div(required)
            .map_or(requested, |loaded| {
                requested.min(u16::try_from(loaded).unwrap_or(u16::MAX))
            });
        let square = self.turret_square(at).ok_or(TurretFault::Unsupported)?;
        let skill = if computer {
            COMPUTER_SKILL
        } else {
            self.skill(&gun.stats.skill).min(10)
        };
        let designator = (computer && self.turret_designator(at)).then_some(power_left);
        let shooter = crate::Survivor {
            strength,
            dexterity: if computer {
                COMPUTER_DEXTERITY
            } else {
                survivor.dexterity
            },
            ..survivor
        };
        let penalty = if requested > 1 {
            burst_penalty(stats.recoil, shooter.strength, shooter.dexterity, skill)
        } else {
            0
        };
        let dispersion = if computer {
            // BN `get_weapon_dispersion` for the targeting NPC: its mean
            // skill of 7.5 leaves `dispersion_from_skill` of 7.5 + 5/8 of
            // the weapon's own, and the burst penalty is its only recoil.
            let weapon = f64::from(stats.dispersion);
            let mean = f64::from(COMPUTER_SKILL + COMPUTER_GUN_SKILL) / 2.0;
            Dispersion {
                weapon,
                linear: [
                    f64::from(20 - COMPUTER_DEXTERITY) / 2.0,
                    0.0,
                    3.0 * (10.0 - mean) + weapon * (10.0 - mean) * 1.25 / 5.0,
                    0.0,
                    f64::from(penalty),
                ],
                multiplier: if designator == Some(true) { 0.25 } else { 1.0 },
            }
        } else {
            // BN clears the aim of the hand weapon, and adds the shaking of a
            // moving vehicle (`recoil_vehicle`).
            let speed = self.vehicle(at.vehicle).map_or(0, |v| v.speed);
            let aboard = self.boarded_vehicle().is_some_and(|v| v.id == at.vehicle);
            let shaking = if aboard {
                f64::from(speed.unsigned_abs()) * 178.816 * 3.0 / 100.0
            } else {
                0.0
            };
            self.hand_dispersion(&gun.stats, &stats, survivor, shaking + f64::from(penalty))
        };
        let move_cost = if computer {
            self.controls_cost()
        } else {
            let mut cost = stats.fire_time;
            if self.burst_fire_enabled() {
                let (minimum, reduction) = gun.stats.attack_time;
                cost = cost
                    .saturating_sub(reduction.saturating_mul(u32::from(skill)))
                    .max(minimum);
            }
            let spent = gun.item.is_some_and(|id| self.turret_chamber_spent(id));
            cost.saturating_add(if spent { 50 } else { 0 })
        };
        let preview = RangedPreview {
            range: stats.range,
            distance: self.distance_to(square, target),
            aim_cost: 0,
            shots,
            burst_penalty: penalty,
            move_cost,
            blocked_at: self
                .turret_muzzle(at)
                .and_then(|m| self.muzzle_blocked_at(m, target)),
            cover_at: None,
            dispersion: dispersion.maximum(),
        };
        let skill_level = if computer {
            COMPUTER_SKILL
        } else {
            self.skill(&gun.stats.skill)
        };
        Ok(Aimed {
            requested,
            designator,
            post,
            shot: Shot {
                ammo,
                burst: None,
                stats,
                preview,
                start_recoil: 0.0,
                aimed_recoil: 0.0,
                reload_and_shoot: false,
                draw_stamina: 0,
                dispersion,
                skill: skill_level,
            },
            gun,
        })
    }

    fn turret_chamber_spent(&self, gun: u64) -> bool {
        self.gun_reliability_enabled() && self.items.gun_spent(gun)
    }

    /// Whether the survivor can fire this one turret at `target` now.
    fn turret_check(&self, at: TurretRef, target: Point) -> Result<TurretPost, TurretFault> {
        if !self.turrets_enabled() || self.hp == 0 || self.mutation_powered("SHELL2") {
            return Err(TurretFault::Blocked);
        }
        if let Some(fault) = self.turret_state_fault(at) {
            return Err(fault);
        }
        let post = self.turret_post(at)?;
        self.turret_reaches(at, target)?;
        Ok(post)
    }

    fn turret_reaches(&self, at: TurretRef, target: Point) -> Result<(), TurretFault> {
        let square = self.turret_square(at).ok_or(TurretFault::Unsupported)?;
        let gun = self.turret_gun(at)?;
        let distance = self.distance_to(square, target);
        if self.map.at(target).is_none() || distance == 0 || distance > self.turret_range(at, &gun)
        {
            return Err(TurretFault::OutOfRange);
        }
        Ok(())
    }

    pub fn turret_preview(
        &self,
        at: TurretRef,
        target: Point,
    ) -> Result<RangedPreview, TurretFault> {
        let post = self.turret_check(at, target)?;
        let power = self.turret_power_left(at.vehicle);
        Ok(self.aim_turret(at, target, post, power)?.shot.preview)
    }

    fn turret_power_left(&self, vehicle: u32) -> bool {
        self.vehicle_network_charge_j(vehicle)
            .is_some_and(|j| j >= DESIGNATOR_J)
    }

    /// Fire one chosen turret.
    pub fn fire_turret(
        &mut self,
        at: TurretRef,
        target: Point,
    ) -> Result<TurretReport, TurretFault> {
        let post = self.turret_check(at, target)?;
        self.turret_volley(vec![(at, post)], target)
    }

    /// The turrets that the group command would fire: BN `find_all_ready_turrets`
    /// without the manual mounts.
    pub fn group_turrets(&self, vehicle: u32) -> Result<Vec<TurretRef>, TurretFault> {
        if !self.turrets_enabled() || self.hp == 0 || self.mutation_powered("SHELL2") {
            return Err(TurretFault::Blocked);
        }
        let mut fault = TurretFault::NotAtControls;
        let mut ready = Vec::new();
        for at in self.vehicle_turrets(vehicle) {
            if let Some(found) = self.turret_state_fault(at) {
                fault = found;
                continue;
            }
            match self.turret_post(at) {
                Ok(TurretPost::Controls) => ready.push(at),
                Ok(TurretPost::Hand) | Err(_) => {}
            }
        }
        if ready.is_empty() {
            return Err(fault);
        }
        Ok(ready)
    }

    /// BN `turrets_aim`: the computer aims every ready turret. The survivor
    /// pays for the aim even when the square is out of reach of them all.
    pub fn fire_all_turrets(
        &mut self,
        vehicle: u32,
        target: Point,
    ) -> Result<TurretReport, TurretFault> {
        if self.map.at(target).is_none() {
            return Err(TurretFault::OutOfRange);
        }
        let ready = self.group_turrets(vehicle)?;
        let turrets = ready
            .into_iter()
            .map(|at| (at, TurretPost::Controls))
            .collect();
        self.turret_volley(turrets, target)
    }

    fn turret_volley(
        &mut self,
        turrets: Vec<(TurretRef, TurretPost)>,
        target: Point,
    ) -> Result<TurretReport, TurretFault> {
        let aimed = self
            .aimed_resident(target)
            .map_err(|_| TurretFault::Blocked)?;
        let mut next = self.clone();
        next.clear_action_feedback();
        let mut report = TurretReport::default();
        let mut first = None;
        let mut strikes = Strikes::default();
        let mut cost = 0;
        let mut angered = false;
        for (at, post) in turrets {
            // An earlier blast can break a turret or take its power.
            if next.hp == 0
                || next.turret_state_fault(at).is_some()
                || next.turret_reaches(at, target).is_err()
            {
                if post == TurretPost::Controls {
                    cost = next.controls_cost();
                }
                continue;
            }
            let power = next.turret_power_left(at.vehicle);
            let turret = next.aim_turret(at, target, post, power)?;
            cost = turret.shot.preview.move_cost;
            if !angered {
                next.anger_aimed(aimed);
                angered = true;
            }
            let shot = next.shoot_turret(at, target, turret, &mut strikes)?;
            if first.is_none() && shot.fired > 0 {
                first = next.ranged_state().report.take();
            }
            report.shots.push(shot);
        }
        next.ranged_state().report = first.map(|mut r| {
            r.turrets = report.shots.clone();
            r
        });
        next.mark_grazed(strikes);
        next.set_down_angry(aimed.filter(|_| angered));
        next.advance_after(cost).map_err(|_| TurretFault::Blocked)?;
        *self = next;
        Ok(report)
    }

    /// One trigger pull of one turret: its rounds, liquid, power and noise.
    fn shoot_turret(
        &mut self,
        at: TurretRef,
        target: Point,
        turret: Aimed<'a>,
        strikes: &mut Strikes,
    ) -> Result<TurretShot, TurretFault> {
        let Aimed {
            gun,
            post,
            mut shot,
            requested,
            designator,
        } = turret;
        if designator == Some(true) {
            self.draw_vehicle_power(at.vehicle, DESIGNATOR_J);
        }
        let id = self
            .issue_turret_gun(at)
            .map_err(|_| TurretFault::Blocked)?;
        let square = self.turret_square(at).ok_or(TurretFault::Unsupported)?;
        let muzzle = Muzzle {
            from: square,
            own: Some(at.vehicle),
        };
        let computer = post == TurretPost::Controls;
        let by: Option<Marksman> = self.grades_shots().then(|| {
            if computer {
                Marksman::survivor(
                    u16::from(COMPUTER_DEXTERITY) + u16::from(COMPUTER_PERCEPTION),
                    COMPUTER_SKILL,
                    true,
                    true,
                )
            } else {
                let rested = self
                    .survivor
                    .is_some_and(|s| s.stamina >= self.stamina_max());
                self.marksman(shot.skill, rested, true)
            }
        });
        let effects = gun.stats.reliability.effects.grading();
        let load = if by.is_some() {
            self.load_of(Some(effects), shot.ammo, false)
        } else {
            Default::default()
        };
        let volley = Volley { muzzle, by, load };
        let mut event = crate::GunEvent {
            weapon: id,
            ..Default::default()
        };
        let mut hits = 0;
        let required = gun.required();
        let has_round = self.map.catalog().turret_ammo(shot.ammo).is_some();
        for _ in 0..shot.preview.shots {
            if self.hp == 0 || self.turret_state_alive(at, id).is_none() {
                break;
            }
            if has_round {
                let ammo = shot.ammo;
                let fine = self
                    .with_mounted(id, |w| w.check_gun(ammo, &mut event))
                    .map_err(|_| TurretFault::Blocked)?;
                if !fine {
                    break;
                }
            }
            if required > 0 && !gun.tanks {
                self.take_mounted_rounds(id, required);
            }
            let first = event.fired == 0;
            hits += u16::from(self.fire_shell(&volley, target, &shot, first, strikes));
            event.fired += 1;
            // Wear changes the next shell, as for a hand gun.
            if event.damage > 0 && required > 0 {
                if let Some(mut stats) = self.mounted_stats(id, gun.kind).and_then(|worn| {
                    let strength = COMPUTER_STRENGTH;
                    self.map
                        .catalog()
                        .configured_shot(&worn, shot.ammo, strength)
                }) {
                    stats.range = shot.stats.range;
                    shot.stats = stats;
                }
            }
        }
        let fired = event.fired;
        if gun.tanks && fired > 0 {
            let name = self.item_id(shot.ammo).to_owned();
            let amount = u32::from(required) * u32::from(fired);
            self.drain_vehicle_liquid(at.vehicle, &name, amount);
        }
        if gun.power_kj > 0 && fired > 0 {
            let joules = u64::from(gun.power_kj) * u64::from(fired) * 1000;
            self.draw_vehicle_power(at.vehicle, joules);
        }
        if fired > 0 {
            if !computer {
                self.practice(&gun.stats.skill, 10, 10);
                self.practice("gun", 6, 10);
            }
            let base: i32 = if gun.stats.str_draw { 45 } else { 130 };
            let volume = base.saturating_add(gun.stats.mounts.loudness).clamp(0, 255) as u8;
            self.noise(square, volume, self.elapsed_moves);
        }
        Ok(TurretShot {
            vehicle: at.vehicle,
            part: at.part,
            requested,
            fired,
            hits,
            failure: event.failure,
            designator,
        })
    }

    /// Fire one automatic turret at `target` using the targeting computer.
    /// Does not advance time or require the survivor to be aboard.
    pub(in crate::world) fn fire_auto_turret(
        &mut self,
        at: TurretRef,
        target: Point,
    ) -> Option<TurretShot> {
        let power = self.turret_power_left(at.vehicle);
        let turret = self
            .aim_turret(at, target, TurretPost::Controls, power)
            .ok()?;
        let mut strikes = Strikes::default();
        let shot = self.shoot_turret(at, target, turret, &mut strikes).ok()?;
        self.mark_grazed(strikes);
        Some(shot)
    }

    /// The turret still has the gun that started the burst.
    fn turret_state_alive(&self, at: TurretRef, gun: u64) -> Option<()> {
        (self.turret_gun(at).ok()?.item == Some(gun)
            && self.vehicle(at.vehicle)?.parts.get(at.part)?.hp > 0)
            .then_some(())
    }
}
