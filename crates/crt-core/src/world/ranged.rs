//! Single shots, bursts, deliberate aim and throwing.
//! All costs here are raw moves. World::apply converts them to elapsed time once.

mod aiming;
pub use aiming::ShotAim;
mod ammo_effects;
mod cone;
mod disabling_ammo;
pub use disabling_ammo::DisablingAmmoHit;
pub use explosion::{BlastKind, BlastSight, BombCry, BombSound};
mod explosion;
pub(in crate::world) use explosion::{BlastQueue, Contact, Frame};
mod flash;
pub(in crate::world) use flash::Bomb;
pub use flash::BombSource;
pub(super) mod flight;
mod implant;
mod imported;
mod incendiaries;
mod natural;
mod powered;
mod pulse;
mod spread;
mod turret;
pub use turret::{TurretReport, TurretShot};

use anyhow::{ensure, Result};
use serde::Serialize;

use super::{gates, Action, Item, ItemInstance, Outcome, World};
use crate::{random::Random, BodyPart, Distance, ExplosionStats, Point, ShotStats, Side};

const MAX_RECOIL: f64 = 3000.0;
const RANGED_SEED: u64 = 0x7261_6e67_6564_726e;
const PULSE_SEED: u64 = 0x656d_705f_7075_6c73;

/// A projectile before the shatter roll, flight, hit quality and armor.
struct ThrowLaunch {
    speed: u16,
    skill: u8,
    damage: Vec<crate::DamageUnit>,
    stamina: u32,
    assisted: bool,
}

/// BN's target-independent throw figures for the item window.
pub struct ThrowEstimate {
    pub base: Vec<crate::DamageUnit>,
    pub damage: Vec<crate::DamageUnit>,
    pub range: u16,
    pub moves: u32,
    pub stamina: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct RangedPreview {
    pub range: u16,
    pub distance: u16,
    /// Maximum combined error in minutes of arc.
    pub dispersion: u32,
    pub move_cost: u32,
    pub aim_cost: u32,
    pub blocked_at: Option<Point>,
    /// The first square on the way that can take part of the shot.
    pub cover_at: Option<Point>,
    /// Shots possible with the current load, distinct from pellets per shot.
    pub shots: u16,
    pub burst_penalty: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BurstReport {
    pub weapon: u64,
    pub mode: String,
    pub requested: u16,
    pub fired: u16,
    /// Count at most one hit per shell, even when several pellets hit.
    pub hits: u16,
    pub penalty: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RangedReport {
    pub target: Point,
    pub impact: Point,
    pub projectile: String,
    /// The first projectile's actual path, including its final square.
    pub path: Vec<Point>,
    pub pellets: u16,
    pub explosion_radius: u16,
    pub thrown: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst: Option<BurstReport>,
    /// What the first projectile broke or went through.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub cover: Option<crate::CoverHit>,
    /// The action hit something, and every hit was a graze.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grazed: bool,
    /// What each vehicle turret did, when turrets fired the action.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turrets: Vec<TurretShot>,
}

/// The items that a blast destroyed where the survivor could see them.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlastToll {
    pub destroyed: u16,
    /// The catalog id of the first of them.
    pub first: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveExplosive {
    pub item_id: String,
    pub position: Point,
    /// Absolute time in World::elapsed_moves units, independent of player speed.
    pub detonate_at: u64,
    pub stats: ExplosionStats,
    /// The physical item that BN had already lit. The charge goes wherever
    /// this item goes. A tool lit by a throw is used up and has no item.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub item: Option<u64>,
    /// Bangs that a burning pack of firecrackers still has. None: a full pack.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub rounds: Option<u8>,
    /// Turns elapsed toward `turns_per_charge` on a burning pack of
    /// firecrackers (None before the first salvo).
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub ticks: Option<u8>,
}

#[derive(Clone, Debug, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RangedState {
    pub(super) rolls: Random,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pulses: Option<PulseState>,
    /// The cover data of a game with the cover rules, which a restored game
    /// must share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cover_rules: Option<u64>,
    pub(super) aim: Option<Point>,
    #[serde(with = "recoil_bits")]
    pub(super) recoil: f64,
    pub(super) explosives: Vec<ActiveExplosive>,
    pub(super) report: Option<RangedReport>,
    /// What the last blasts destroyed in sight, for the message line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) toll: Option<BlastToll>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) gun_event: Option<crate::GunEvent>,
}

/// Keep a campaign's pulse outcomes independent of projectile dispersion.
#[derive(Clone, Copy, Debug, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PulseState {
    pulse_rules: u64,
    rolls: Random,
}

impl RangedState {
    pub(super) fn pulse_rules(&self) -> Option<u64> {
        self.pulses.map(|s| s.pulse_rules)
    }

    pub(super) fn cover_rules(&self) -> Option<u64> {
        self.cover_rules
    }

