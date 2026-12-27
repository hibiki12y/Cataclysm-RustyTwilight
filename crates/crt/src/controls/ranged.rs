//! Moving the cursor is free. Only an aim, shot, or throw advances the
//! simulation. The checkpoint stores the cursor separately from paid actions.
#[cfg(test)]
mod tests;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Action, Direction, Point, ShotAim, World};

use super::{direction_for_key, step_key, Mode, Session};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AimCursor {
    pub target: Point,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thrown: Option<u64>,
}

/// Target order must not depend on a terminal's viewport. Restrict automatic
/// selection to visible monsters and break distance ties in map order.
fn targets(world: &World) -> Vec<Point> {
    let here = world.player();
    let mut targets: Vec<_> = world
        .monsters()
        .iter()
        .filter(|monster| {
            world.can_see_monster(monster)
                && (!world.native_companions_enabled() || monster.position != here)
        })
        .map(|monster| monster.position)
        .collect();
    targets.sort_unstable_by_key(|point| {
        let dx = u64::from(point.x.abs_diff(here.x));
        let dy = u64::from(point.y.abs_diff(here.y));
        (dx * dx + dy * dy, point.y, point.x)
    });
    targets
}

impl AimCursor {
    fn initial(world: &World, thrown: Option<u64>) -> Self {
        let previous = world.aim_target().filter(|_| thrown.is_none());
        let target = previous
            .or_else(|| targets(world).first().copied())
            .unwrap_or_else(|| world.player());
        Self { target, thrown }
    }

    /// Out-of-range squares are valid cursor positions. Only the committed
    /// shot has to be in range, and an inspected gun may still need reloading.
    pub fn valid(&self, world: &World) -> bool {
        world.ranged_enabled()
            && world.map().at(self.target).is_some()
            && self.thrown.map_or(true, |id| world.can_throw(id))
    }

    fn cycle(&mut self, world: &World, previous: bool) {
        let visible = targets(world);
        if visible.is_empty() {
            return;
        }
        let index = visible.iter().position(|&point| point == self.target);
        let next = match (index, previous) {
            (None | Some(0), true) => visible.len() - 1,
            (Some(index), true) => index - 1,
            (None, false) => 0,
            (Some(index), false) => (index + 1) % visible.len(),
        };
        self.target = visible[next];
    }

    /// Encode the final destination using the same eight directions accepted
    /// in play. Detours, target cycling and terminal resizes leave no history.
    pub(super) fn write_selection(&self, world: &World, commands: &mut String) {
        if let Some(id) = self.thrown {
            commands.push_str(&format!(";{id}@"));
        } else {
            commands.push('*');
        }
        let mut from = Self::initial(world, self.thrown).target;
        if from == self.target {
            return;
        }
        for next in from.line_to(self.target) {
            let direction = Direction::ALL
                .into_iter()
                .find(|&dir| from.neighbor(dir) == Some(next))
                .expect("adjacent cursor steps");
            commands.push(step_key(direction));
            from = next;
        }
    }
}

impl Session<'_> {
    pub(super) fn begin_aim(&mut self, thrown: Option<u64>) -> Result<()> {
        ensure!(
            self.mission.world.ranged_enabled(),
            "ranged controls are disabled"
        );
        if !self.mission.phase.finished() {
            let cursor = AimCursor::initial(&self.mission.world, thrown);
            ensure!(cursor.valid(&self.mission.world), "select a carried item");
            self.cancel();
            self.mode = Mode::Aim;
            self.aim = Some(cursor);
        }
        Ok(())
    }

    pub(super) fn aim_key(&mut self, key: char) -> Result<()> {
        let mut cursor = self.aim.context("missing aiming cursor")?;
        let world = &self.mission.world;
        match key {
            '*' => {
                self.cancel();
                return Ok(());
            }
            '[' | ']' => cursor.cycle(world, key == '['),
            '0' if self.mission.scenario_world() => cursor.target = world.player(),
            'm' if cursor.thrown.is_none() => {
                self.mission.world.cycle_fire_mode()?;
                // Selection is free. Record it independently of the live
                // cursor so replay resumes movement before the next action.
                self.legacy_pickup = None;
                self.commands.truncate(self.committed);
                self.commands.push_str("*m*");
                self.commit_setting();
                let mode_label = self
                    .mission
                    .world
                    .firing_weapon_id()
                    .and_then(|id| self.mission.world.fire_mode(id))
                    .unwrap_or("default");
                self.notice = Some(super::Notice::Kept(crate::messages::Message::new(
                    crate::view::marks::Tone::Good,
                    &format!("사격 방식: {mode_label}"),
                    &format!("Fire mode: {mode_label}"),
                )));
            }
            'o' if cursor.thrown.is_none() && world.can_switch_aim_ammo() => {
                return self.open_panel(super::bn::AMMO.id);
            }
            // Old replays use 'a' to move west. The BN browser sends 'z'
            // for regular aim and a direct key command for precise aim.
            'z' | 'c' | 'p' if cursor.thrown.is_none() => {
                let aim = match key {
                    'z' => ShotAim::Regular,
                    'c' => ShotAim::Careful,
                    _ => ShotAim::Precise,
                };
                ensure!(world.shot_aims().contains(&aim), "unavailable aiming mode");
                ensure!(
                    world.shot_preview(cursor.target).is_ok(),
                    "cannot fire at that square"
                );
                self.act(
                    key,
                    Action::AimedShot {
                        target: cursor.target,
                        aim,
                    },
                );
                return Ok(());
            }
            ':' | '-' if cursor.thrown.is_none() => {
                self.act(
                    key,
                    if key == ':' {
                        Action::Reload
                    } else {
                        Action::Unload
                    },
                );
                return Ok(());
            }
            '+' if cursor.thrown.is_none() => {
                self.act('+', Action::Aim(cursor.target));
                if self.mission.phase.finished() {
                    return Ok(());
                }
                self.mode = Mode::Aim;
            }
            '.' => {
                let action = if let Some(id) = cursor.thrown {
                    Action::Throw {
                        id,
                        target: cursor.target,
                    }
                } else {
                    Action::Shoot(cursor.target)
                };
                self.act('.', action);
                return Ok(());
            }
            _ => {
                let Some(direction) = direction_for_key(key) else {
                    bail!("move the cursor, use [ or ], confirm with . or cancel with *");
                };
                let next = cursor
                    .target
                    .neighbor(direction)
                    .filter(|&next| world.map().at(next).is_some())
                    .context("target outside the map")?;
                cursor.target = next;
            }
        }
        self.aim = Some(cursor);
        Ok(())
    }
}
