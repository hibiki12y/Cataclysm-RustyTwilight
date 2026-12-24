//! Social robot attacks (`gates::ROBOT_SOCIAL`, BN `src/monattack.cpp`:
//! `parrot`, `parrot_at_danger`, and `photograph`).
//!
//! - `PARROT` / `PARROT_AT_DANGER`: emit a line from `speech` data as sound
//!   (alerting nearby monsters); `PARROT_AT_DANGER` speaks only when an enemy
//!   is visible.
//! - `PHOTOGRAPH`: verifies police identity badges (`PROF_POLICE` +
//!   `badge_deputy`, `PROF_PD_DET` + `badge_detective`, `PROF_SWAT` +
//!   `badge_swat`, `PROF_CYBERCO` + `badge_cybercop`) and otherwise schedules
//!   a W21 `TimedEventKind::RobotAttack` dispatch at most once.

use super::super::{gates, timed_events::TimedEventKind, World};
use crate::{random::Random, Point};
use anyhow::{ensure, Context, Result};

/// Visual range in which an eyebot can photograph the survivor
/// (BN `src/monattack.cpp:3436`).
const EYEBOT_RANGE: u16 = 6;
/// Alert sound volume emitted when an eyebot snaps a photograph
/// (BN `src/monattack.cpp:3566`).
const PHOTO_VOLUME: u8 = 80;
/// Delay in seconds before police backup arrives after a photograph.
const PHOTO_DISPATCH_SECONDS: u32 = 30;

/// BN police badge verification pairs `(trait_id, worn_badge_item_id)`
/// (BN `src/monattack.cpp:3448-3515`).
const OFFICER_BADGES: [(&str, &str); 4] = [
    ("PROF_POLICE", "badge_deputy"),
    ("PROF_PD_DET", "badge_detective"),
    ("PROF_SWAT", "badge_swat"),
    ("PROF_CYBERCO", "badge_cybercop"),
];

/// A spoken line emitted by `PARROT` or `PARROT_AT_DANGER`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpeechLine {
    pub text: String,
    pub volume: u8,
}

/// Outcome of an eyebot `PHOTOGRAPH` attack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PhotoOutcome {
    Ignored,
    OfficerAcknowledged,
    Dispatched,
}

fn distance(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl World<'_> {
    /// Whether the social robot attack rules apply in this campaign.
    pub(in crate::world) fn robot_social_enabled(&self) -> bool {
        self.in_wave(gates::ROBOT_SOCIAL)
    }

    /// Whether the survivor carries a matching police trait and worn badge
    /// (BN `src/monattack.cpp:3448-3515`).
    fn verified_officer(&self) -> bool {
        OFFICER_BADGES.iter().any(|&(trait_id, badge_id)| {
            self.has_mutation(trait_id)
                && self
                    .worn_armor_ids()
                    .filter_map(|id| self.instance(id))
                    .any(|it| self.item_id(it.kind) == badge_id)
        })
    }

    /// Trigger `PARROT` (when `at_danger_only == false`) or `PARROT_AT_DANGER`
    /// (when `at_danger_only == true`) for monster `index`.
    ///
    /// Emits the spoken line's volume as sound at the monster's position so
    /// nearby hearing monsters can react. Returns `Ok(None)` when silenced,
    /// when no speech line exists for the species, or when `at_danger_only`
    /// is true and no enemy is visible.
    pub fn monster_parrot(
        &mut self,
        index: usize,
        at_danger_only: bool,
    ) -> Result<Option<SpeechLine>> {
        ensure!(self.robot_social_enabled(), "robot social rules disabled");
        let (pos, kind, slot, visible) = {
            let actor = self.zombies.get(index).context("unknown monster")?;
            let seen = distance(actor.position, self.player) <= 20
                && self.map.sees(actor.position, self.player);
            (
                actor.position,
                actor.kind.id().to_owned(),
                actor.spawn_index,
                seen,
            )
        };
        if at_danger_only && !visible {
            return Ok(None);
        }
        let lines = self.map.catalog().speech_for(&kind);
        if lines.is_empty() {
            return Ok(None);
        }
        let mut rng = Random(self.elapsed_moves ^ (slot as u64).rotate_left(16) ^ 0x7061_7272_6f74);
        let (text, volume) = lines[rng.below(lines.len() as u64) as usize].clone();
        if volume > 0 {
            self.noise(pos, volume, self.elapsed_moves);
        }
        Ok(Some(SpeechLine { text, volume }))
    }

    /// Trigger `PHOTOGRAPH` for monster `index`.
    ///
    /// Checks `POLICE_EYEBOT` flag, visual range `6`, and matching police
    /// identity badges. If not an authorized officer and no `RobotAttack`
    /// event is already queued, emits volume-80 alert noise and schedules
    /// `TimedEventKind::RobotAttack` **once**.
    pub fn monster_photograph(&mut self, index: usize) -> Result<PhotoOutcome> {
        ensure!(self.robot_social_enabled(), "robot social rules disabled");
        let (pos, is_eyebot, in_range, friendly) = {
            let actor = self.zombies.get(index).context("unknown monster")?;
            let is_eyebot = actor
                .definition
                .is_some_and(|d| d.flags.contains("POLICE_EYEBOT"));
            let in_range = distance(actor.position, self.player) <= EYEBOT_RANGE
                && self.map.sees(actor.position, self.player);
            (
                actor.position,
                is_eyebot,
                in_range,
                actor.on_survivors_side(),
            )
        };
        if friendly || !is_eyebot || !in_range {
            return Ok(PhotoOutcome::Ignored);
        }
        if self.verified_officer() {
            return Ok(PhotoOutcome::OfficerAcknowledged);
        }
        if self.event_queued(TimedEventKind::RobotAttack) {
            return Ok(PhotoOutcome::Ignored);
        }
        self.noise(pos, PHOTO_VOLUME, self.elapsed_moves);
        if self.lifecycle.is_some() {
            self.schedule_event(TimedEventKind::RobotAttack, PHOTO_DISPATCH_SECONDS)?;
        }
        Ok(PhotoOutcome::Dispatched)
    }
}
