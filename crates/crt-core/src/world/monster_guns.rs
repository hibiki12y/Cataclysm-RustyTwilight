//! An attack draws on the same physical cartridges as reload and shutdown.
//! Weapon definitions live in the catalog. A creature owns only a clock
//! per attack and the ammunition that changed after it entered the world.
mod action;
mod ammo;
pub(super) use ammo::starting_ammo;

use super::{Monster, World, MOVES_PER_TURN};
use crate::catalog::Firearm;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

const SECOND: u64 = MOVES_PER_TURN as u64;

/// Target locked by an ongoing gun aim, omitted from `GunClock` when idle.
/// Vehicles skip aiming per BN `gun_actor::call` (`mattack_actors.cpp:752`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum AimTarget {
    Resident(u32),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GunClock {
    ready_at: u64,
    aimed_until: u64,
    pub(in crate::world) disabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<AimTarget>,
}

impl GunClock {
    /// The import starts at time zero. A missing or expired lock needs
    /// no special sentinel, even when BN saved a negative duration.
    pub(super) fn imported(gun: &Firearm, cooldown: u32, aim: u32, enabled: bool) -> Self {
        Self {
            ready_at: u64::from(cooldown.min(u32::from(gun.cooldown))) * SECOND,
            aimed_until: u64::from(aim.min(u32::from(gun.aim.duration))) * SECOND,
            disabled: !enabled,
            target: None,
        }
    }

    fn start(&mut self, gun: &Firearm, now: u64, aiming: bool, target: Option<AimTarget>) {
        self.ready_at = now.saturating_add(u64::from(gun.cooldown) * SECOND);
        let limit = now.saturating_add(u64::from(gun.aim.duration) * SECOND);
        self.aimed_until = if aiming {
            self.target = target;
            limit
        } else if self.aimed_until > now {
            let end = self
                .aimed_until
                .saturating_add_signed(i64::from(gun.aim.extend) * i64::from(MOVES_PER_TURN));
            if end > now {
                self.target = target;
                end.min(limit)
            } else {
                self.target = None;
                0
            }
        } else {
            self.target = None;
            0
        };
    }

    /// Both locks stand still inside a carrier.
    pub(super) fn postpone(&mut self, caught: u64, by: u64) {
        for end in [&mut self.ready_at, &mut self.aimed_until] {
            if *end > caught {
                *end = end.saturating_add(by);
            }
        }
    }

    /// Whether this is the source clock after `held` moves in carriers at most.
    fn after_carriers(&self, source: &Self, held: u64) -> bool {
        let fits = |live: u64, old: u64| live >= old && live - old <= held;
        self.disabled == source.disabled
            && self.target == source.target
            && fits(self.ready_at, source.ready_at)
            && fits(self.aimed_until, source.aimed_until)
    }

    pub(super) fn idle(&self, now: u64) -> bool {
        !self.disabled && self.ready_at <= now && self.aimed_until <= now
    }

    pub(super) fn valid(&self, gun: &Firearm, now: u64) -> bool {
        self.ready_at <= now.saturating_add(u64::from(gun.cooldown) * SECOND)
            && self.aimed_until <= now.saturating_add(u64::from(gun.aim.duration) * SECOND)
            && (self.aimed_until == 0 || gun.aim.player || gun.aim.monster || gun.aim.npc)
            && self.target.map_or(true, |AimTarget::Resident(id)| {
                self.aimed_until > 0 && gun.aim.npc && id > 0
            })
    }
}

/// Read-only view of an actor's weapon. Both durations are in world moves.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MonsterGunStatus<'a> {
    pub attack: &'a str,
    pub weapon: &'a str,
    pub ammo: Option<&'a str>,
    pub shots: u32,
    pub cooldown: u64,
    pub aimed: u64,
    pub enabled: bool,
}

impl Monster<'_> {
    /// A side change invalidates the old firing solution. It does not
    /// refund an action or reset a disabled attack or its cooldown.
    pub(super) fn lose_gun_target(&mut self) {
        self.timers.guns.retain(|_, clock| {
            clock.aimed_until = 0;
            clock.target = None;
            *clock != GunClock::default()
        });
    }

    pub(in crate::world) fn gun_clock(&self, id: &str) -> GunClock {
        self.timers.guns.get(id).copied().unwrap_or_default()
    }
}