    pub(super) fn reseed(&mut self, seed: u64) {
        self.rolls = Random(seed ^ RANGED_SEED);
        if let Some(pulses) = &mut self.pulses {
            pulses.rolls = Random(seed ^ PULSE_SEED);
        }
    }
}

struct Shot {
    ammo: Item,
    burst: Option<BurstReport>,
    stats: ShotStats,
    preview: RangedPreview,
    start_recoil: f64,
    aimed_recoil: f64,
    reload_and_shoot: bool,
    draw_stamina: u32,
    dispersion: Dispersion,
    /// The gun's skill, not capped as the dispersion's is.
    skill: u8,
}

#[derive(Clone, Copy)]
pub(in crate::world) struct Dispersion {
    pub(in crate::world) weapon: f64,
    pub(in crate::world) linear: [f64; 5],
    pub(in crate::world) multiplier: f64,
}

impl Dispersion {
    pub(in crate::world) fn maximum(self) -> u32 {
        ((self.weapon + self.linear.iter().sum::<f64>()) * self.multiplier) as u32
    }
}

/// BN `1.0 - logarithmic_range(0, MAX_RECOIL, int(recoil))` aim speed factor.
pub(in crate::world) fn logistic_rate(recoil: f64) -> f64 {
    let logistic = |n: f64| 1.0 / (1.0 + (-n).exp());
    let low = logistic(-4.0);
    let span = logistic(4.0) - low;
    (logistic(8.0 * recoil.floor() / MAX_RECOIL - 4.0) - low) / span
}

/// BN `ranged::burst_penalty`.
pub(in crate::world) fn burst_penalty(
    gun_recoil: u32,
    strength: u8,
    dexterity: u8,
    skill: u8,
) -> u32 {
    let control = (f32::from(strength) * 0.5 + f32::from(skill.min(10))).max(1.0);
    let kick = gun_recoil.saturating_sub(10 * u32::from(dexterity));
    (3.0 * kick as f32 / control) as u32
}

pub(super) fn angle(from: Point, to: Point) -> f64 {
    (f64::from(to.y) - f64::from(from.y)).atan2(f64::from(to.x) - f64::from(from.x))
}

impl World<'_> {
    pub fn enable_ranged(&mut self) -> Result<()> {
        ensure!(self.combat_enabled(), "ranged weapons require combat");
        ensure!(
            self.elapsed_moves == 0 && !self.ranged_enabled(),
            "ranged weapons must be enabled once before play begins"
        );
        let cover_rules = self
            .in_wave(super::gates::COMBAT_COVER_DAMAGE)
            .then(|| self.map.catalog().cover_hash(0))
            .transpose()?;
        self.ranged = Some(RangedState {
            cover_rules,
            rolls: Random(self.combat.0 ^ RANGED_SEED),
            pulses: None,
            aim: None,
            recoil: MAX_RECOIL,
            explosives: Vec::new(),
            report: None,
            toll: None,
            gun_event: None,
        });
        Ok(())
    }

    pub fn ranged_enabled(&self) -> bool {
        self.ranged.is_some()
    }

    /// Only throw-activated tools use a fuse. Explosive cartridges detonate on firing.
    pub fn explosion_stats(&self, item: Item) -> Option<ExplosionStats> {
        if self.incendiaries_enabled() {
            if let Some(stats) = self.map.catalog().thrown_preview(item) {
                return Some(stats);
            }
        }
        if let Some(tool) = self.payload_tool(item) {
            return Some(tool.preview());
        }
        if self.robot_pulses_enabled() {
            if let Some(tool) = self.map.catalog().pulse_tool(item) {
                return Some(tool.preview());
            }
        }
        (self.item_definition(item)?.kind == "TOOL")
            .then(|| self.map.catalog().explosion_stats(item))
            .flatten()
    }

    pub fn active_explosives(&self) -> &[ActiveExplosive] {
        self.ranged
            .as_ref()
            .map_or(&[], |state| state.explosives.as_slice())
    }

    pub fn aim_target(&self) -> Option<Point> {
        self.ranged.as_ref()?.aim
    }

    pub fn recoil(&self) -> u32 {
        self.ranged.as_ref().map_or(0, |state| state.recoil as u32)
    }

    /// Turning to another square increases effective recoil. Previewing that
    /// turn does not disturb the survivor's aim at the original target.
    pub fn target_recoil(&self, target: Point) -> u32 {
        if !self.ranged_enabled() || target == self.player || self.map.at(target).is_none() {
            return self.recoil();
        }
        self.recoil_at(target) as u32
    }

    pub fn blast_toll(&self) -> Option<&BlastToll> {
        self.ranged.as_ref()?.toll.as_ref()
    }

    pub fn ranged_report(&self) -> Option<&RangedReport> {
        self.ranged.as_ref()?.report.as_ref()
    }

    pub(super) fn reset_aim(&mut self) {
        if let Some(state) = &mut self.ranged {
            state.aim = None;
            state.recoil = MAX_RECOIL;
        }
    }

    pub(in crate::world) fn ranged_state(&mut self) -> &mut RangedState {
        self.ranged.as_mut().expect("ranged enabled")
    }

