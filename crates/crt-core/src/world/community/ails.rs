//! Timed effects that a shot, a throw or a field leaves on a resident: BN's
//! `downed`, `stunned`, `poison`, `badpoison`, `paralyzepoison` and `sap`
//! (`Creature::deal_projectile_attack`, `map::creature_in_field`).
//!
//! A downed resident loses the turn, a stunned one steps in a random
//! direction, poison wounds now and then, and paralysis and sap slow them.
use super::features::{Feature, Turn};
use super::{Npc, World};
use crate::random::Random;
use crate::{world::gates, Direction, FieldKind, Point, MOVES_PER_TURN};
use anyhow::ensure;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const SECOND: u64 = MOVES_PER_TURN as u64;
/// The longest that any of these effects lasts, BN `max_duration` of 30 m.
const LIMIT: u64 = 1800;
/// BN `paralyzepoison` max_intensity.
const PARALYSIS_LIMIT: u8 = 20;

/// The effects that a resident can carry.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResidentAil {
    Downed,
    Stunned,
    Poison,
    BadPoison,
    Paralyzed,
    Sap,
    /// Held fast in sludge.
    Stuck,
    TearGas,
    Pollen,
    Migo,
    Zapped,
    /// Shaken up: slower, clumsy and unobservant.
    Dazed,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Row {
    until: u64,
    /// The intensity, which only paralysis raises.
    #[serde(default, skip_serializing_if = "is_zero")]
    level: u8,
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub(super) struct Ails(BTreeMap<ResidentAil, Row>);

pub(super) const AILS: Feature = Feature {
    name: "ails",
    wave: gates::SM_FIELD_CONTACT,
    check: Some(|case| {
        let now = case.world.elapsed_moves;
        let Some(Ails(rows)) = &case.npc.features.ails else {
            return Ok(());
        };
        ensure!(
            case.npc.alive()
                && !rows.is_empty()
                && rows.iter().all(|(&kind, row)| {
                    row.until > now
                        && row.until - now <= LIMIT * SECOND
                        && (kind != ResidentAil::Zapped || row.until - now <= 2 * SECOND)
                        && (row.level > 0) == (kind == ResidentAil::Paralyzed)
                        && row.level <= PARALYSIS_LIMIT
                }),
            "invalid effect on a resident"
        );
        Ok(())
    }),
    pass: |w, id, since| w.suffer_ails(id, since),
    act: |w, actor| w.act_downed(actor.id),
    ..Feature::NONE
};

impl Npc {
    fn ail(&self, kind: ResidentAil, now: u64) -> Option<(u64, u8)> {
        let row = self.features.ails.as_ref()?.0.get(&kind)?;
        (row.until > now).then(|| (row.until - now, row.level))
    }

    pub(super) fn zapped(&self, now: u64) -> bool {
        self.ail(ResidentAil::Zapped, now).is_some()
    }

    /// BN `dazed`: two points of dexterity and five of perception.
    pub(super) fn dazed(&self, now: u64) -> bool {
        self.ail(ResidentAil::Dazed, now).is_some()
    }

    /// The moves a second that paralysis, sap, shocks and fumes take.
    pub(super) fn ail_speed_penalty(&self, now: u64) -> u32 {
        let paralysis = self
            .ail(ResidentAil::Paralyzed, now)
            .map_or(0, |(_, level)| 5 * u32::from(level));
        let sap = self.ail(ResidentAil::Sap, now).map_or(0, |_| 25);
        let fumes = [ResidentAil::TearGas, ResidentAil::Pollen, ResidentAil::Migo]
            .into_iter()
            .filter(|&kind| self.ail(kind, now).is_some())
            .count() as u32;
        let daze = self.ail(ResidentAil::Dazed, now).map_or(0, |_| 3);
        paralysis + sap + daze + 10 * fumes + if self.zapped(now) { 1000 } else { 0 }
    }
}

impl World<'_> {
    /// The effects on a resident and the moves that each still lasts.
    pub fn resident_ails(&self, id: u32) -> BTreeMap<ResidentAil, u64> {
        let ails = self.npc(id).and_then(|n| n.features.ails.as_ref());
        ails.into_iter()
            .flat_map(|Ails(rows)| rows)
            .filter_map(|(&kind, row)| {
                let left = row.until.checked_sub(self.elapsed_moves)?;
                (left > 0).then_some((kind, left))
            })
            .collect()
    }

    /// BN `add_effect` on a resident: another dose adds its time, and each
    /// dose of paralysis also raises the intensity.
    pub(in crate::world) fn afflict_resident(&mut self, id: u32, kind: ResidentAil, seconds: u32) {
        if seconds == 0
            || !self.in_wave(gates::SM_FIELD_CONTACT)
            || self.is_hallu_npc_id(id)
            || !self.npc(id).is_some_and(Npc::alive)
        {
            return;
        }
        let now = self.elapsed_moves;
        let rows = &mut self
            .npc_mut(id)
            .features
            .ails
            .get_or_insert_with(Ails::default)
            .0;
        let row = rows.entry(kind).or_default();
        if kind == ResidentAil::Zapped {
            // BN zapped lasts at most two turns. Each later dose adds 20%.
            let more = if row.until > now {
                seconds / 5
            } else {
                seconds
            };
            row.until = row
                .until
                .max(now)
                .saturating_add(u64::from(more) * SECOND)
                .min(now.saturating_add(2 * SECOND));
            return;
        }
        if kind == ResidentAil::Paralyzed {
            let held = if row.until > now { row.level } else { 0 };
            row.level = (held + 1).min(PARALYSIS_LIMIT);
        }
        row.until = row
            .until
            .max(now)
            .saturating_add(u64::from(seconds) * SECOND)
            .min(now.saturating_add(LIMIT * SECOND));
    }

    /// One roll for a resident in one second, apart from all other dice.
    fn ail_rolls(&self, id: u32, second: u64, kind: ResidentAil) -> Random {
        let actor = u64::from(id) << 8 | kind as u64;
        if self.environment.is_some() {
            self.field_rolls(second, FieldKind::Smoke, !actor)
        } else {
            let mut rng = Random(self.combat.0 ^ 0x6169_6c73_5f72_6e67 ^ kind as u64);
            Random(Random(rng.next() ^ second).next() ^ !actor)
        }
    }

    /// Poison wounds in each second that passed, then ended effects go.
    fn suffer_ails(&mut self, id: u32, since: u64) {
        let Some(Ails(rows)) = self.npc(id).and_then(|n| n.features.ails.as_ref()) else {
            return;
        };
        let rows = rows.clone();
        for second in since / SECOND + 1..=self.elapsed_moves / SECOND {
            // BN hurt_chance and hurt_min to hurt_max.
            for (kind, odds, high) in [
                (ResidentAil::Poison, 90, 1),
                (ResidentAil::BadPoison, 60, 2),
            ] {
                if !self.npc(id).is_some_and(Npc::alive) {
                    break;
                }
                if rows.get(&kind).is_some_and(|r| r.until >= second * SECOND) {
                    let mut rng = self.ail_rolls(id, second, kind);
                    if rng.below(odds) == 0 {
                        let harm = 1 + rng.below(high) as u16;
                        self.hurt_npc(id, harm);
                    }
                }
            }
        }
        self.prune_expired_ails(id);
    }

    pub(super) fn prune_expired_ails(&mut self, id: u32) {
        let now = self.elapsed_moves;
        let npc = self.npc_mut(id);
        let dead = !npc.alive();
        let Some(Ails(rows)) = &mut npc.features.ails else {
            return;
        };
        rows.retain(|_, row| !dead && row.until > now);
        if rows.is_empty() {
            npc.features.ails = None;
        }
    }

    /// A downed resident spends the turn on the ground.
    fn act_downed(&mut self, id: u32) -> Option<Turn> {
        let npc = self.npc(id)?;
        npc.ail(ResidentAil::Downed, self.elapsed_moves)
            .or_else(|| npc.ail(ResidentAil::Stuck, self.elapsed_moves))?;
        self.npc_mut(id).moves = 0;
        Some(Turn::Done)
    }

    /// BN `npc::move_to`: a stunned resident goes to a random square beside
    /// them, or stands where the square they drew is their own.
    pub(super) fn resident_stumble(&mut self, id: u32, from: Point, step: Point) -> Point {
        let now = self.elapsed_moves;
        if !self
            .npc(id)
            .is_some_and(|n| n.ail(ResidentAil::Stunned, now).is_some())
        {
            return step;
        }
        let mut rng = self.ail_rolls(id, now / SECOND, ResidentAil::Stunned);
        match rng.below(9) {
            8 => from,
            n => from.neighbor(Direction::ALL[n as usize]).unwrap_or(from),
        }
    }
}
