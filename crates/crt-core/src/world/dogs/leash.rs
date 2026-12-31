//! The immutable BN equipment slot owns its rope until the first removal.
//! A rope fitted during play uses the same physical item store as a saddle.
use super::{Monster, World, MOVES_PER_TURN};
use crate::{Direction, ItemDefinition, Outcome, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeashAction {
    Attach(u64),
    Remove,
    Tie,
    Untie,
    Lead,
    StopLeading,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeashState {
    pub leashed: bool,
    pub tied: bool,
    pub leading: bool,
    /// The instance placed on the pet during play, if any.
    pub rope: Option<u64>,
    /// The original tied_item is still on this animal.
    pub native_rope: bool,
}

fn rope(def: &ItemDefinition) -> bool {
    def.flags.contains("TIE_UP")
}

impl Monster<'_> {
    /// A rescue dog's permanent friendship alone does not unlock the pet menu.
    /// BN `critter_at` finds no hallucination, so none of its commands does.
    pub(in crate::world) fn leash_pet(&self) -> bool {
        !self.is_passing() && self.leash_pet_in_save()
    }

    /// Before 0.219.0 the survivor could tame a hallucination and tie it up.
    /// Such a game must still open.
    pub(in crate::world) fn leash_pet_in_save(&self) -> bool {
        self.summon.is_none()
            && self
                .definition
                .is_some_and(|d| !d.flags.contains("RIDEABLE_MECH"))
            && (self.tamed_by_feeding()
                || self.mission_pet.is_some()
                || self.bn_friendly() && self.bn_pet_effect())
    }

    fn initial_leash(&self) -> LeashState {
        self.native
            .as_ref()
            .map_or_else(LeashState::default, |n| LeashState {
                // Do not let a missing effect overwrite a physical rope.
                // A pre-leash tether still requires the explicit Untie step.
                leashed: n.leashed || n.tied_index.is_some() && !n.tied,
                tied: n.tied,
                leading: n.led_by_leash,
                rope: None,
                native_rope: n.tied_index.is_some(),
            })
    }

    pub(in crate::world) fn permanently_tied(&self) -> bool {
        self.timers
            .leash
            .unwrap_or_else(|| self.initial_leash())
            .tied
    }

    pub(in crate::world) fn leash_state(&self) -> LeashState {
        let mut state = self.timers.leash.unwrap_or_else(|| self.initial_leash());
        state.tied |= self.timers.work_tie;
        state
    }

    pub(super) fn release_distant_lead(&mut self, distance: u16) {
        let mut state = self.leash_state();
        if state.leading && distance > 8 {
            state.leading = false;
            self.set_leash(state);
            self.last_seen = None;
        }
    }

    fn set_leash(&mut self, state: LeashState) {
        self.timers.leash = (state != self.initial_leash()).then_some(state);
    }

    /// BN migrates a pre-leash tether when it is undone, including for mounting.
    pub(in crate::world) fn untie_for_mount(&mut self) {
        let mut state = self.leash_state();
        if state.tied {
            state.tied = false;
            state.leashed = true;
            self.set_leash(state);
        }
    }
}

impl World<'_> {
    pub fn enable_native_pet_leashes(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.animal_followers && !self.pet_leashes,
            "pet leashes require a new native campaign with animal followers"
        );
        self.pet_leashes = true;
        Ok(())
    }

    pub fn native_pet_leashes_enabled(&self) -> bool {
        self.pet_leashes
    }

    pub fn pet_leash(&self, m: &Monster<'_>) -> Option<LeashState> {
        (self.pet_leashes && m.leash_pet() && self.can_see(m.position)).then(|| m.leash_state())
    }

    pub(in crate::world) fn adjacent_companion(&self, dir: Direction) -> Option<usize> {
        if !self.pet_leashes || self.hp == 0 || self.is_riding() {
            return None;
        }
        let at = self.player.neighbor(dir)?;
        self.map.step_cost(self.player, at, self.distance)?;
        self.can_see(at).then_some(())?;
        self.zombies.iter().position(|m| m.position == at)
    }

    fn leash_target(&self, dir: Direction) -> Option<(usize, LeashState)> {
        let index = self.adjacent_companion(dir)?;
        let pet = &self.zombies[index];
        if self.animal_work.is_some() {
            return None;
        }
        pet.leash_pet().then(|| (index, pet.leash_state()))
    }

    /// Each selectable rope is a distinct carried instance. Looking at the
    /// menu never allocates an item id or touches either inventory.
    pub fn leash_actions(&self, dir: Direction) -> Vec<LeashAction> {
        use LeashAction::*;
        let Some((_, state)) = self.leash_target(dir) else {
            return vec![];
        };
        let mut actions = Vec::new();
        // A net or bolas that holds the pet is untied first (BN untie_pet).
        let netted = self
            .adjacent_companion(dir)
            .is_some_and(|i| self.zombies[i].bound().is_some());
        if netted || state.tied {
            actions.push(Untie);
        } else if state.leashed {
            actions.extend([Remove, Tie]);
        } else {
            actions.extend(
                self.instances()
                    .filter(|it| {
                        (self.in_bag_or_hand(it) || self.worn_at_hand(it))
                            && it.count == 1
                            && self.conjured_seconds(it.id).is_none()
                            && self.item_definition(it.kind).is_some_and(rope)
                    })
                    .map(|it| Attach(it.id)),
            );
        }
        if state.leashed {
            actions.push(if state.leading { StopLeading } else { Lead });
        }
        actions
    }

    /// BN's pet-menu commands are free. Failure to carry a removed rope
    /// must leave the same animal and the same original item in place.
    pub fn interact_pet_leash(
        &mut self,
        dir: Direction,
        action: LeashAction,
    ) -> Result<LeashState> {
        use LeashAction::*;
        let (index, mut state) = self.leash_target(dir).context("no adjacent pet")?;
        ensure!(
            self.leash_actions(dir).contains(&action),
            "unavailable leash action"
        );
        if action == Untie && self.zombies[index].bound().is_some() {
            self.release_monster(self.zombies[index].spawn_index);
            self.clear_action_feedback();
            self.reset_aim();
            return Ok(self.zombies[index].leash_state());
        }
        match action {
            Attach(id) => {
                self.take_off_worn(id);
                self.store_cargo(id)?;
                state.leashed = true;
                state.rope = Some(id);
            }
            Remove => {
                let mut next = self.clone();
                if let Some(id) = state.rope {
                    next.retrieve_cargo(id)?;
                } else if state.native_rope {
                    let item = self.zombies[index]
                        .native
                        .as_ref()
                        .and_then(|n| n.items.get(n.tied_index?))
                        .context("missing native leash")?;
                    let ids = next.place_bn_stack(self.player, std::slice::from_ref(item))?;
                    ensure!(
                        ids.len() == 1 && matches!(next.pickup(ids[0]), Outcome::PickedUp(_)),
                        "cannot carry leash"
                    );
                }
                *self = next;
                state = LeashState::default();
            }
            Tie => state.tied = true,
            Untie | Lead => {
                state.leashed = true;
                state.tied = false;
                state.leading |= action == Lead;
            }
            StopLeading => state.leading = false,
        }
        let animal = &mut self.zombies[index];
        animal.set_leash(state);
        animal.last_seen = None;
        self.clear_action_feedback();
        self.reset_aim();
        Ok(state)
    }

    /// A lost grip leaves the rope on the animal. Reaching the end of
    /// the leash never teleports a pet or returns a rope to the inventory.
    pub(in crate::world) fn check_leash_range(&mut self, index: usize) {
        if !self.pet_leashes {
            return;
        }
        let distance = self.distance_to(self.zombies[index].position, self.player);
        self.zombies[index].release_distant_lead(distance);
    }

    /// BN adjusts only steps toward the survivor. A slow pet keeps pace
    /// on flat ground and gets a further bonus beyond four squares.
    pub(in crate::world) fn led_step_cost(&self, pet: &Monster<'_>, next: Point, cost: u32) -> u32 {
        let distance = self.distance_to(pet.position, self.player);
        self.led_approach_cost(pet, distance, self.distance_to(next, self.player), cost)
    }

    pub(super) fn led_approach_cost(
        &self,
        pet: &Monster<'_>,
        distance: u16,
        remaining: u16,
        cost: u32,
    ) -> u32 {
        if distance <= remaining {
            return cost;
        }
        let player_time = self.movement_cost(MOVES_PER_TURN, false, self.running) as f32
            / self.speed().max(1) as f32;
        let pet_time =
            MOVES_PER_TURN as f32 / f32::from(pet.spell_speed(self.map.catalog()).max(1));
        let adjusted = if pet_time > player_time {
            (cost as f32 * player_time / pet_time) as u32
        } else {
            cost
        };
        (if distance > 4 { adjusted / 2 } else { adjusted }).max(1)
    }

    /// Fitted ropes share the global ownership set with cargo, saddles,
    /// NPC equipment and pets left behind on other floors.
    pub(in crate::world) fn validate_pet_leashes(&self, cargo: &mut BTreeSet<u64>) -> Result<()> {
        for m in self
            .zombies
            .iter()
            .chain(self.zones.parked.values().flat_map(|z| &z.monsters))
            .chain(self.contained_creatures())
        {
            let Some(state) = m.timers.leash else {
                continue;
            };
            let original = m.initial_leash();
            let legacy = !original.native_rope && (original.leashed || original.tied);
            // A friendly animal can already be led or be mountable
            // without granting access to the pet menu.
            let released = original.leading
                && state
                    == LeashState {
                        leading: false,
                        ..original
                    };
            let mounted = original.tied
                && m.is_animal_mount()
                && state
                    == LeashState {
                        tied: false,
                        leashed: true,
                        ..original
                    };
            let transformed = self.fungal_monsters_enabled()
                && m.definition.is_some_and(|d| d.species.contains("FUNGUS"));
            ensure!(
                self.pet_leashes
                    && m.summon.is_none()
                    && (m.leash_pet_in_save()
                        || transformed
                        || released
                        || mounted
                        || self.lapsed_pay_bot(m))
                    && state != original
                    && (!state.native_rope || original.native_rope && state.rope.is_none())
                    && (state.leashed || state == LeashState::default())
                    && (!state.leashed || state.native_rope || state.rope.is_some() || legacy),
                "invalid pet leash state"
            );
            if let Some(id) = state.rope {
                let item = self.cargo_item(id).context("missing pet leash")?;
                ensure!(
                    cargo.insert(id)
                        && item.count == 1
                        && self.item_definition(item.kind).is_some_and(rope),
                    "invalid pet leash item"
                );
            }
        }
        Ok(())
    }
}
