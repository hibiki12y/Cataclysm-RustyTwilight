//! Resolve a single health change after armor. Keep the amount that
//! reached the target separate from HP actually lost and kill credit.
mod bosses;
mod burning;
pub(super) use burning::{burn_moves, MAX_FIRE};
mod bursts;
mod clouds;
pub(super) use clouds::{seeps_through, BURST_DAZE};
mod flames;
mod salvage;
#[cfg(test)]
mod tests;
mod vines;
use super::{ranged::BlastQueue, Monster, Outcome, World};
use bursts::Burst;
pub use flames::{FlameDeath, FlameOutcome};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum KillCredit {
    Survivor,
    /// Counts for quests and the kill number as `Survivor` does, but the
    /// survivor did not do it: a companion, a friendly animal or nobody.
    Shared,
    Other,
}

impl World<'_> {
    /// A hit can remove several actors or spawn new ones. Resolve area
    /// effects in the original order and never target a newborn twice.
    pub(super) fn monster_slots(&self) -> Vec<usize> {
        self.affected_monsters(|_| true)
    }

    /// The common case for periodic damage is no affected creatures.
    /// Collect only active slots so an uneventful tick needs no allocation.
    pub(super) fn affected_monsters(&self, applies: impl Fn(&Monster<'_>) -> bool) -> Vec<usize> {
        self.zombies
            .iter()
            .filter(|actor| applies(actor))
            .map(|actor| actor.spawn_index)
            .collect()
    }

    pub(super) fn monster_index(&self, slot: usize) -> Option<usize> {
        self.zombies
            .binary_search_by_key(&slot, |m| m.spawn_index)
            .ok()
    }

    /// A player strike also updates the attack display and script hooks.
    pub(super) fn finish_strike(&mut self, index: usize, damage: u32) -> Outcome {
        let mut blasts = BlastQueue::default();
        let outcome = self.strike_in(index, damage, &mut blasts);
        blasts.resolve(self);
        outcome
    }

    pub(super) fn strike_in(
        &mut self,
        index: usize,
        damage: u32,
        blasts: &mut BlastQueue,
    ) -> Outcome {
        self.strike_as(index, damage, KillCredit::Survivor, blasts)
    }

    pub(super) fn strike_as(
        &mut self,
        index: usize,
        damage: u32,
        credit: KillCredit,
        blasts: &mut BlastQueue,
    ) -> Outcome {
        let target = self.zombies[index].kind;
        let lost = damage.min(u32::from(self.zombies[index].hp)) as u16;
        #[cfg(feature = "lua")]
        let maximum = self.zombies[index].stats.hp;
        if credit == KillCredit::Survivor {
            self.note_strike(index, lost);
        }
        let outcome = self.hit_in(index, damage, credit, blasts);
        if outcome == Outcome::Blocked {
            return outcome;
        }
        if outcome == Outcome::Killed {
            let id = target.id();
            let (difficulty, base) = self
                .map
                .catalog()
                .monster_definition(id)
                .map_or((0, 0), |m| (m.difficulty, m.difficulty_base));
            if credit == KillCredit::Survivor {
                self.record_kill_xp(difficulty, base);
            }
            #[cfg(feature = "lua")]
            if let Some(session) = self.lua_session.as_mut() {
                session.notify_committed(crate::mods::Event::Killed(id, difficulty, base));
            }
            #[cfg(feature = "lua")]
            self.lua_rpg_kill(maximum, None);
        }
        self.last_target = Some(target);
        self.damage_dealt = self.damage_dealt.saturating_add(lost);
        outcome
    }

    /// Damage from hazards, ongoing effects and companions has no strike UI.
    pub(super) fn hurt_monster(&mut self, index: usize, damage: u16) -> Outcome {
        self.apply_monster_hit(index, u32::from(damage), KillCredit::Survivor)
    }

    pub(in crate::world) fn apply_monster_hit(
        &mut self,
        index: usize,
        damage: u32,
        credit: KillCredit,
    ) -> Outcome {
        let mut blasts = BlastQueue::default();
        let outcome = self.hit_in(index, damage, credit, &mut blasts);
        blasts.resolve(self);
        outcome
    }

    /// Keep follow-up waves local to this attack. A whole area can finish
    /// recording its direct hits before any of the secondary ones start.
    pub(super) fn hit_in(
        &mut self,
        index: usize,
        damage: u32,
        credit: KillCredit,
        blasts: &mut BlastQueue,
    ) -> Outcome {
        let hp = self.zombies[index].hp;
        if damage < u32::from(hp) {
            self.zombies[index].hp -= damage as u16;
            self.wound_mood(index, damage);
            Outcome::Hit
        } else if self.remove_slain_monster(index, credit, damage - u32::from(hp), blasts) {
            Outcome::Killed
        } else {
            Outcome::Blocked
        }
    }

    /// Scripted deaths have no excess impact.
    pub(super) fn kill_monster(&mut self, index: usize) -> bool {
        self.hurt_monster(index, self.zombies[index].hp) == Outcome::Killed
    }

    /// A special attack can cost its user its life. Keep the survivor
    /// credit that older saves recorded until the gate for that attack.
    pub(super) fn sacrifice_monster(&mut self, index: usize, gate: u16) -> bool {
        if !self.in_wave(gate) {
            return self.kill_monster(index);
        }
        let hp = u32::from(self.zombies[index].hp);
        self.apply_monster_hit(index, hp, KillCredit::Other) == Outcome::Killed
    }

    /// Client tests cut up a body without a fight for it.
    #[cfg(feature = "test-fixtures")]
    #[doc(hidden)]
    pub fn kill_test_monster(&mut self, at: crate::Point) -> bool {
        let found = self.zombies.iter().position(|m| m.position == at);
        found.is_some_and(|index| self.kill_monster(index))
    }

    fn remove_slain_monster(
        &mut self,
        index: usize,
        credit: KillCredit,
        excess: u32,
        blasts: &mut BlastQueue,
    ) -> bool {
        self.remove_slain_monster_inner(index, credit, excess, blasts, true, true)
    }

    pub(super) fn remove_slain_monster_unlinked(
        &mut self,
        index: usize,
        credit: KillCredit,
        excess: u32,
        blasts: &mut BlastQueue,
        run_links: bool,
    ) -> bool {
        self.remove_slain_monster_inner(index, credit, excess, blasts, true, run_links)
    }

    pub(super) fn remove_slain_monster_inner(
        &mut self,
        index: usize,
        credit: KillCredit,
        excess: u32,
        blasts: &mut BlastQueue,
        run_breathers: bool,
        run_links: bool,
    ) -> bool {
        // A failed placement (e.g. a full u16 stack in a constructed world)
        // must never charge an attack or remove only part of the loot.
        let actor = &self.zombies[index];
        if actor.is_hallucination() && self.in_wave(crate::gates::COMBAT_HALLUCINATIONS) {
            self.zombies.remove(index);
            return true;
        }
        if actor.summon.is_some() {
            let slain = self.zombies.remove(index);
            if credit == KillCredit::Survivor {
                self.happened_to_monster(&slain);
            }
            return true;
        }
        let Ok(offspring) = self.prepare_offspring(actor) else {
            return false;
        };
        let mut salvage = self.wreck_drops(actor, excess);
        let burst = self.death_burst(actor);
        // The wreck and its rounds come after the blast of an exploding death.
        let late = matches!(burst, Burst::Pressure(..))
            && self.blast_damage_enabled()
            && !blasts.drops_first;
        let armed = self.advanced_tactics_enabled() && actor.armed();
        let stored = actor.stored_pet_items().collect::<Vec<_>>();
        let cargo = actor
            .native
            .as_ref()
            .map(|row| {
                row.items
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| actor.owns_native_slot(*i))
                    .map(|(_, item)| item.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let zone_id = self.active_zone().to_owned();
        let slot = actor.spawn_index;
        let (state, has_state) = if self.in_wave(super::gates::ITEMS_DEATH_LOOT) {
            match self.drop_state_for(&zone_id, slot) {
                Some(items) => (items.to_vec(), true),
                None => (Vec::new(), false),
            }
        } else {
            (Vec::new(), false)
        };
        let mut loot = if has_state {
            Vec::new()
        } else {
            actor.loot.clone()
        };
        loot.extend(offspring.scrap);
        if armed {
            loot.extend_from_slice(&actor.held);
        }
        let position = actor.position;
        let mut after = Vec::new();
        if late {
            // A death that cannot place them must not happen at all.
            let previous = self.items.clone();
            let fits = self
                .drop_monster_items(position, &[], &[], &[], &salvage)
                .is_ok();
            self.items = previous;
            if !fits {
                return false;
            }
            after = std::mem::take(&mut salvage);
        }
        if self
            .drop_monster_items(position, &loot, &state, &cargo, &salvage)
            .is_err()
        {
            return false;
        }
        self.remove_drop_state(&zone_id, slot);
        if !stored.is_empty() {
            let zone = self.active_zone().to_owned();
            self.drop_stored_items(&zone, self.zombies[index].position, stored.into_iter());
        }
        let player_kill = credit != KillCredit::Other;
        let consumed = burst.consumes_body();
        self.record_death(index, player_kill, consumed, excess);
        let mourning = self.mourners(index);
        let slain = self.zombies.remove(index);
        if self.ridden_slot() == Some(slain.spawn_index) {
            self.release_mount();
            if self.native_companions_enabled() {
                self.reset_aim();
                self.running = false;
            }
        }
        if let Some((uid, origin)) = slain.native.as_ref().and_then(|m| m.mission) {
            self.record_native_kill(uid, origin);
        }
        self.record_horde_kill(&slain);
        self.record_field_kill(slain.spawn_index);
        if player_kill {
            self.record_quest_kill(slain.kind);
            self.kills += 1;
        }
        if credit == KillCredit::Survivor {
            self.happened_to_monster(&slain);
        }
        self.release_death_fields(&slain);
        if let Some(item_id) = self.tied_item_of(&slain).map(str::to_owned) {
            self.drop_tied_item(slain.position, &item_id);
        }
        self.splatter_death(&slain, excess, consumed);
        self.discard_processors(&slain);
        self.release_burst(&slain, burst, blasts);
        self.release_detonate_bombs(&slain);
        if !after.is_empty() {
            blasts.drop_after(slain.position, after);
        }
        self.place_offspring(offspring);
        self.run_boss_death(&slain, credit, run_breathers);
        if run_links {
            self.run_vine_deaths(&slain, blasts);
        }
        if let Some(mourning) = mourning {
            self.mourn(mourning);
        }
        true
    }
}