    pub(super) fn distance_to(&self, from: Point, to: Point) -> u16 {
        let dx = from.x.abs_diff(to.x);
        let dy = from.y.abs_diff(to.y);
        match self.distance {
            Distance::Square => dx.max(dy),
            Distance::Circular => f64::from(dx).hypot(f64::from(dy)).round() as u16,
        }
    }

    fn check_target(&self, target: Point, range: u16) -> Result<u16, Outcome> {
        if self.mutation_powered("SHELL2") {
            return Err(Outcome::Blocked);
        }
        let distance = self.distance_to(self.player, target);
        if self.map.at(target).is_none() || distance == 0 || distance > range {
            return Err(Outcome::OutOfRange);
        }
        Ok(distance)
    }

    /// At zero marksmanship skill BN adds four full recoil ranges per half turn.
    fn recoil_at(&self, target: Point) -> f64 {
        let state = self.ranged.as_ref().expect("ranged enabled");
        let Some(previous) = state.aim else {
            return MAX_RECOIL;
        };
        let difference = (angle(self.player, target) - angle(self.player, previous)).abs();
        let turn = difference.min(std::f64::consts::TAU - difference);
        (state.recoil + turn.to_degrees() * 4.0 * MAX_RECOIL / 180.0).min(MAX_RECOIL)
    }

    /// One aim key in target_ui::action_aim advances at most ten moves. Keep
    /// sub-minute precision between moves, including at the sight limit.
    fn aim_steps(
        &self,
        target: Point,
        recoil: f64,
        gun: &crate::GunStats,
        weapon: Item,
    ) -> (u32, f64) {
        let cap = if !self.can_see(target) || !self.zombies.iter().any(|z| z.position == target) {
            self.square_aim_cap(target)
        } else {
            0.
        };
        // Keep the established ten-move command exact for older replays.
        let penalty = 14.0 + f64::from(self.clothing_encumbrance(BodyPart::Eyes) / 2);
        self.aim_toward(
            recoil,
            gun,
            weapon,
            aiming::AimGoal {
                moves: 10,
                stop: 0.,
                cap,
                penalty,
            },
        )
    }

    fn aim_toward(
        &self,
        mut recoil: f64,
        gun: &crate::GunStats,
        weapon: Item,
        goal: aiming::AimGoal,
    ) -> (u32, f64) {
        let profile = self.spell_survivor().expect("ranged survivor");
        let def = self.item_definition(weapon).expect("gun definition");
        let iron_speed = if gun.mounts.disable_sights || def.flags.contains("DISABLE_SIGHTS") {
            0.0
        } else {
            6.0
        };
        let hands = self.hand_encumbrance(Side::Left) + self.hand_encumbrance(Side::Right);
        let volume = self
            .firing_weapon_id()
            .filter(|&id| id != 0)
            .and_then(|id| self.instance(id))
            .map_or_else(
                || {
                    if self.mech_weapon().is_some() || self.shotgun_arm().is_some() {
                        def.volume_for(1)
                    } else {
                        0
                    }
                },
                |it| self.dimensions(it).1,
            );
        let penalty = goal.penalty;
        let limit = (f64::from(gun.sight_dispersion) + penalty).max(goal.cap);
        let iron = f64::from(
            self.map
                .catalog()
                .gun_stats(weapon)
                .or_else(|| self.ups_gun(weapon))
                .or_else(|| self.mech_gun().map(|(_, gun)| gun))
                .or_else(|| self.map.catalog().mounted_gun(weapon).map(|(_, gun)| gun))
                .expect("gun")
                .sight_dispersion,
        ) + penalty;
        let mut moves = 0;
        while moves < goal.moves && recoil > limit && recoil > goal.stop {
            // ranged::get_fastest_sight can switch from a quick reflex
            // sight to a precise optic midway through the same aim action.
            let (mut sight_speed, mut sight_limit) = if iron < recoil {
                (iron_speed, iron)
            } else {
                (-1., limit)
            };
            for &(sight, bonus) in &gun.mounts.sights {
                let floor = f64::from(sight) + penalty;
                if floor < recoil && f64::from(bonus) > sight_speed {
                    sight_speed = f64::from(bonus);
                    sight_limit = floor;
                }
            }
            if sight_speed < 0. {
                break;
            }
            let speed = (2.0 + f64::from(profile.dexterity) + sight_speed
                - f64::from(hands) / 10.0)
                * (1.0 - volume as f64 / 10_000.0).max(0.1)
                * 6.5;
            let rate = logistic_rate(recoil);
            recoil = (recoil - (speed * rate).max(5.0))
                .max(limit)
                .max(sight_limit);
            moves += 1;
        }
        (moves, recoil)
    }

