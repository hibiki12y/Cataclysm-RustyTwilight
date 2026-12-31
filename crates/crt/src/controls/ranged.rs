//! Moving the cursor is free. Only an aim, shot, or throw advances the
//! simulation. The checkpoint stores the cursor separately from paid actions.
#[cfg(test)]
mod tests;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    gates::COMBAT_LINE_OF_FIRE, Action, Direction, Monster, MonsterAttitude, Outcome, Point,
    ShotAim, World,
};

use super::{direction_for_key, step_key, Mode, Session};
use crate::{client::Attack, messages::Message, view::marks::Tone};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AimCursor {
    pub target: Point,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thrown: Option<u64>,
    /// The square is for the long weapon in the hands.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reach: bool,
}

fn attitude(monster: &Monster<'_>, here: Point) -> MonsterAttitude {
    if monster.bn_friendly() {
        MonsterAttitude::Friend
    } else {
        monster.attitude(here)
    }
}

/// The cursor itself can point at any square. Remember who was there across
/// a paid aim so a new occupant or a change of sides needs a fresh selection.
#[derive(PartialEq)]
enum Subject {
    Monster { id: u64, friendly: bool },
    Resident { id: u32, hostile: bool },
}

fn subject(world: &World, at: Point) -> Option<Subject> {
    world.scenario_origin()?;
    if let Some(m) = world
        .monsters()
        .iter()
        .find(|m| m.position == at && m.hp > 0 && world.can_see_monster(m))
    {
        return Some(Subject::Monster {
            id: world.monster_row_id(m),
            friendly: attitude(m, world.player()) == MonsterAttitude::Friend,
        });
    }
    let npc = world.npc_at(at).filter(|_| world.can_see(at))?;
    Some(Subject::Resident {
        id: npc.id,
        hostile: npc.hostile,
    })
}

/// BN prefers hostiles over neutral wildlife. Keep the original distance
/// order outside scenarios because replay directions use this starting point.
fn targets(world: &World, cursor: AimCursor) -> Vec<Point> {
    let AimCursor { thrown, reach, .. } = cursor;
    let here = world.player();
    let scenario = world.scenario_origin().is_some();
    let skip_mount = scenario || world.native_companions_enabled();
    let mut targets: Vec<_> = world
        .monsters()
        .iter()
        .filter(|m| !skip_mount || m.position != here)
        .filter(|m| world.can_see_monster(m))
        .filter_map(|m| {
            if !scenario {
                return Some((m.position, false));
            }
            let stance = attitude(m, here);
            (m.hp > 0 && stance != MonsterAttitude::Friend)
                .then_some((m.position, stance == MonsterAttitude::Attack))
        })
        .collect();
    // Residents can only take projectile hits with line-of-fire rules. Use
    // the same live resident as the HUD, never one parked on another map.
    if scenario && world.in_wave(COMBAT_LINE_OF_FIRE) {
        for npc in world
            .npcs()
            .filter(|n| n.hostile && n.alive() && n.zone == world.active_zone())
        {
            let at = npc.position;
            if at != here
                && !world.is_hallu_npc(npc.id)
                && world.npc_at(at).is_some_and(|n| n.id == npc.id)
                && world.can_see(at)
                && !world.monsters().iter().any(|m| m.position == at)
                && (reach
                    || match thrown {
                        Some(id) => world.throw_preview(id, at).is_ok(),
                        None => world.shot_preview(at).is_ok(),
                    } && world.shot_path(at).last() == Some(&at))
            {
                targets.push((at, true));
            }
        }
    }
    if reach {
        targets.retain(|&(at, _)| world.weapon_reaches(at) && world.reach_line(at).stop.is_none());
    } else if scenario {
        // Keep auto-targeting inside weapon/throw range (#389).
        targets.retain(|&(at, _)| match thrown {
            Some(id) => !matches!(
                world.throw_preview(id, at),
                Err(Outcome::OutOfRange | Outcome::TooHeavy | Outcome::CannotThrow)
            ),
            None => !matches!(world.shot_preview(at), Err(Outcome::OutOfRange)),
        });
    }
    targets.sort_unstable_by_key(|&(point, hostile)| {
        let dx = u64::from(point.x.abs_diff(here.x));
        let dy = u64::from(point.y.abs_diff(here.y));
        (!hostile, dx * dx + dy * dy, point.y, point.x)
    });
    targets.into_iter().map(|(at, _)| at).collect()
}

