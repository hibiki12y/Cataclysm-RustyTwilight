//! Local pursuit. Monsters cannot use the player's pathfinder, which can open doors.

pub(super) mod gait;
mod residents;
mod speculative;
pub(super) mod targets;
mod vehicles;

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::{gates, tactics::NamedTurn, World, Zombie, MOVES_PER_TURN};
use crate::{BodyPart, Direction, MonsterAttitude, Point, ZombieStats};

const MEMORY: u64 = 5 * MOVES_PER_TURN as u64;
const SCALE: u64 = MOVES_PER_TURN as u64;

fn range(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl World<'_> {
    /// A slow step can let several actors act more than once. Resolve each second in spawn order.
    pub(super) fn advance_zombies(&mut self, remaining: u32) {
        let end = self.elapsed_moves;
        self.advance_creature_turns(remaining, end);
        self.change_combat_turn(None);
        // A fatal attack can return early, but the action has already been paid for.
        self.elapsed_moves = end;
    }

    fn advance_creature_turns(&mut self, mut remaining: u32, end: u64) {
        let action_start = end - u64::from(remaining);
        let first_second = action_start / SCALE;
        if self.zombies.is_empty()
            && self.active_explosives().is_empty()
            && !self.has_active_npcs()
            && !self.has_pursuits()
            && !self.has_parked_lead()
            && !self.has_edge_attackers()
        {
            self.advance_injuries(remaining, self.elapsed_moves);
            self.advance_poison(remaining, self.elapsed_moves);
            if first_second != self.elapsed_moves / SCALE {
                self.refresh_mounted_dodge();
            }
            return;
        }
        // The clock has already paid for the entire action. A topology
        // change must not expire noises before the first creature turn.
        self.refresh_stale_sounds(action_start);
        // An armed actor chooses a shot on a world turn, independently
        // of how many short player actions crossed that turn boundary.
        let gunners = self.monster_guns_enabled()
            && self.zombies.iter().any(|m| !self.firearms(m).is_empty());
        let timed_deaths = self.death_spawns_enabled();
        let alarm = self.bionic_active("bio_alarm");
        let mut expiry = self.next_friendship_expiry();
        while remaining != 0 {
            let start = end - u64::from(remaining);
            // A wall-clock deadline must not overtake a bleed or field
            // tick. Otherwise keep the usual movement decision interval.
            let deadline = expiry.is_some() || !self.active_explosives().is_empty();
            let period = if gunners || alarm || timed_deaths && deadline {
                MOVES_PER_TURN - (start % SCALE) as u32
            } else {
                MOVES_PER_TURN
            };
            let slice = self.until_detonation(start, remaining.min(period));
            let slice = expiry.map_or(slice, |t| {
                t.saturating_sub(start).clamp(1, u64::from(slice)) as u32
            });
            remaining -= slice;
            let now = end - u64::from(remaining);
            self.change_combat_turn(Some(now));
            for actor in &mut self.zombies {
                actor.expire_retreat(now);
            }
            // In an older campaign all deaths used the end of the action.
            // New births, corpses and drops belong to the tick of the hit.
            if timed_deaths {
                self.elapsed_moves = now;
            }
            if expiry.is_some_and(|t| t <= now) {
                for actor in &mut self.zombies {
                    actor.expire_friendship(now);
                }
                expiry = self.next_friendship_expiry();
            }
            self.advance_injuries(slice, now);
            self.advance_poison(slice, now);
            if self.hp == 0 {
                return;
            }
            if self.explosive_due(now) {
                self.advance_explosives(now);
                expiry = self.next_friendship_expiry();
                if self.hp == 0 {
                    return;
                }
            }
            let new_turn = now / SCALE != start / SCALE;
            let mut field_penalties = std::collections::BTreeMap::new();
            if new_turn {
                // Calendar effects happen on the second, even when the
                // next movement decision falls partway into that second.
                if timed_deaths {
                    self.elapsed_moves = now / SCALE * SCALE;
                }
                if self.combat_enabled() {
                    self.advance_monster_bleeding(now / SCALE);
                }
                let fire = self.fire_levels();
                if self.death_blasts_enabled() {
                    self.advance_burning();
                }
                self.advance_emissions(now / SCALE * SCALE);
                self.corrode_monsters(now / SCALE * SCALE);
                self.heal_monsters(now / SCALE, &fire);
                // The game checks the riding animal once per calendar
                // turn before allowing nearby creatures to act.
                self.check_mount_spook(now);
                if self.hp == 0 {
                    return;
                }
                if self.hazard_fields_enabled() {
                    field_penalties = self.monster_hazards(now / SCALE, first_second);
                } else {
                    self.field_damage_to_monsters(now / SCALE, first_second);
                }
                let brief = self.has_brief_actors();
                if brief {
                    self.expire_summons();
                }
                if self.arcana_enabled() || self.trap_scripts_enabled() || brief {
                    self.advance_summons(now);
                }
                self.advance_pursuit(now);
                self.advance_npc_turn();
                if self.hp == 0 {
                    return;
                }
                self.advance_moods(now / SCALE);
                if timed_deaths {
                    self.elapsed_moves = now;
                }
            }
            if new_turn {
                self.poison_monsters(now / SCALE * SCALE);
                self.keep_grips(now);
            }
            #[cfg(feature = "lua")]
            let civilians = if now / (10 * SCALE) != (now - u64::from(slice)) / (10 * SCALE) {
                self.lua_civilian_turn(now)
            } else {
                Default::default()
            };
            // Precompute speculative sensing & routing over `&self` only when parallel
            // dispatch is active and worthwhile, then commit sequentially in spawn order.
            let speculative = if self.should_speculate_monsters() {
                self.speculative_monster_plans(start, now)
            } else {
                Vec::new()
            };
            // A counterattack can kill the actor, shifting its successor left.
            let mut index = 0;
            while index < self.zombies.len() {
                let slot = self.zombies[index].spawn_index;
                if self.ridden_slot() == Some(slot) {
                    if alarm && new_turn {
                        self.check_motion_alarm(slot, now / SCALE);
                    }
                    // The rider spends the action. The mount still bleeds and takes field damage above.
                    index += 1;
                    continue;
                }
                let actor = &self.zombies[index];
                let eligible = actor
                    .offspring
                    .map_or(start, |birth| start.max(birth.born_at));
                if eligible >= now {
                    index += 1;
                    continue;
                }
                let mut speed = self.monster_speed(actor, eligible);
                let mut divisor = 1;
                let web = self.field_at(actor.position, crate::FieldKind::Web);
                if !self.web_fields_enabled()
                    && web > 0
                    && !actor
                        .definition
                        .or_else(|| self.monster_definition(actor.kind))
                        .is_some_and(|d| d.flags.contains("FLIES") || d.flags.contains("WEBWALK"))
                {
                    divisor = 1 + u16::from(web);
                    speed /= divisor;
                }
                if speed == 0 && !self.zombies[index].spell_effects.is_empty() {
                    self.zombies[index].credit = 0;
                    if alarm && new_turn {
                        self.check_motion_alarm(slot, now / SCALE);
                    }
                    index += 1;
                    continue;
                }
                // A tied monster earns moves also while it is stunned, as
                // it needs them to pull at its bonds.
                let tied = self.zombies[index].bound().is_some();
                let until = if tied {
                    0
                } else {
                    self.zombies[index].disabled_until()
                };
                if until > eligible {
                    self.zombies[index].credit = 0;
                    // A creature keeps earning while it is out, which
                    // pays off what it owes.
                    if self.in_wave(gates::COMBAT_MONSTER_GAIT) {
                        let out = until.min(now) - eligible;
                        self.zombies[index].earn_moves(out * u64::from(speed));
                        self.zombies[index].credit = 0;
                        if until >= now && now % SCALE == 0 && speed > 0 {
                            self.stunned_step(index, now);
                        }
                    }
                }
                if until < now {
                    let from = eligible.max(until);
                    let moves = self.earned_moves(&self.zombies[index], from, now, speed, divisor);
                    self.zombies[index].earn_moves(moves);
                    if let Some(&cost) = field_penalties.get(&slot) {
                        self.zombies[index].credit = self.zombies[index]
                            .credit
                            .saturating_sub(u64::from(cost) * SCALE);
                    }
                    #[cfg(feature = "lua")]
                    if let Some(order) = civilians.get(&slot) {
                        self.civilian_action(index, *order);
                    }
                    // It has one turn in each second, and an immobile one none.
                    if !tied || new_turn && speed > 0 && self.bound_turn(index, now) {
                        let plan = speculative
                            .binary_search_by_key(&slot, |p| p.slot)
                            .ok()
                            .map(|i| &speculative[i]);
                        self.act_with_plan(index, now, plan);
                        // A slimespring can push this monster along.
                        self.split_slimes();
                    } else if new_turn {
                        if let Some(i) = self.monster_index(slot) {
                            self.zombies[i].credit = 0;
                        }
                    }
                }
                if alarm && new_turn {
                    self.check_motion_alarm(slot, now / SCALE);
                }
                if self
                    .zombies
                    .get(index)
                    .is_some_and(|m| m.spawn_index == slot)
                {
                    index += 1;
                } else {
                    // A mine can also kill actors before the one that moved.
                    index = self.zombies.partition_point(|m| m.spawn_index <= slot);
                }
                if self.hp == 0 {
                    return;
                }
            }
            if self.spell_progression() && new_turn {
                self.tick_monster_spells();
            }
            self.advance_edge_melee(start, now);
            if self.hp == 0 {
                return;
            }
            self.advance_pursuits(now);
            self.advance_offscreen(now);
            if self.hp > 0 && self.pet_stairs {
                self.advance_pet_stairs(start, now);
            }
            if new_turn {
                self.refresh_mounted_dodge();
            }
            if self.hp == 0 {
                return;
            }
        }
    }

    pub(super) fn act(&mut self, index: usize, now: u64) {
        self.act_with_plan(index, now, None);
    }

    fn act_with_plan(
        &mut self,
        mut index: usize,
        now: u64,
        speculative: Option<&speculative::SpeculativePlan>,
    ) {
        let slot = self.zombies[index].spawn_index;
        if self.zombies[index].is_hallucination() {
            return self.phantom_act(slot, now);
        }
        let gait = self.in_wave(gates::COMBAT_MONSTER_GAIT);
        // Doors opened by this monster in this act.
        let mut opened = 0;
        let mut first_iter = true;
        while self
            .zombies
            .get(index)
            .is_some_and(|m| m.spawn_index == slot)
        {
            let plan = if first_iter { speculative } else { None };
            first_iter = false;
            if self.hp == 0 {
                return;
            }
            if self.zombies[index].cannot_act(now) {
                self.zombies[index].credit = 0;
                return;
            }
            self.lapse_paid_bot(index, now);
            if self.rides_idly(index, now) || self.harnessed_in_place(slot) {
                self.zombies[index].credit = 0;
                return;
            }
            if self.zombies[index].webbed() > 0 {
                if !self.zombies[index].spend(MOVES_PER_TURN) {
                    return;
                }
                self.struggle_monster_web(index);
                continue;
            }
            if self.zombies[index].timers.thrall {
                if self.advance_thrall(index, now) {
                    continue;
                }
                return;
            }
            #[cfg(feature = "lua")]
            if self.lua_ai_turn(index, now) {
                return;
            }
            {
                let (slot, mon) = (
                    self.zombies[index].spawn_index,
                    self.zombies[index].kind.id().to_owned(),
                );
                self.lua_monster_turn(slot, &mon);
            }
            // Keep fractional credit until a gunner's next decision.
            // In particular, an immobile actor would otherwise discard it.
            if now % SCALE != 0 && !self.firearms(&self.zombies[index]).is_empty() {
                return;
            }
            // A stationary or commanded robot can use a gun before the
            // movement rules decide whether it should take a step.
            if self.try_firearm(index, now) {
                continue;
            }
            let (turn, saved_quarry) = self.named_attack_turn_with_quarry(index, now);
            if turn == NamedTurn::Saving {
                return;
            }
            // BN goes on to the movement of the same action, without a
            // second attack. The attack may have moved or killed anyone.
            let struck = turn == NamedTurn::Acted;
            if struck {
                let Some(found) = self.monster_index(slot).filter(|_| self.hp > 0) else {
                    return;
                };
                index = found;
                if self.zombies[index].disabled_until() > now {
                    self.zombies[index].credit = 0;
                    return;
                }
            }
            if self.zombies[index].timers.friendly_until.is_some() {
                if self.advance_ally(index, now) {
                    continue;
                }
                return;
            }
            if let Some(follow) = self.animal_follows_at(&self.zombies[index], now) {
                if !follow {
                    self.zombies[index].credit = 0;
                    return;
                }
                let moved = self.advance_ally(index, now);
                if self
                    .zombies
                    .get(index)
                    .is_some_and(|m| m.spawn_index == slot)
                {
                    self.check_leash_range(index);
                }
                if moved {
                    continue;
                }
                return;
            }
            if self.rescue_dogs && self.zombies[index].kind.id() == "mon_dog" {
                if let Some(uid) = self.rescue_dog_uid_in(self.active_zone(), &self.zombies[index])
                {
                    if self.rescue_dog_follows(uid, &self.zombies[index]) {
                        if self.advance_ally(index, now) {
                            continue;
                        }
                        return;
                    }
                }
            }
            if !self.residents_hunted() {
                if let Some(id) = self.npc_melee_target(index) {
                    let stats = self.zombies[index].melee_stats();
                    if !self.zombies[index].spend(u32::from(stats.attack_cost)) {
                        return;
                    }
                    if self.residents_defend() {
                        self.strike_resident(index, id, now);
                    } else {
                        let damage = self.roll_melee_dice(stats);
                        self.hurt_npc(id, damage);
                    }
                    self.start_retreat(slot, now);
                    continue;
                }
            }
            match self.hunt_with_quarry(index, now, &mut opened, saved_quarry) {
                targets::Hunt::Acted => continue,
                targets::Hunt::Waits => return,
                targets::Hunt::Survivor => (),
            }
            let typed_attack = self.combat_enabled()
                && self.zombies[index].stats.melee_dice_sides == 0
                && self
                    .monster_def(&self.zombies[index])
                    .is_some_and(|def| def.combat.melee_damage.iter().any(|unit| unit.amount > 0));
            let rally = self.zombies[index].rally_destination(now);
            let wander = self.wander_goal(index);
            let mut cached_sees = None;
            let clue = match plan.and_then(|p| p.sight_for(self, index, now)) {
                Some((sees, perceived)) => {
                    #[cfg(test)]
                    debug_assert_eq!(sees, self.sees_survivor(&self.zombies[index], now));
                    #[cfg(test)]
                    debug_assert_eq!(perceived, self.perceived_target(&self.zombies[index], now));
                    cached_sees = Some(sees);
                    perceived
                }
                None => self.perceived_target(&self.zombies[index], now),
            }
            .or_else(|| self.pack_target(index, now));
            let aim_mount = self.targets_mount(index, now);
            let clue = if gait
                && !aim_mount
                && self.monster_attitude(&self.zombies[index]) == MonsterAttitude::Flee
            {
                self.flight_source_with(index, clue, now, cached_sees)
            } else {
                clue
            };
            let special = self
                .ready_special(index, now, range(self.zombies[index].position, self.player))
                .filter(|_| !struck)
                .filter(|(kind, _)| {
                    !aim_mount
                        || kind.companion_projectile()
                        || matches!(
                            kind,
                            crate::SpecialAttack::Acid | crate::SpecialAttack::Boomer
                        )
                });
            // A rooted biollante cannot take a step but can spit sap.
            // Pay for the shot before applying the stationary movement gate.
            if let Some((kind, cost)) = special.filter(|(kind, _)| {
                self.traces_monster_projectile(*kind)
                    && (aim_mount
                        || self.monster_attitude(&self.zombies[index]) == MonsterAttitude::Attack)
                    && self.zombies[index].has_monster_flag("IMMOBILE")
            }) {
                if !self.zombies[index].spend(cost) {
                    return;
                }
                self.use_special(index, kind, now);
                if self.hp == 0 {
                    return;
                }
                continue;
            }
            // Only an individual has some of these flags, such as a trained or
            // imported one.
            let rooted = gait
                && ["IMMOBILE", "RIDEABLE_MECH"]
                    .iter()
                    .any(|flag| self.gait_flag(&self.zombies[index], flag));
            let attitude = if aim_mount {
                MonsterAttitude::Attack
            } else {
                self.combat_attitude(&self.zombies[index])
            };
            if !aim_mount
                && attitude == MonsterAttitude::Attack
                && self.dormant_in_compartment(index, now, cached_sees)
            {
                let zombie = &mut self.zombies[index];
                zombie.last_seen = None;
                zombie.timers.state.wander = None;
                zombie.credit = 0;
                return;
            }
            let zombie = &mut self.zombies[index];
            let pos = zombie.position;
            let distance = range(pos, self.player);
            // A rattlesnake can warn a nearby survivor without becoming hostile.
            if let Some((kind @ crate::SpecialAttack::Rattle, cost)) = special {
                if attitude != MonsterAttitude::Friend || distance == 1 {
                    if !zombie.spend(cost) {
                        return;
                    }
                    self.use_special(index, kind, now);
                    continue;
                }
            }
            // A creature that ignores the survivor still walks to its saved goal.
            let ignores = attitude == MonsterAttitude::Ignore && wander.is_none();
            if ignores
                || attitude == MonsterAttitude::Friend
                || rooted
                || !gait
                    && zombie.definition.is_some_and(|def| {
                        def.flags.contains("IMMOBILE")
                            || def.flags.contains("RIDEABLE_MECH")
                            || (def.flags.contains("STATIONARY")
                                && (distance != 1 || attitude != MonsterAttitude::Attack))
                    })
            {
                zombie.last_seen = None;
                if gait && attitude == MonsterAttitude::Ignore {
                    self.idle_step(index, now);
                } else {
                    zombie.credit = 0;
                }
                return;
            }
            if let Some(target) = clue.filter(|_| attitude != MonsterAttitude::Ignore) {
                zombie.last_seen = Some((target, now.saturating_add(MEMORY)));
            }
            let Some((target, _)) = zombie
                .last_seen
                .filter(|&(p, until)| p != pos && now <= until)
                .or_else(|| rally.map(|p| (p, now)))
                .or_else(|| wander.map(|p| (p, now)))
            else {
                zombie.last_seen = None;
                if gait {
                    self.idle_step(index, now);
                } else {
                    zombie.credit = 0;
                }
                return;
            };

            if let Some((kind, cost)) = special.filter(|&(kind, cost)| {
                attitude == MonsterAttitude::Attack
                    && clue == Some(self.player)
                    && (kind != crate::SpecialAttack::Lunge
                        || distance == 1
                        || zombie.credit < u64::from(cost) * SCALE
                        || self.tactics.as_mut().expect("tactics").lunge_ready())
            }) {
                if !zombie.spend(cost) {
                    return;
                }
                self.use_special(index, kind, now);
                if self.hp == 0 {
                    return;
                }
                continue;
            }
            if attitude == MonsterAttitude::Flee && !gait {
                let Some((next, cost)) = self.flee_step(&self.zombies[index], target) else {
                    self.zombies[index].credit = 0;
                    return;
                };
                let (slot, mon, from) = (
                    self.zombies[index].spawn_index,
                    self.zombies[index].kind.id().to_owned(),
                    self.zombies[index].position,
                );
                if !self.lua_allow_monster_move(slot, &mon, from, next, false) {
                    self.zombies[index].credit = 0;
                    return;
                }
                let actor = &mut self.zombies[index];
                if !actor.spend(cost) {
                    return;
                }
                actor.position = next;
                self.on_monster_trap(index, now);
            } else if distance == 1
                && !matches!(attitude, MonsterAttitude::Flee | MonsterAttitude::Ignore)
            {
                if attitude == MonsterAttitude::Follow
                    || zombie.stats.melee_dice == 0
                    || (zombie.stats.melee_dice_sides == 0 && !typed_attack)
                {
                    zombie.credit = 0;
                    return;
                }
                if !self.spend_melee_attack(index, now) || self.hp == 0 {
                    return;
                }
            } else if gait {
                let flee = attitude == MonsterAttitude::Flee;
                let seen = clue == Some(self.player) && !flee;
                if !self.gait_act_with_plan(
                    index,
                    target,
                    seen,
                    flee,
                    now,
                    &mut opened,
                    plan.and_then(speculative::SpeculativePlan::route_plan),
                ) {
                    return;
                }
            } else {
                // The cheapest terrain has move cost one, or 50 points for a cardinal step.
                if zombie.credit < 50 * SCALE {
                    return;
                }
                match self.strike_blocker(index, target, now) {
                    Some(targets::Hunt::Acted) => continue,
                    Some(_) => return,
                    None => (),
                }
                let Some((next, cost)) = self.pursuit_step(&self.zombies[index], target) else {
                    if self.monster_bash(index, target, now) {
                        return;
                    }
                    self.zombies[index].credit = 0;
                    return;
                };
                let (slot, mon, from) = (
                    self.zombies[index].spawn_index,
                    self.zombies[index].kind.id().to_owned(),
                    self.zombies[index].position,
                );
                if !self.lua_allow_monster_move(slot, &mon, from, next, false) {
                    self.zombies[index].credit = 0;
                    return;
                }
                if self.shove_and_step(index, (i32::from(target.x), i32::from(target.y)), next, now)
                {
                    if self.hp == 0 {
                        return;
                    }
                    continue;
                }
                let zombie = &mut self.zombies[index];
                if !zombie.spend(cost) {
                    return;
                }
                zombie.position = next;
                zombie.finish_rally(now);
                self.on_monster_trap(index, now);
            }
        }
    }

    /// BN's neutral, same-size hit distribution. The catalog guarantees a positive total.
    pub(super) fn roll_hit_part(&mut self) -> BodyPart {
        let weights = self.map.catalog().hit_weights();
        let mut ticket = self
            .hit_rolls
            .below(weights.into_iter().map(u64::from).sum());
        for (part, weight) in BodyPart::ALL.into_iter().zip(weights) {
            if ticket < u64::from(weight) {
                return part;
            }
            ticket -= u64::from(weight);
        }
        unreachable!("a positive weight must contain the ticket")
    }

    pub(super) fn spend_melee_attack(&mut self, index: usize, now: u64) -> bool {
        let actor = &mut self.zombies[index];
        let stats = actor.stats;
        if !actor.spend(u32::from(stats.attack_cost)) {
            return false;
        }
        let slot = actor.spawn_index;
        if self.combat_enabled() {
            self.monster_strike(index, now, None);
        } else {
            self.take_hit(stats);
        }
        self.start_retreat(slot, now);
        true
    }

    pub(super) fn take_hit(&mut self, stats: ZombieStats) {
        let damage = self.roll_melee_dice(stats);
        let part = self.roll_hit_part();
        // Roll even when unarmored, so changing equipment never changes future hit locations.
        let coverage_roll = 1 + self.hit_rolls.below(100);
        let jacket = self
            .armor()
            .and_then(|item| self.armor_stats(item))
            .filter(|armor| armor.covers(part) && coverage_roll <= u64::from(armor.coverage))
            .map_or(0, |armor| damage.min(armor.protection));
        // The shield is a separate layer. Its roll never shifts the old
        // location and coat rolls, including when both protect the same arm.
        let shield_roll = 1 + self.shield_rolls.below(100);
        let shield = self
            .shield_stats()
            .filter(|armor| {
                armor.covers_on(part, self.shield_side())
                    && shield_roll <= u64::from(armor.coverage)
            })
            .map_or(0, |armor| armor.protection);
        let blocked = damage.min(jacket.saturating_add(shield));
        self.last_hit = Some((part, blocked));
        self.blocked_damage = self.blocked_damage.saturating_add(blocked);
        self.receive_damage(part, damage - blocked, super::InjuryKind::Bash);
    }

    pub(super) fn roll_melee_dice(&mut self, stats: ZombieStats) -> u16 {
        if stats.melee_dice_sides == 0 {
            return 0;
        }
        (0..stats.melee_dice)
            .map(|_| 1 + self.combat.below(u64::from(stats.melee_dice_sides)) as u16)
            .sum()
    }

    pub(super) fn monster_step_cost(&self, actor: &Zombie, from: Point, to: Point) -> Option<u32> {
        if self.npc_at(to).is_some() {
            return None;
        }
        self.monster_step_cost_open(actor, from, to)
    }

    /// Same checks as [`Self::monster_step_cost`] when active-zone NPC
    /// occupancy has already been checked via a [`super::occupancy::WindowGrid`].
    fn monster_step_cost_open(&self, actor: &Zombie, from: Point, to: Point) -> Option<u32> {
        if self.vehicle_wall(from, to) {
            return None;
        }
        if self.monsters_meet_vehicles()
            && (self.vehicle_at(from).is_some() || self.vehicle_at(to).is_some())
        {
            return self.boarding_cost(actor, from, to);
        }
        if self.vehicle_at(to).is_some() {
            return None;
        }
        let cost = self.map.step_cost(from, to, self.distance)?;
        if self.hazard_fields_enabled() && self.avoids_field(actor, to) {
            return None;
        }
        if let Some(def) = actor.definition {
            if !def.allows_water_depth(self.map.at(to)?) {
                return None;
            }
        }
        Some(cost)
    }

    /// Move away from the last seen threat. Prefer a cheaper step at equal range.
    fn flee_step(&self, actor: &Zombie, target: Point) -> Option<(Point, u32)> {
        let origin = actor.position;
        let current = range(origin, target);
        let occ = super::occupancy::WindowGrid::<9>::build(
            self,
            origin,
            1,
            super::occupancy::WindowOptions::default(),
        );
        Direction::ALL
            .into_iter()
            .filter_map(|dir| {
                let next = origin.neighbor(dir)?;
                #[cfg(test)]
                debug_assert_eq!(
                    occ.has_monster(next),
                    self.zombies.iter().any(|z| z.position == next)
                );
                #[cfg(test)]
                debug_assert_eq!(occ.has_npc(next), self.npc_at(next).is_some());
                if next == self.player || range(next, target) <= current || occ.occupied(next) {
                    return None;
                }
                let cost = self.monster_step_cost_open(actor, origin, next)?;
                Some((next, cost))
            })
            .min_by_key(|&(p, cost)| (Reverse(range(p, target)), cost, p.y, p.x))
    }

    /// Search a bounded neighborhood with terrain costs and live occupancy. Stop behind
    /// the leader in a narrow corridor when all squares next to the player are occupied.
    pub(super) fn pursuit_step(&self, actor: &Zombie, target: Point) -> Option<(Point, u32)> {
        if let Some(tuning) = self.pathfinding_tuning() {
            return self.pursuit_step_tuned(actor, target, tuning);
        }
        const RADIUS: u16 = 6;
        const SIDE: usize = RADIUS as usize * 2 + 1;
        let origin = actor.position;
        let occ = super::occupancy::WindowGrid::<{ SIDE * SIDE }>::build(
            self,
            origin,
            RADIUS,
            super::occupancy::WindowOptions::default(),
        );
        let x0 = origin.x.saturating_sub(RADIUS);
        let y0 = origin.y.saturating_sub(RADIUS);
        let index = |p: Point| usize::from(p.y - y0) * SIDE + usize::from(p.x - x0);
        let mut spent = [u32::MAX; SIDE * SIDE];
        let mut first = [origin; SIDE * SIDE];
        let mut queue = BinaryHeap::new();
        spent[index(origin)] = 0;
        queue.push(Reverse((0_u32, origin.y, origin.x)));
        let mut best = (range(origin, target), 0, origin.y, origin.x);
        let attacking = target == self.player;
        while let Some(Reverse((cost, y, x))) = queue.pop() {
            let pos = Point { x, y };
            if spent[index(pos)] != cost {
                continue;
            }
            let gap = range(pos, target);
            // Every popped position has its final cost. Prefer the closest reachable
            // alternative if the goal is blocked or outside this window.
            best = best.min((gap, cost, y, x));
            if gap == 0 || (attacking && gap == 1) {
                break;
            }
            for dir in Direction::ALL {
                let Some(next) = pos.neighbor(dir) else {
                    continue;
                };
                if range(origin, next) > RADIUS || next == self.player || spent[index(next)] <= cost
                {
                    continue;
                }
                #[cfg(test)]
                debug_assert_eq!(
                    occ.has_monster(next),
                    self.zombies.iter().any(|z| z.position == next)
                );
                #[cfg(test)]
                debug_assert_eq!(occ.has_npc(next), self.npc_at(next).is_some());
                if occ.occupied(next) {
                    continue;
                }
                let Some(step) = self.monster_step_cost_open(actor, pos, next) else {
                    continue;
                };
                let price = cost + step;
                if price >= spent[index(next)] {
                    continue;
                }
                spent[index(next)] = price;
                first[index(next)] = if pos == origin {
                    next
                } else {
                    first[index(pos)]
                };
                queue.push(Reverse((price, next.y, next.x)));
            }
        }
        let (_, _, y, x) = best;
        let next = first[index(Point { x, y })];
        (next != origin).then_some((next, spent[index(next)]))
    }

    /// Tuned pursuit used only when a `PATHFINDING_*` mod option is set.
    pub(super) fn pursuit_step_tuned(
        &self,
        actor: &Zombie,
        target: Point,
        tuning: super::option_rules::PathfindingTuning,
    ) -> Option<(Point, u32)> {
        let radius = (6.0 * tuning.range_mult).round().clamp(2.0, 12.0) as u16;
        let side = usize::from(radius) * 2 + 1;
        let origin = actor.position;
        let occ = super::occupancy::WindowGrid::<{ 25 * 25 }>::build(
            self,
            origin,
            radius,
            super::occupancy::WindowOptions {
                living_only: false,
                crowd_exclude: (tuning.mob_penalty > 0.0).then_some(actor.position),
            },
        );
        let x0 = origin.x.saturating_sub(radius);
        let y0 = origin.y.saturating_sub(radius);
        let index = |p: Point| usize::from(p.y - y0) * side + usize::from(p.x - x0);
        let mut spent = vec![u32::MAX; side * side];
        let mut first = vec![origin; side * side];
        let mut queue = BinaryHeap::new();
        spent[index(origin)] = 0;
        let h = |p: Point| (tuning.h_coeff * f64::from(range(p, target)) * 100.0).round() as u32;
        queue.push(Reverse((h(origin), 0_u32, origin.y, origin.x)));
        let mut best = (range(origin, target), 0_u32, origin.y, origin.x);
        let attacking = target == self.player;
        let max_f_limit = (tuning.max_f_coeff >= 0.0).then(|| {
            let base_dist = if tuning.max_f_uses_max_dist {
                radius
            } else {
                range(origin, target)
            };
            (tuning.max_f_coeff * f64::from(base_dist) * 100.0)
                .round()
                .max(0.0) as u32
        });
        let alpha_slack = if tuning.alpha < 1.0 {
            ((1.0 - tuning.alpha) * 100.0).round().max(0.0) as u64
        } else {
            0
        };
        while let Some(Reverse((_, cost, y, x))) = queue.pop() {
            let pos = Point { x, y };
            if spent[index(pos)] != cost {
                continue;
            }
            let gap = range(pos, target);
            best = best.min((gap, cost, y, x));
            if gap == 0 || (attacking && gap == 1) {
                break;
            }
            for dir in Direction::ALL {
                let Some(next) = pos.neighbor(dir) else {
                    continue;
                };
                if range(origin, next) > radius || next == self.player || spent[index(next)] <= cost
                {
                    continue;
                }
                #[cfg(test)]
                debug_assert_eq!(
                    occ.has_monster(next),
                    self.zombies.iter().any(|z| z.position == next)
                );
                #[cfg(test)]
                debug_assert_eq!(occ.has_npc(next), self.npc_at(next).is_some());
                if occ.occupied(next) {
                    continue;
                }
                let Some(step) = self.monster_step_cost_open(actor, pos, next) else {
                    continue;
                };
                let crowded = tuning.mob_penalty > 0.0 && occ.crowded(next);
                #[cfg(test)]
                debug_assert_eq!(
                    crowded,
                    tuning.mob_penalty > 0.0
                        && self
                            .zombies
                            .iter()
                            .any(|z| z.position != actor.position && range(z.position, next) == 1)
                );
                let crowd = if crowded {
                    (tuning.mob_penalty * 100.0).round().clamp(0.0, 10_000.0) as u32
                } else {
                    0
                };
                let price = cost.saturating_add(step).saturating_add(crowd);
                if max_f_limit.is_some_and(|limit| {
                    price.saturating_add(u32::from(range(next, target)) * 100) > limit
                }) {
                    continue;
                }
                if price >= spent[index(next)] {
                    continue;
                }
                spent[index(next)] = price;
                first[index(next)] = if pos == origin {
                    next
                } else {
                    first[index(pos)]
                };
                let jitter = if alpha_slack > 0 {
                    let hash = u64::from(actor.spawn_index as u32).wrapping_mul(0x9e37_79b9)
                        ^ (u64::from(next.x) << 16)
                        ^ u64::from(next.y);
                    (hash % (alpha_slack + 1)) as u32
                } else {
                    0
                };
                queue.push(Reverse((
                    price.saturating_add(h(next)).saturating_add(jitter),
                    price,
                    next.y,
                    next.x,
                )));
            }
        }
        let (_, _, y, x) = best;
        let next = first[index(Point { x, y })];
        if next == origin {
            return None;
        }
        if occ.has_npc(next) {
            return None;
        }
        let real_cost = self.monster_step_cost_open(actor, origin, next)?;
        Some((next, real_cost))
    }
}