    fn shot(&self, target: Point) -> Result<Shot, Outcome> {
        if !self.ranged_enabled() || self.hp == 0 {
            return Err(Outcome::Blocked);
        }
        let current = self.wielded_ranged().ok_or(Outcome::NoGun)?;
        let catalog = self.map.catalog();
        let weapon_id = self.firing_weapon_id().ok_or(Outcome::NoGun)?;
        if weapon_id != 0 {
            if let Some(aux) = self.selected_auxiliary(weapon_id) {
                if self.fire_twohand_blocked(aux.kind) {
                    return Err(Outcome::HandsBusy);
                }
                let ammo = aux.ammo.ok_or(Outcome::NoAmmo)?;
                if aux.rounds == 0 {
                    return Err(Outcome::NoAmmo);
                }
                let stats = self
                    .auxiliary_shot_stats(weapon_id, aux.mod_id)
                    .ok_or(Outcome::NoAmmo)?;
                let distance = self.check_target(target, stats.range)?;
                let start_recoil = self.recoil_at(target);
                let arms = self.arm_encumbrance(Side::Left) + self.arm_encumbrance(Side::Right);
                let profile = self.spell_survivor().expect("ranged survivor");
                let skill = self.skill(&aux.skill).min(10);
                let weapon = f64::from(stats.dispersion);
                let aim = f64::from(self.skill(&aux.skill) + self.skill("gun")) / 20.0;
                let perception = 8.0 - f64::from(self.perception().min(20));
                let dispersion = Dispersion {
                    weapon,
                    linear: [
                        f64::from(20_u8.saturating_sub(profile.dexterity) / 2),
                        f64::from(arms) / 5.0,
                        ((30.0 + 5.0 * weapon) * (1.0 - aim) + perception * 2.0).max(0.0)
                            + self.weather().map_or(0., |w| f64::from(w.ranged_penalty)),
                        0.0,
                        start_recoil,
                    ],
                    multiplier: 2.0 * self.implant_dispersion(),
                };
                let preview = RangedPreview {
                    range: stats.range,
                    distance,
                    aim_cost: 0,
                    shots: 1,
                    burst_penalty: 0,
                    move_cost: stats.fire_time.max(100),
                    blocked_at: self.blocked_at(target),
                    cover_at: self.cover_at(target),
                    dispersion: dispersion.maximum(),
                };
                return Ok(Shot {
                    ammo,
                    burst: None,
                    stats,
                    preview,
                    start_recoil,
                    aimed_recoil: start_recoil,
                    reload_and_shoot: false,
                    draw_stamina: 0,
                    dispersion,
                    skill,
                });
            }
        }
        let gun = &*self.firing_gun(weapon_id).ok_or(Outcome::NoGun)?;
        let profile = self.spell_survivor().expect("ranged survivor");
        let required = if gun.str_draw {
            gun.min_strength.div_ceil(2)
        } else {
            gun.min_strength
        };
        if profile.strength < required {
            return Err(Outcome::TooWeak);
        }
        if self.fire_twohand_blocked(current.weapon) {
            return Err(Outcome::HandsBusy);
        }
        if weapon_id != 0
            && !gun.integral()
            && !gun.reload_and_shoot
            && current.magazine.is_none()
            && !self.fires_power(weapon_id, gun)
        {
            return Err(Outcome::NoMagazine);
        }
        let ammo = current.ammo.ok_or(Outcome::NoAmmo)?;
        let (reload_cost, draw_stamina) = if current.rounds < gun.ammo_to_fire {
            if !gun.reload_and_shoot {
                return Err(Outcome::NoAmmo);
            }
            // aim_activity_actor::load_RAS_weapon charges the draw on firing.
            // ranged::time_to_attack also slows it below 25% stamina.
            let reload = self.reload_cost().ok_or(Outcome::NoAmmo)?;
            let maximum = self.stamina_max();
            let stamina = (0.002 * maximum as f32) as u32 * u32::from(gun.min_strength);
            if profile.stamina < stamina {
                return Err(Outcome::TooTired);
            }
            let percent = (u64::from(profile.stamina) * 100 / u64::from(maximum)) as u32;
            (
                reload.saturating_add(25_u32.saturating_sub(percent) * 2),
                stamina,
            )
        } else {
            (0, 0)
        };
        let stats = if self.mech_weapon().is_some() || self.fires_power(weapon_id, gun) {
            gun.powered_shot()
        } else {
            catalog
                .configured_shot(gun, ammo, profile.strength)
                .ok_or(Outcome::NoAmmo)?
        };
        let effective_range = if self.in_wave(crate::gates::COMBAT_SHOT_PATHS) {
            stats
                .cone
                .map_or(stats.range, |c| stats.range.max(c.length))
        } else {
            stats.range
        };
        let distance = self.check_target(target, effective_range)?;
        let mode = self.fire_mode(weapon_id);
        let requested = mode.and_then(|id| gun.modes.get(id)).copied().unwrap_or(1);
        let skill = self.skill(&gun.skill).min(10);
        // ranged::burst_penalty depends on the chosen mode, even when only
        // one shell is left. The same dispersion is rolled anew for each shot.
        let burst = mode.filter(|_| requested > 1).map(|id| BurstReport {
            weapon: weapon_id,
            mode: id.to_owned(),
            requested,
            fired: 0,
            hits: 0,
            penalty: burst_penalty(stats.recoil, profile.strength, profile.dexterity, skill),
        });
        let burst_penalty = burst.as_ref().map_or(0, |b| b.penalty);
        let shots = if gun.reload_and_shoot {
            1
        } else {
            requested.min(current.rounds / gun.ammo_to_fire)
        };
        let shots = self.ups_shot_limit(weapon_id, shots)?;
        let mut move_cost = stats.fire_time.saturating_add(reload_cost);
        if self.burst_fire_enabled() {
            let (minimum, reduction) = gun.attack_time;
            move_cost = move_cost
                .saturating_sub(reduction.saturating_mul(u32::from(skill)))
                .max(minimum);
        }
        if self
            .gun_condition(weapon_id)
            .is_some_and(|state| state.spent)
        {
            move_cost = move_cost.saturating_add(50);
        }
        let start_recoil = self.recoil_at(target);
        let (aim_cost, aimed_recoil) = self.aim_steps(target, start_recoil, gun, current.weapon);
        let dispersion = self.hand_dispersion(
            gun,
            &stats,
            profile,
            start_recoil + f64::from(burst_penalty),
        );
        let preview = RangedPreview {
            range: stats.range,
            distance,
            aim_cost,
            shots,
            burst_penalty,
            move_cost,
            blocked_at: self.blocked_at(target),
            cover_at: self.cover_at(target),
            dispersion: dispersion.maximum(),
        };
        Ok(Shot {
            ammo,
            burst,
            stats,
            preview,
            start_recoil,
            aimed_recoil,
            reload_and_shoot: gun.reload_and_shoot,
            draw_stamina,
            dispersion,
            skill: self.skill(&gun.skill),
        })
    }