impl AimCursor {
    fn initial(world: &World, thrown: Option<u64>, reach: bool) -> Self {
        let mut cursor = Self {
            target: world.player(),
            thrown,
            reach,
        };
        let visible = targets(world, cursor);
        let previous = world.aim_target().filter(|at| {
            thrown.is_none()
                && !reach
                && (world.scenario_origin().is_none() || visible.contains(at))
        });
        if let Some(at) = previous.or_else(|| visible.first().copied()) {
            cursor.target = at;
        }
        cursor
    }

    /// Out-of-range squares are valid cursor positions. Only the committed
    /// shot has to be in range, and an inspected gun may still need reloading.
    pub fn valid(&self, world: &World) -> bool {
        world.ranged_enabled()
            && world.map().at(self.target).is_some()
            && self.thrown.map_or(true, |id| world.can_throw(id))
            && (!self.reach || self.thrown.is_none() && world.reaches_squares())
    }

    /// The BN browser sends 'z' for regular aim because old replays use
    /// 'a' to move west. Throwing has no aim-and-fire choices.
    fn shot_aim(self, key: char) -> Option<ShotAim> {
        if self.reach {
            return None;
        }
        match (self.thrown, key) {
            (None, 'z') => Some(ShotAim::Regular),
            (None, 'c') => Some(ShotAim::Careful),
            (None, 'p') => Some(ShotAim::Precise),
            _ => None,
        }
    }

    /// The gun in the hands is what the cursor aims.
    pub fn shoots(self) -> bool {
        self.thrown.is_none() && !self.reach
    }

    /// A visible enemy stands on the square.
    pub(super) fn at_enemy(self, world: &World) -> bool {
        match subject(world, self.target) {
            Some(Subject::Monster { .. }) => world.monsters().iter().any(|m| {
                m.position == self.target && attitude(m, world.player()) == MonsterAttitude::Attack
            }),
            Some(Subject::Resident { hostile, .. }) => hostile,
            None => false,
        }
    }

    fn cycle(&mut self, world: &World, previous: bool) {
        let visible = targets(world, *self);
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
            commands.push(if self.reach { '/' } else { '*' });
        }
        let mut from = Self::initial(world, self.thrown, self.reach).target;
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
    /// V may aim at the named creature, including a manually chosen friend.
    /// Recheck the live occupant and the weapon, without borrowing a parked
    /// creature's local coordinates or cycling to a different target.
    pub(super) fn nearby_aim_target(&self, row: u64) -> Option<Point> {
        use super::look::{place, Key};

        let world = &self.mission.world;
        let key = Key::read(row)?;
        let at = place(world, key)?;
        match (key, subject(world, at)?) {
            (Key::Monster(expected), Subject::Monster { id, .. }) if id == expected => {}
            (Key::Npc(expected), Subject::Resident { id, .. })
                if id == expected
                    && world.in_wave(COMBAT_LINE_OF_FIRE)
                    && !world.is_hallu_npc(id) => {}
            _ => return None,
        }
        world.shot_preview(at).ok()?;
        Some(at)
    }

    pub(crate) fn begin_aim(&mut self, thrown: Option<u64>) -> Result<()> {
        ensure!(
            self.mission.world.ranged_enabled(),
            "ranged controls are disabled"
        );
        self.point_at(thrown, false)
    }

    /// BN `target_handler::mode_reach`.
    pub(super) fn begin_reach(&mut self) -> Result<()> {
        self.point_at(None, true)
    }

    fn point_at(&mut self, thrown: Option<u64>, reach: bool) -> Result<()> {
        if !self.mission.phase.finished() {
            let cursor = AimCursor::initial(&self.mission.world, thrown, reach);
            ensure!(cursor.valid(&self.mission.world), "select a carried item");
            self.cancel();
            self.mode = Mode::Aim;
            self.aim = Some(cursor);
        }
        Ok(())
    }

    /// Why a live trigger press does nothing: the square is too far away. A
    /// recorded one still closes the sight.
    pub(crate) fn sight_refusal(&self, key: char) -> Option<Message> {
        let cursor = self.aim.filter(|_| self.mode == Mode::Aim && key == '.')?;
        let world = &self.mission.world;
        let preview = match cursor.thrown {
            Some(id) => world.throw_preview(id, cursor.target),
            None => world.shot_preview(cursor.target),
        };
        matches!(preview, Err(Outcome::OutOfRange)).then(|| {
            Message::new(
                Tone::Warn,
                "사거리 안의 다른 칸을 고르세요.",
                "Choose another square in range.",
            )
        })
    }