impl<'a> World<'a> {
    /// Enable firearm tactics only when creating a new campaign. The
    /// fingerprint covers the resolved modes, aim costs and ballistics.
    pub fn enable_monster_guns(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.weapon_attacks_enabled()
                && !self.monster_guns_enabled(),
            "monster guns require a new campaign with weapon attacks"
        );
        let data = self.map.catalog();
        let guns = if self.in_wave(crate::world::gates::COMBAT_GUN_PAYLOADS) {
            data.monster_gun_payloads()?
        } else {
            data.monster_guns()?
        };
        let mut hash = guns.rules;
        if self.in_wave(crate::world::gates::COMBAT_COVER_DAMAGE) {
            hash = data.cover_hash(hash)?;
        }
        if self.in_wave(crate::world::gates::COMBAT_GUN_TARGETS) {
            let mut extra = crate::fingerprint::Fingerprint::new();
            extra.record(&hash)?;
            for def in data.monster_definitions() {
                for gun in guns.for_kind(&def.id) {
                    if gun.aim.npc || gun.target_moving_vehicles {
                        extra.record(&(
                            &def.id,
                            &gun.id,
                            gun.aim.npc,
                            gun.target_moving_vehicles,
                        ))?;
                    }
                }
            }
            hash = extra.finish();
        }
        self.tactics.as_mut().expect("weapon attacks").gun_rules = Some(hash);
        Ok(())
    }

    pub fn monster_guns_enabled(&self) -> bool {
        self.tactics.as_ref().is_some_and(|t| t.gun_rules.is_some())
    }

    pub(super) fn firearms(&self, m: &Monster<'_>) -> &'a [Firearm] {
        if !self.monster_guns_enabled()
            || m.summon.is_some()
            || !m
                .definition
                .is_some_and(|d| !d.guns.is_empty() && !d.flags.contains("INTERIOR_AMMO"))
        {
            return &[];
        }
        let data = self.map.catalog();
        if self.in_wave(crate::world::gates::COMBAT_GUN_PAYLOADS) {
            return data
                .monster_gun_payloads()
                .expect("enabled gun payload catalog")
                .for_kind(m.kind.id());
        }
        data.monster_guns()
            .expect("enabled gun catalog")
            .for_kind(m.kind.id())
    }

    /// A visible enemy with a live firing solution. Hide the warning as
    /// soon as the survivor breaks line of sight or the weapon runs dry.
    pub fn gun_aiming_at_survivor(&self) -> Option<&Monster<'a>> {
        let now = self.elapsed_moves;
        if self.hp == 0 || !self.monster_guns_enabled() {
            return None;
        }
        self.zombies
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                !m.timers.guns.is_empty()
                    && !m.is_docile()
                    && m.webbed() == 0
                    && !m.timers.disarmed
                    && m.disabled_until() <= now
                    && m.attitude(self.player) == crate::MonsterAttitude::Attack
                    && self.can_see(m.position)
            })
            .find_map(|(index, m)| self.gun_threat(index, now).then_some(m))
    }

    /// Previewing a gun never chooses a victim or draws a random number.
    pub fn monster_gun_status(&self, m: &Monster<'_>) -> Vec<MonsterGunStatus<'a>> {
        let guns = self.firearms(m);
        if guns.is_empty() {
            return Vec::new();
        }
        let ammo = m.ammunition();
        guns.iter()
            .map(|gun| {
                let clock = m.gun_clock(&gun.id);
                let loaded = gun.loaded(&ammo);
                MonsterGunStatus {
                    attack: &gun.id,
                    weapon: &gun.weapon,
                    ammo: loaded.map(|(r, _)| r.id.as_str()),
                    shots: loaded.map_or(0, |(_, n)| n),
                    cooldown: clock.ready_at.saturating_sub(self.elapsed_moves),
                    aimed: clock.aimed_until.saturating_sub(self.elapsed_moves),
                    enabled: !clock.disabled,
                }
            })
            .collect()
    }

    pub(super) fn validate_gun_clocks(&self, m: &Monster<'_>, now: u64) -> Result<()> {
        let native = m.native.as_ref().filter(|n| n.kind() == m.kind.id());
        // A core caller may choose to import the actor without enabling
        // gun tactics. In that case only the untouched source clocks fit.
        if !self.monster_guns_enabled() {
            let kept = native.map_or_else(
                || m.timers.guns.is_empty(),
                |n| {
                    n.guns.len() == m.timers.guns.len()
                        && n.guns.iter().all(|(id, source)| {
                            let live = m.timers.guns.get(id);
                            live.is_some_and(|live| live.after_carriers(source, m.timers.held))
                        })
                },
            );
            ensure!(kept, "unexpected monster gun clocks");
            return Ok(());
        }
        for (id, clock) in &m.timers.guns {
            let gun = self
                .firearms(m)
                .iter()
                .find(|gun| gun.id == *id)
                .context("unknown saved monster gun")?;
            ensure!(
                *clock != GunClock::default()
                    && clock.valid(gun, now)
                    && (clock.target.is_none()
                        || self.in_wave(crate::world::gates::COMBAT_GUN_TARGETS))
                    && clock.disabled
                        == native
                            .and_then(|n| n.guns.get(id))
                            .is_some_and(|c| c.disabled),
                "invalid saved monster gun clock"
            );
        }
        if let Some(n) = native {
            for (id, clock) in &n.guns {
                let live = m.gun_clock(id);
                // The imported cooldown stood still inside a carrier.
                let ready_at = match clock.ready_at {
                    0 => 0,
                    end => end + m.timers.held,
                };
                ensure!(
                    (!clock.disabled || live.disabled)
                        && (ready_at <= now || live.ready_at == ready_at)
                        && (now > 0 || live == *clock),
                    "missing saved monster gun clock"
                );
            }
        }
        Ok(())
    }
}