    /// BN `src/ranged.cpp:4614-4619`: firing a `FIRE_TWOHAND` weapon requires
    /// two working arms and no `RESTRICT_HANDS` gear.
    fn fire_twohand_blocked(&self, weapon: Item) -> bool {
        (self.hands_restricted()
            || self.in_wave(gates::COMBAT_FIRE_TWOHAND_ARMS) && self.working_arms() < 2)
            && self
                .item_definition(weapon)
                .is_some_and(|d| d.flags.contains("FIRE_TWOHAND"))
    }

    /// The spread of a gun that the survivor fires, with `recoil` for all
    /// that unsteadies the muzzle.
    fn hand_dispersion(
        &self,
        gun: &crate::GunStats,
        stats: &ShotStats,
        profile: crate::Survivor,
        recoil: f64,
    ) -> Dispersion {
        let arms = self.arm_encumbrance(Side::Left) + self.arm_encumbrance(Side::Right);
        let weapon = f64::from(stats.dispersion);
        // The zero-skill baseline keeps the legacy dispersion. Perception
        // affects the sight penalty and practice reduces the skill penalty.
        // Like dexterity, it brings nothing beyond 20 (ranged_per_mod).
        let aim = f64::from(self.skill(&gun.skill) + self.skill("gun")) / 20.0;
        let perception = 8.0 - f64::from(self.perception().min(20));
        // Seals prevent wet misfires. Only a gun designed for use underwater
        // avoids the extra dispersion there, at the cost of accuracy on land.
        let wrong_medium =
            self.gun_reliability_enabled() && self.oxygen().is_some() != gun.reliability.underwater;
        Dispersion {
            weapon,
            linear: [
                f64::from(20_u8.saturating_sub(profile.dexterity) / 2),
                f64::from(arms) / 5.0,
                ((30.0 + 5.0 * weapon) * (1.0 - aim) + perception * 2.0).max(0.0)
                    + self.weather().map_or(0., |w| f64::from(w.ranged_penalty)),
                if wrong_medium { 150.0 } else { 0.0 },
                recoil,
            ],
            multiplier: if gun.str_draw
                && u16::from(profile.strength) * 4 < u16::from(gun.min_strength) * 3
            {
                4.0
            } else {
                2.0
            } * self.implant_dispersion()
                * if wrong_medium { 4.0 } else { 1.0 },
        }
    }

    pub fn shot_preview(&self, target: Point) -> Result<RangedPreview, Outcome> {
        Ok(self.shot(target)?.preview)
    }

    fn thrown_dimensions(&self, item: ItemInstance) -> (u64, u64) {
        if self.map.catalog().ammo_stats(item.kind).is_some() || self.throws_one_charge(item.id) {
            let def = self.item_definition(item.kind).expect("counted definition");
            (def.weight_for(1), def.volume_for(1))
        } else {
            self.dimensions(item)
        }
    }

    /// The cursor can be outside throwing range. Use the same mass and
    /// volume as a real throw, including a gun's installed magazine.
    pub fn throw_range(&self, id: u64) -> Option<u16> {
        if !self.can_throw(id) {
            return None;
        }
        let item = self.instance(id)?;
        let (weight, volume) = self.thrown_dimensions(item);
        Some(
            self.throw_reach(
                item.kind,
                self.throw_assist()
                    .unwrap_or(self.spell_survivor()?.strength),
                weight,
                volume,
            ),
        )
    }