    /// Only a live trigger press asks for consent. Cursor movement, paid
    /// aim and replay must not ask or consume the next key as an answer.
    pub(crate) fn attack_warning(&self, key: char) -> Option<Attack> {
        // Session::dispatch_key folds raw client keys before aiming.
        let key = key.to_ascii_lowercase();
        let world = &self.mission.world;
        let target = match self.mode {
            Mode::Aim => {
                let cursor = self.aim?;
                if key != '.' {
                    let aim = cursor.shot_aim(key)?;
                    if !world.shot_aims().contains(&aim) {
                        return None;
                    }
                }
                if cursor.reach {
                    world.weapon_reaches(cursor.target).then_some(())?;
                } else {
                    match cursor.thrown {
                        Some(id) => world.throw_preview(id, cursor.target),
                        None => world.shot_preview(cursor.target),
                    }
                    .ok()?;
                }
                cursor.target
            }
            Mode::Panel if key == '.' => {
                let aim = self.turret_aim()?;
                aim.turrets
                    .iter()
                    .any(|&at| world.turret_preview(at, aim.target).is_ok())
                    .then_some(aim.target)?
            }
            Mode::Powers if key == '.' && self.powers.gun_aims(world) => {
                self.powers.bionic_target(world)?
            }
            Mode::Powers if key == '.' => {
                let target = self.powers.barb_target(world)?;
                world.barbs_reach(target).then_some(target)?
            }
            _ => return None,
        };
        Some(Attack {
            key,
            resident: world.non_enemy_target(target)?,
            target,
        })
    }

    /// Only a live yes or a recorded ! followed by an aimed shot enters
    /// here. Plain sight keys retain their original friendly-fire guard.
    pub(crate) fn confirmed_aimed_shot(&mut self, key: char) -> Result<()> {
        let aim = self
            .aim
            .and_then(|cursor| cursor.shot_aim(key))
            .context("expected an aimed shot")?;
        let attack = self
            .attack_warning(key)
            .context("expected a non-hostile target")?;
        self.notice = None;
        self.act(
            key,
            Action::AimedShotAtResident {
                target: attack.target,
                aim,
                resident: attack.resident,
            },
        );
        self.settle()?;
        Ok(())
    }

    pub(super) fn aim_key(&mut self, key: char) -> Result<()> {
        let mut cursor = self.aim.context("missing aiming cursor")?;
        let world = &self.mission.world;
        if let Some(aim) = cursor.shot_aim(key) {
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
        match key {
            '*' => {
                self.cancel();
                return Ok(());
            }
            '[' | ']' => cursor.cycle(world, key == '['),
            '0' if self.mission.scenario_world() => cursor.target = world.player(),
            'm' if cursor.shoots() => {
                self.mission.world.cycle_fire_mode()?;
                // Selection is free. Record it independently of the live
                // cursor so replay resumes movement before the next action.
                self.legacy_pickup = None;
                self.commands.truncate(self.committed);
                self.commands.push_str("*m*");
                self.commit_setting();
                let world = &self.mission.world;
                let (ko_label, en_label) = match world
                    .firing_weapon_id()
                    .and_then(|id| world.selected_auxiliary(id))
                {
                    Some(aux) => (
                        crate::view::Language::Ko
                            .item_name_of(world, aux.kind)
                            .to_owned(),
                        crate::view::Language::En
                            .item_name_of(world, aux.kind)
                            .to_owned(),
                    ),
                    None => {
                        let mode_label = world
                            .firing_weapon_id()
                            .and_then(|id| world.fire_mode(id))
                            .unwrap_or("DEFAULT");
                        (
                            crate::view::snapshot::fire_mode_label(
                                crate::view::Language::Ko,
                                mode_label,
                            )
                            .to_owned(),
                            mode_label.to_owned(),
                        )
                    }
                };
                self.notice = Some(super::Notice::Kept(crate::messages::Message::new(
                    crate::view::marks::Tone::Good,
                    &format!("사격 방식: {ko_label}"),
                    &format!("Fire mode: {en_label}"),
                )));
            }
            'o' if cursor.shoots() && world.can_switch_aim_ammo() => {
                return self.open_panel(super::bn::AMMO.id);
            }
            ':' | '-' if cursor.shoots() => {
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
            '+' if cursor.shoots() => {
                let before = subject(world, cursor.target);
                self.act('+', Action::Aim(cursor.target));
                if self.mission.phase.finished() {
                    return Ok(());
                }
                if before != subject(&self.mission.world, cursor.target) {
                    cursor.target = self.mission.world.player();
                }
                self.mode = Mode::Aim;
            }
            '.' => {
                let action = if cursor.reach {
                    // The client has asked before this key.
                    Action::ReachAt {
                        target: cursor.target,
                        resident: world.non_enemy_target(cursor.target),
                    }
                } else if let Some(id) = cursor.thrown {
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
