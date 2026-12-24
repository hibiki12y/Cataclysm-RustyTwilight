//! Posture changes take no time but affect future moves. Record them at
//! the same commit boundary as paid climbing, swimming and furniture work.

pub(crate) mod actions;
mod armor;
mod companions;
pub use companions::CompanionChoice;
mod bags;
mod feed;
mod leash;
mod orders;
mod stash;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Direction, Outcome, Posture};
use serde::{Deserialize, Serialize};

use super::{direction_for_key, step_key, HomesteadInput, HomesteadReport, Mode, Session};
use crate::mission::{Mission, Phase};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MobilityMenu {
    pub direction: Option<Direction>,
    /// A non-default choice identifies an actual carried rope, never a row number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rope: Option<u64>,
    /// Keep a partial edit separate from the last committed action.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pet_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bag: Option<bags::PetBagMenu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stash: Option<stash::PetStashMenu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub armor: Option<armor::PetArmorMenu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feed: Option<feed::PetFeedMenu>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub play: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub train: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stash_activity: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub companion: Option<CompanionChoice>,
    #[serde(skip)]
    pub blocked: bool,
}

impl MobilityMenu {
    fn choosing_item_or_name(&self) -> bool {
        self.companion.is_some()
            || self.pet_name.is_some()
            || self.bag.is_some()
            || self.armor.is_some()
            || self.feed.is_some()
    }

    /// Arrow keys select a tile while pouring. Brackets still change the quantity.
    pub(crate) fn arrows_cycle_rows(&self) -> bool {
        self.stash.is_some()
            || self
                .companion
                .is_some_and(|choice| !matches!(choice, CompanionChoice::PourMilk { .. }))
    }

    pub(crate) fn submenu(&self) -> bool {
        self.stash_activity || self.play || self.train || self.choosing_item_or_name()
    }

    pub(crate) fn can_push(&self, world: &crt_core::World) -> bool {
        !self.submenu() && self.direction.is_some_and(|dir| world.can_push_pet(dir))
    }

    pub(crate) fn play_preview(&self, world: &crt_core::World) -> Option<crt_core::PetPlayPreview> {
        if self.train || self.choosing_item_or_name() {
            return None;
        }
        world.pet_play_preview(self.direction?)
    }

    pub(crate) fn training_preview(
        &self,
        world: &crt_core::World,
    ) -> Option<crt_core::PetTrainingPreview> {
        if self.play || self.choosing_item_or_name() {
            return None;
        }
        world.pet_training_preview(self.direction?)
    }

    pub fn valid(&self, game: &Mission, mode: Mode) -> bool {
        if mode != Mode::Mobility {
            return *self == Self::default();
        }
        !game.phase.finished()
            && game.world.mobility_enabled()
            && game.world.boarded_vehicle().is_none()
            && self.stash_activity == game.world.pet_stash_activity().is_some()
            && self.valid_companion(&game.world)
            && (!self.stash_activity
                || *self
                    == Self {
                        stash_activity: true,
                        ..Self::default()
                    })
            && self.valid_edit(&game.world)
            && self.valid_stash(&game.world)
            && (!self.play || self.play_preview(&game.world).is_some())
            && (!self.train || self.training_preview(&game.world).is_some())
            && (self.feed.is_none() || self.feed_choices(&game.world).is_some())
            && (self.armor.is_none() || self.armor_choices(&game.world).is_some())
            && (self.bag.is_none() || self.bag_choices(&game.world).is_some())
            && (self.rope.is_none()
                || self
                    .leash_choices(&game.world)
                    .is_some_and(|c| c.index != 0))
            && self.direction.map_or(true, |dir| {
                game.world
                    .player()
                    .neighbor(dir)
                    .and_then(|p| game.world.map().at(p))
                    .is_some()
            })
    }
}

impl Mission<'_> {
    /// Apply the same stair and entrance checks as a move from the site menu.
    /// A rejected push must leave both the survivor and the furniture in place.
    fn shift_furniture(&mut self, dir: Direction, pull: bool) -> Result<()> {
        let here = self.world.player();
        let from = here.neighbor(dir).context("no adjacent furniture")?;
        let mut next = self.world.clone();
        let to = if pull {
            next.pull_furniture(dir)?;
            here
        } else {
            next.push_furniture(dir)?;
            from.neighbor(dir).context("no room to push")?
        };
        self.check_passages(&next, from)?;
        self.check_passages(&next, to)?;
        self.world = next;
        Ok(())
    }
}