    /// BN ranged::throw_cost scales only the second half by throwing skill.
    fn throw_moves(&self, profile: crate::Survivor, weight: u64, volume: u64, hands: u32) -> u32 {
        let current = self.in_wave(gates::COMBAT_THROW_COST_AND_DAMAGE);
        let skill = if current {
            self.skill("throw").min(10)
        } else {
            0
        };
        let encumbrance = self.clothing_encumbrance(BodyPart::Torso) + hands / 2;
        let half = (65 + weight / 60_000 + volume.saturating_mul(2) / 125) / 2;
        let fatigue = 1.0 + ((0.25 - profile.stamina_ratio(self.stamina_max())) * 4.0).max(0.0);
        let effort = ((half + u64::from(encumbrance)) as f32 * fatigue) as u64;
        let cost = effort
            .saturating_add(half * u64::from(20 - skill) / 20)
            .saturating_sub(u64::from(profile.dexterity));
        let cost = u32::try_from(cost).unwrap_or(u32::MAX);
        if current {
            ((cost as f32 * self.mutation_effects().attackcost_modifier) as u32).max(25)
        } else {
            cost.max(25)
        }
    }

    /// BN ranged::throw_item. Only projectile speed and penetration use
    /// the reduced skill when downed. The mech replaces the throwing arm.
    fn throw_launch(&self, kind: Item, weight: u64) -> ThrowLaunch {
        let current = self.in_wave(gates::COMBAT_THROW_COST_AND_DAMAGE);
        let shot_paths = self.in_wave(gates::COMBAT_SHOT_PATHS);
        let data = self.map.catalog();
        let trained = self.skill("throw");
        let skill = if current {
            trained
                .min(10)
                .saturating_sub(if self.downed_at(self.elapsed_moves) {
                    5
                } else {
                    0
                })
        } else {
            trained
        };
        let assist = self.throw_assist();
        let strength = assist.unwrap_or_else(|| {
            let arm = if current {
                self.spell_survivor()
            } else {
                self.survivor
            }
            .expect("ranged survivor")
            .strength;
            if self.railgun_throws(kind) {
                arm.saturating_mul(2)
            } else {
                arm
            }
        });
        let speed = if shot_paths {
            spread::throw_speed(skill, strength)
        } else {
            strength.ilog2() as u16
        };
        let damage = if current {
            data.throw_damage_at_speed(kind, u64::from(speed), weight)
        } else {
            // Waves 3–77 applied the strength term first, then an extra
            // term using a fractional speed, only to an existing bash unit.
            let mut damage = data.throw_damage_with_weight(kind, strength, weight);
            if shot_paths {
                if let Some(unit) = damage
                    .iter_mut()
                    .find(|u| u.kind == crate::DamageType::Bash)
                {
                    unit.amount = unit
                        .amount
                        .saturating_add(spread::legacy_throw_bonus(weight, trained, strength));
                }
            }
            damage
        };
        let arms = self.arm_encumbrance(Side::Left) + self.arm_encumbrance(Side::Right);
        let stamina = if assist.is_some() {
            0
        } else {
            spread::throw_stamina_cost(weight, arms, if shot_paths { trained } else { 0 })
        };
        ThrowLaunch {
            speed,
            skill,
            damage,
            stamina,
            assisted: assist.is_some(),
        }
    }

    /// Inspect a throw without choosing a target. Use the mass of this
    /// copy, including its contents, or one charge for a stack.
    pub fn throw_estimate(&self, id: u64) -> Option<ThrowEstimate> {
        let range = self.throw_range(id).filter(|&r| r > 0)?;
        let item = self.instance(id)?;
        let profile = self.spell_survivor()?;
        let (weight, volume) = self.thrown_dimensions(item);
        let hands = self.hand_encumbrance(Side::Left) + self.hand_encumbrance(Side::Right);
        let launch = self.throw_launch(item.kind, weight);
        Some(ThrowEstimate {
            base: self.map.catalog().base_throw_damage(item.kind),
            damage: launch.damage,
            range,
            moves: self.throw_moves(profile, weight, volume, hands),
            stamina: launch.stamina,
        })
    }

