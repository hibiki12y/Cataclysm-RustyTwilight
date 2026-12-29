//! BN's three aim-and-fire choices stop at different recoil thresholds.
//! Recheck the actual creature, weapon, range and ammunition after each turn.
#[cfg(test)]
mod tests;

use super::{Action, Outcome, Point, World, MAX_RECOIL};
use crate::{BodyPart, GunStats, MonsterAttitude, MOVES_PER_TURN};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShotAim {
    Regular,
    Careful,
    Precise,
}

pub(super) struct AimGoal {
    pub moves: u32,
    pub stop: f64,
    pub cap: f64,
    pub penalty: f64,
}

/// BN removes duplicate thresholds before assigning the three keys.
fn thresholds(sight: f64) -> impl Iterator<Item = (ShotAim, f64)> {
    let span = MAX_RECOIL - sight;
    let mut stops = vec![
        (sight + span / 10.).trunc(),
        (sight + span / 20.).trunc(),
        sight,
    ];
    stops.dedup();
    [ShotAim::Regular, ShotAim::Careful, ShotAim::Precise]
        .into_iter()
        .zip(stops)
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Monster(u64),
    Resident(u32),
    Square(Point),
}

impl World<'_> {
    pub(super) fn square_aim_cap(&self, target: Point) -> f64 {
        let distance = f64::from(self.distance_to(self.player, target));
        1.0_f64.atan2(distance).to_degrees() * 60.
    }

    fn aimed_sight_penalty(&self) -> f64 {
        let perception = f64::from(20_u8.saturating_sub(self.perception())) * 1.2;
        perception.trunc() + f64::from(self.clothing_encumbrance(BodyPart::Eyes) / 2)
    }

    /// An auxiliary barrel currently has no independent sight model.
    fn aimed_gun(&self) -> Option<std::borrow::Cow<'_, GunStats>> {
        let id = self.firing_weapon_id()?;
        if !self.ranged_enabled() || self.hp == 0 || self.selected_auxiliary(id).is_some() {
            return None;
        }
        self.firing_gun(id)
    }

    /// Actions registered by the targeting UI, independent of cursor range.
    pub fn shot_aims(&self) -> Vec<ShotAim> {
        let Some(gun) = self.aimed_gun() else {
            return Vec::new();
        };
        thresholds(f64::from(gun.sight_dispersion) + self.aimed_sight_penalty())
            .map(|(aim, _)| aim)
            .collect()
    }

    /// Switching ammunition in the sight opens the carried-arrow picker.
    pub fn can_switch_aim_ammo(&self) -> bool {
        self.weapon_instance().is_some() && self.aimed_gun().is_some_and(|g| g.reload_and_shoot)
    }

    fn aim_focus(&self, at: Point) -> Focus {
        if let Some(m) = self
            .monsters()
            .iter()
            .find(|m| m.hp > 0 && m.position == at && self.can_see_monster(m))
        {
            return Focus::Monster(self.monster_row_id(m));
        }
        if let Some(n) = self.npc_at(at).filter(|_| self.can_see(at)) {
            return Focus::Resident(n.id);
        }
        Focus::Square(at)
    }

    /// A replacement creature on the old square is never the selected one.
    fn follow_aim(&self, focus: Focus) -> Option<Point> {
        let at = match focus {
            Focus::Monster(id) => self.monster_position(id)?,
            Focus::Resident(id) => self.npc(id)?.position,
            Focus::Square(at) => at,
        };
        (self.aim_focus(at) == focus).then_some(at)
    }

    /// The visible resident who would take offense at a deliberate shot,
    /// even on a miss. Use the same line-of-fire and passenger rules as fire.
    pub fn non_enemy_target(&self, target: Point) -> Option<u32> {
        let id = self.aimed_resident(target).ok()??;
        (!self.npc(id)?.hostile).then_some(id)
    }

    /// Consent covers the selected resident only. A bystander entering the
    /// line of fire while the survivor aims must still stop the shot.
    fn friend_in_sights(&self, target: Point, confirmed: Option<u32>) -> bool {
        self.shot_path(target).into_iter().any(|at| {
            self.npc_at(at)
                .is_some_and(|n| !n.hostile && Some(n.id) != confirmed && self.can_see(at))
                || self.monsters().iter().any(|m| {
                    m.hp > 0
                        && m.position == at
                        && m.attitude(self.player) == MonsterAttitude::Friend
                        && self.can_see_monster(m)
                })
        })
    }

    /// Spend only the aim moves needed before the ordinary shot. Monsters
    /// can move or interrupt between turns. BN bounds re-entry to ten turns.
    pub(in crate::world) fn aim_and_fire(
        &mut self,
        mut target: Point,
        aim: ShotAim,
        confirmed: Option<u32>,
    ) -> Outcome {
        let focus = self.aim_focus(target);
        if let Some(id) = confirmed {
            if focus != Focus::Resident(id) || self.non_enemy_target(target) != Some(id) {
                return Outcome::Blocked;
            }
        }
        let weapon = self.firing_weapon_id();
        let origin = self.player;
        for turn in 0..=10 {
            let shot = match self.shot(target) {
                Ok(shot) => shot,
                Err(reason) => return if turn == 0 { reason } else { Outcome::Aimed },
            };
            let Some(gun) = self.aimed_gun() else {
                return Outcome::Blocked;
            };
            let penalty = self.aimed_sight_penalty();
            let sight = f64::from(gun.sight_dispersion) + penalty;
            let Some((_, threshold)) = thresholds(sight).find(|&(mode, _)| mode == aim) else {
                return Outcome::Blocked;
            };
            if self.friend_in_sights(target, confirmed) {
                return if turn == 0 {
                    Outcome::Blocked
                } else {
                    Outcome::Aimed
                };
            }
            let cap = if matches!(focus, Focus::Square(_)) {
                self.square_aim_cap(target)
            } else {
                0.
            };
            let stop = threshold.max(sight + cap);
            if shot.start_recoil <= stop {
                return self.apply_action(Action::Shoot(target), true);
            }
            let left = MOVES_PER_TURN - (self.elapsed_moves % u64::from(MOVES_PER_TURN)) as u32;
            let load = self.load();
            let speed = self.speed_with_load(load);
            let moves = (left.saturating_mul(speed) / MOVES_PER_TURN).max(1);
            let item = self.wielded_ranged().expect("validated shot").weapon;
            let (used, recoil) = self.aim_toward(
                shot.start_recoil,
                &gun,
                item,
                AimGoal {
                    moves,
                    stop,
                    cap,
                    penalty,
                },
            );
            if used == 0 {
                return if turn == 0 {
                    Outcome::Blocked
                } else {
                    Outcome::Aimed
                };
            }
            let state = self.ranged_state();
            state.aim = Some(target);
            state.recoil = recoil;
            let elapsed = crate::world::movement::elapsed_at_speed(used, speed);
            self.advance_clock(Outcome::Aimed, used, elapsed, load);
            if self.hp == 0
                || self.player != origin
                || self.firing_weapon_id() != weapon
                || self.aim_target() != Some(target)
            {
                break;
            }
            let Some(next) = self.follow_aim(focus) else {
                break;
            };
            // BN's last_target follows the same creature as it moves.
            self.ranged_state().aim = Some(next);
            target = next;
        }
        Outcome::Aimed
    }
}