impl Session<'_> {
    pub(super) fn begin_mobility(&mut self) -> Result<()> {
        ensure!(
            self.mission.world.mobility_enabled()
                && self.mission.world.boarded_vehicle().is_none()
                && !self.mission.phase.finished(),
            "movement options unavailable"
        );
        self.cancel();
        self.mode = Mode::Mobility;
        self.mobility.stash_activity = self.mission.world.pet_stash_activity().is_some();
        self.mobility.companion = CompanionChoice::pending(&self.mission.world);
        Ok(())
    }

    pub(super) fn mobility_key(&mut self, key: char) -> Result<()> {
        self.mobility.blocked = false;
        if self.mobility.stash_activity {
            return self.stash_activity_key(key);
        }
        if self.mobility.companion.is_some() {
            return self.companion_key(key);
        }
        if !self.mobility.submenu()
            && matches!(key, ',' | 'x' | '-')
            && self.mission.world.native_companions_enabled()
        {
            return self.mobility.open_companion(&self.mission.world, key);
        }
        if self.mobility.pet_name.is_some() && !self.mobility.edit_name(key)? {
            return Ok(());
        }
        let key = if self.mobility.play || self.mobility.train {
            if matches!(key, 'n' | '_' | '\u{1b}') {
                self.mobility.play = false;
                self.mobility.train = false;
                return Ok(());
            }
            ensure!(
                matches!(key, '.' | 'x' | 'y'),
                "confirm or cancel the activity"
            );
            if key == 'y' {
                '.'
            } else {
                key
            }
        } else if key == '+' && !self.mobility.submenu() {
            ensure!(
                self.mobility
                    .training_preview(&self.mission.world)
                    .is_some(),
                "select a pet with a training profile first"
            );
            self.mobility.train = true;
            return Ok(());
        } else if key == 'y' && !self.mobility.submenu() {
            ensure!(
                self.mobility.play_preview(&self.mission.world).is_some(),
                "select a playful pet first"
            );
            self.mobility.play = true;
            return Ok(());
        } else {
            key
        };
        let key = if self.mobility.feed.is_some() || key == 'w' && !self.mobility.submenu() {
            let Some(action) = self.mobility.feed_key(&self.mission.world, key)? else {
                return Ok(());
            };
            action
        } else {
            key
        };
        if key != '.'
            && (self.mobility.armor.is_some() || key == 'i' && self.mobility.bag.is_none())
        {
            return self.mobility.armor_key(&self.mission.world, key);
        }
        if key != '.'
            && (self.mobility.stash.is_some() || key == 'm' && self.mobility.bag.is_some())
        {
            return self.mobility.stash_key(&self.mission.world, key);
        }
        if key != '.' && (key == 'a' || self.mobility.bag.is_some()) {
            return self.mobility.bag_key(&self.mission.world, key);
        }
        if key == 't' && self.mobility.confirm_mount_food(&self.mission.world) {
            return Ok(());
        }
        if key == '_' {
            self.cancel();
            return Ok(());
        }
        let world = &mut self.mission.world;
        if key.is_ascii_digit() {
            let Some(dir) = direction_for_key(key) else {
                bail!("select an adjacent direction");
            };
            ensure!(
                world
                    .player()
                    .neighbor(dir)
                    .and_then(|p| world.map().at(p))
                    .is_some(),
                "outside the map"
            );
            self.mobility.direction = Some(dir);
            self.mobility.rope = None;
            return Ok(());
        }
        if matches!(key, '[' | ']') {
            return self.mobility.cycle_rope(world, key == ']');
        }
        if key == 'n' && self.mobility.feed.is_none() {
            if self.mobility.pet_target(world).is_none() {
                self.mobility.blocked = true;
                bail!("select a friendly creature first");
            }
            self.mobility.pet_name = Some(String::new());
            return Ok(());
        }
        let mut feedback = None;
        let mut action = String::from("_");
        let start = world.elapsed_moves();
        let origin = world.player();
        let result = match key {
            'u' => world.set_posture(Posture::Standing),
            'c' => world.set_posture(Posture::Crouching),
            'l' => world.set_posture(Posture::Prone),
            's' => world.surface(),
            'g' | 'v' | 'f' | 'b' | 'm' | 'd' | 't' | 'h' | 'j' | 'k' | 'e' | 'o' | 'n' | 'x'
            | '>' | '.' => {
                let Some(dir) = self.mobility.direction else {
                    self.mobility.blocked = true;
                    bail!("select a direction first");
                };
                action.push(step_key(dir));
                match key {
                    '.' | 'x' if self.mobility.play => {
                        action.push('y');
                        let report = if key == 'x' {
                            world.play_with_pet_for(dir, 10)
                        } else {
                            world.play_with_pet(dir)
                        };
                        report.map(|report| feedback = Some(super::Notice::PetPlay(report)))
                    }
                    '.' | 'x' if self.mobility.train => {
                        action.push('+');
                        let report = if key == 'x' {
                            world.train_pet_for(dir, 10)
                        } else {
                            world.train_pet(dir)
                        };
                        report.map(|report| feedback = Some(super::Notice::PetTraining(report)))
                    }
                    'x' => bail!("open a pet activity first"),
                    '.' | 'n' if self.mobility.feed.is_some() => self
                        .mobility
                        .use_food(world, &mut action, key == '.')
                        .map(|outcome| feedback = Some(super::Notice::PetMeal(outcome))),
                    '.' if self.mobility.armor.is_some() => self
                        .mobility
                        .use_armor(world, &mut action)
                        .map(|choice| feedback = Some(super::Notice::PetArmor(choice))),
                    '.' if self.mobility.stash.is_some() => {
                        self.mobility.use_stash(world, &mut action).map(|plan| {
                            feedback = Some(super::Notice::PetStash {
                                stored: plan.accepted.len(),
                                skipped: plan.skipped.len(),
                            })
                        })
                    }
                    '.' if self.mobility.bag.is_some() => self
                        .mobility
                        .use_bag(world, &mut action)
                        .map(|choice| feedback = Some(super::Notice::PetBag(choice))),
                    '.' => self
                        .mobility
                        .rename(world, &mut action)
                        .map(|()| feedback = Some(super::Notice::PetRenamed)),
                    '>' => world
                        .push_pet(dir)
                        .map(|moved| feedback = Some(super::Notice::PetPushed { moved })),
                    'o' => world
                        .toggle_pet_orders(dir)
                        .map(|docile| feedback = Some(super::Notice::PetOrders { docile })),
                    'j' | 'k' | 'e' => self
                        .mobility
                        .use_leash(world, key, &mut action)
                        .map(|choice| feedback = Some(super::Notice::PetLeash(choice))),
                    't' => world.feed_animal(dir),
                    'h' => world.toggle_animal_tack(dir),
                    'm' => world.mount_animal(dir),
                    'd' => world.dismount_animal(dir),
                    'g' => world.climb(dir),
                    'v' => world.vault(dir),
                    _ => self.mission.shift_furniture(dir, key == 'b'),
                }
            }
            _ => bail!("choose a movement or change posture"),
        };
        if let Err(err) = result {
            self.mobility.blocked = true;
            return Err(err);
        }
        self.mission.clear_work_reports();
        let world = &self.mission.world;
        let elapsed = world.elapsed_moves() - start;
        let moved = world.player() != origin;
        self.mission.last = moved.then_some((Outcome::Moved, elapsed));
        if key == 'g' && !moved {
            let target = origin
                .neighbor(self.mobility.direction.expect("selected direction"))
                .expect("checked fence");
            self.mission
                .campaign
                .as_mut()
                .expect("campaign")
                .homestead_report = Some(HomesteadReport {
                input: HomesteadInput::Fence,
                target,
                destination: None,
                moves: elapsed,
                completed: false,
                harvested: 0,
                leftovers: 0,
                winch: None,
                reclaimed: None,
                takedown: None,
                news: None,
                unsated: false,
            });
        }
        if world.hp() == 0 {
            self.mission.phase = Phase::Dead;
        }
        action.push(key);
        self.cancel();
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.push_str(&action);
        self.commit_commands();
        if let Some(notice) = feedback {
            self.announce(notice);
        }
        Ok(())
    }
}