    pub fn throw_preview(&self, id: u64, target: Point) -> Result<RangedPreview, Outcome> {
        if !self.ranged_enabled() || self.hp == 0 {
            return Err(Outcome::Blocked);
        }
        if !self.can_throw(id) {
            return Err(Outcome::CannotThrow);
        }
        let item = self.instance(id).ok_or(Outcome::CannotThrow)?;
        let profile = self.spell_survivor().expect("ranged survivor");
        let (weight, volume) = self.thrown_dimensions(item);
        let range = self.throw_reach(
            item.kind,
            self.throw_assist().unwrap_or(profile.strength),
            weight,
            volume,
        );
        if range == 0 {
            return Err(Outcome::TooHeavy);
        }
        let distance = self.check_target(target, range)?;
        let hands = self.hand_encumbrance(Side::Left) + self.hand_encumbrance(Side::Right);
        let cost = self.throw_moves(profile, weight, volume, hands);
        let difficulty = 1000
            + volume.saturating_sub(1000)
            + (weight / 1000).saturating_sub(u64::from(profile.strength) * 100);
        let dodge = self
            .zombies
            .iter()
            .find(|z| z.position == target && self.can_see(target))
            .and_then(|z| {
                self.monster_definition(z.kind)
                    .map(|d| self.monster_dodge(z, d.combat.dodge, self.elapsed_moves))
            })
            .or_else(|| {
                // BN counts the dodge of a person as well.
                let seen = self.in_wave(crate::gates::COMBAT_LINE_OF_FIRE) && self.can_see(target);
                let id = self.npc_at(target).filter(|_| seen)?.id;
                Some(self.resident_dodge(id))
            })
            .unwrap_or(0.);
        let dex = (2.0 + f32::from(profile.dexterity) / 4.0 - hands as f32 / 40.0).max(1.0);
        let penalty = ((100.0 / dex).trunc() * dodge * if distance == 1 { 5. } else { 1. }) as u64;
        let eyes = self.clothing_encumbrance(BodyPart::Eyes).saturating_sub(8) * 10;
        let dispersion = if self.in_wave(crate::gates::COMBAT_SHOT_PATHS) {
            let blind = !self.can_see(target);
            spread::throw_dispersion(
                self.skill("throw"),
                difficulty,
                penalty,
                u64::from(eyes),
                blind,
            )
        } else {
            difficulty / 2 + penalty + u64::from(eyes)
        };
        Ok(RangedPreview {
            shots: 1,
            burst_penalty: 0,
            range,
            distance,
            move_cost: cost,
            aim_cost: 0,
            dispersion: u32::try_from(dispersion).unwrap_or(u32::MAX),
            blocked_at: self.blocked_at(target),
            cover_at: self.cover_at(target),
        })
    }

    /// BN reload: the selected underbarrel gun, else the gun, else another of
    /// its barrels that still takes rounds.
    fn reload_barrels(&mut self) -> Result<u32, Outcome> {
        if let Some(selected) = self.reload_auxiliary_first() {
            return selected;
        }
        self.reload()
            .or_else(|refusal| self.reload_any_auxiliary().ok_or(refusal))
    }

    fn unload_barrels(&mut self) -> Result<u32, Outcome> {
        if let Some(moves) = self.unload_barrel(true) {
            return Ok(moves);
        }
        self.unload()
            .or_else(|refusal| self.unload_barrel(false).ok_or(refusal))
    }

    pub(super) fn ranged_action(&mut self, action: Action) -> Result<(Outcome, u32), Outcome> {
        if !self.ranged_enabled() {
            return Err(Outcome::Blocked);
        }
        match action {
            Action::Reload => Ok((Outcome::Reloaded, self.reload_barrels()?)),
            Action::Unload => Ok((Outcome::Unloaded, self.unload_barrels()?)),
            Action::InstallGunMod(id) => self.change_gun_mod(id, false, None),
            Action::InstallWithKit(id, kit) => self.change_gun_mod(id, false, Some(kit)),
            Action::RemoveGunMod(id) => self.change_gun_mod(id, true, None),
            Action::Aim(target) => {
                let shot = self.shot(target)?;
                if shot.preview.aim_cost == 0 {
                    return Err(Outcome::Blocked);
                }
                let state = self.ranged_state();
                state.aim = Some(target);
                state.recoil = shot.aimed_recoil;
                Ok((Outcome::Aimed, shot.preview.aim_cost))
            }
            Action::Shoot(target) => self.fire(target),
            Action::Throw { id, target } => Ok((Outcome::Thrown, self.throw_item(id, target)?)),
            _ => Err(Outcome::Blocked),
        }
    }
}

/// The next sight step depends on the full binary fraction. Keep it exact
/// even with JSON readers that round long floating point literals.
mod recoil_bits {
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(value.to_bits())
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        Ok(f64::from_bits(u64::deserialize(deserializer)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Cell, Map, Survivor, Wave, ZombieStats};

    const TARGET: Point = Point { x: 6, y: 3 };

    fn ranged_world(wave: Wave, items: &[&str]) -> World<'static> {
        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let mut w = World::new(
            Map::from_cells(data, 12, 7, vec![floor; 84]),
            Point { x: 1, y: 3 },
        )
        .unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor {
            strength: 12,
            ..Survivor::new(data)
        })
        .unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.seed_combat(42);
        for item in items {
            w.give_starting_item(data.item_kind(item).unwrap()).unwrap();
        }
        w.wield_starting_item(1).unwrap();
        w.spawn_zombie(
            TARGET,
            ZombieStats {
                hp: 500,
                speed: 1,
                vision_night: 1,
                melee_dice: 1,
                melee_dice_sides: 1,
                attack_cost: 100,
            },
        )
        .unwrap();
        w
    }

    /// BN `src/ranged.cpp:4614-4619`: firing or aiming a `FIRE_TWOHAND` weapon
    /// (`longbow`) requires two working arms; fracturing an arm or dropping it
    /// to `<= max_hp / 8` refuses preview, aim, aimed shot, and fire with
    /// `Outcome::HandsBusy` without spending moves or arrows.
    #[test]
    fn fire_twohand_requires_two_working_arms() {
        let mut healthy = ranged_world(Wave::CURRENT, &["longbow", "arrow_wood", "arrow_wood"]);
        assert_eq!(healthy.working_arms(), 2);
        assert!(healthy.shot_preview(TARGET).is_ok());
        assert_eq!(healthy.apply(Action::Aim(TARGET)), Outcome::Aimed);
        assert_eq!(healthy.apply(Action::Shoot(TARGET)), Outcome::Fired);

        // One fractured arm leaves working_arms() == 1 and must block preview/aim/fire.
        let mut fractured = ranged_world(Wave::CURRENT, &["longbow", "arrow_wood"]);
        let max_hp = fractured.injuries().unwrap().part(BodyPart::ArmL).max_hp;
        fractured.injure(BodyPart::ArmL, max_hp).unwrap();
        assert_eq!(fractured.working_arms(), 1);
        let arrow = data().item_kind("arrow_wood").unwrap();
        let before_arrows = fractured.count(arrow);
        let before_moves = fractured.elapsed_moves();
        assert_eq!(fractured.shot_preview(TARGET), Err(Outcome::HandsBusy));
        assert_eq!(fractured.apply(Action::Aim(TARGET)), Outcome::HandsBusy);
        assert_eq!(
            fractured.apply(Action::AimedShot {
                target: TARGET,
                aim: ShotAim::Regular,
            }),
            Outcome::HandsBusy
        );
        assert_eq!(fractured.apply(Action::Shoot(TARGET)), Outcome::HandsBusy);
        assert_eq!(fractured.elapsed_moves(), before_moves);
        assert_eq!(fractured.count(arrow), before_arrows);

        // Arm disabled at the 1/8 HP threshold without fracture must also block.
        let mut threshold = ranged_world(Wave::CURRENT, &["longbow", "arrow_wood"]);
        let arm_max = threshold.injuries().unwrap().part(BodyPart::ArmR).max_hp;
        threshold
            .injure(BodyPart::ArmR, arm_max - arm_max / 8 - 1)
            .unwrap();
        assert_eq!(threshold.working_arms(), 2);
        assert!(threshold.shot_preview(TARGET).is_ok());
        threshold.injure(BodyPart::ArmR, 1).unwrap();
        assert_eq!(threshold.working_arms(), 1);
        assert_eq!(threshold.shot_preview(TARGET), Err(Outcome::HandsBusy));
        assert_eq!(threshold.apply(Action::Shoot(TARGET)), Outcome::HandsBusy);
    }

    /// Non-`FIRE_TWOHAND` firearms (`glock_19`) remain aimable and fireable
    /// with one working arm.
    #[test]
    fn one_handed_firearm_still_fires_with_one_working_arm() {
        let mut w = ranged_world(Wave::CURRENT, &["glock_19", "glockmag", "9mm"]);
        assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
        let max_hp = w.injuries().unwrap().part(BodyPart::ArmL).max_hp;
        w.injure(BodyPart::ArmL, max_hp).unwrap();
        assert_eq!(w.working_arms(), 1);
        assert!(w.shot_preview(TARGET).is_ok());
        assert_eq!(w.apply(Action::Aim(TARGET)), Outcome::Aimed);
        assert_eq!(w.apply(Action::Shoot(TARGET)), Outcome::Fired);
    }

    /// Saves from releases prior to `COMBAT_FIRE_TWOHAND_ARMS` preserve legacy
    /// replay behavior for broken-arm `FIRE_TWOHAND` shots while still honoring
    /// `RESTRICT_HANDS`.
    #[test]
    fn legacy_wave_keeps_fire_twohand_replay_compatibility() {
        let legacy = Wave::of_release("0.284.0").unwrap();
        let mut w = ranged_world(
            legacy,
            &["longbow", "arrow_wood", "arrow_wood", "shield_wooden"],
        );
        let max_hp = w.injuries().unwrap().part(BodyPart::ArmL).max_hp;
        w.injure(BodyPart::ArmL, max_hp).unwrap();
        assert_eq!(w.working_arms(), 1);
        assert!(w.shot_preview(TARGET).is_ok());
        assert_eq!(w.apply(Action::Shoot(TARGET)), Outcome::Fired);
        let shield = w
            .instances()
            .find(|it| w.item_id(it.kind) == "shield_wooden")
            .unwrap()
            .id;
        assert_eq!(
            w.apply(Action::ToggleInstance(shield)),
            Outcome::Worn(data().item_kind("shield_wooden").unwrap())
        );
        assert_eq!(w.shot_preview(TARGET), Err(Outcome::HandsBusy));
    }
}
