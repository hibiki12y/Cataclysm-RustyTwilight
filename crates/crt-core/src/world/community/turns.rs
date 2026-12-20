//! Companion movement and combat share the live grid, monster list, doors
//! and loot. Housekeeping also runs for residents of unloaded settlements.
use super::{distance, Duty, Goal, QuestStatus, World};
use crate::{
    BodyPart, Direction, Freshness, InjuryKind, MonsterAttitude, Outcome, Point, ZombieKind,
    MOVES_PER_TURN,
};
use std::collections::{HashMap, HashSet, VecDeque};

const FORAGE_RADIUS: u16 = 8;

impl World<'_> {
    fn hostile_sees_player(&self, at: Point) -> bool {
        let d = distance(at, self.player);
        let range = if self.rpg_traits_enabled() {
            12 * self.survivor_visibility() / 100
        } else {
            12
        };
        u32::from(d) <= range && self.sees(at, self.player)
    }

    pub(in crate::world) fn has_active_npcs(&self) -> bool {
        self.npcs().any(|n| {
            n.zone == self.active_zone()
                && n.alive()
                && !self.is_vehicle_passenger(n.id)
                && ((n.hostile && self.hostile_sees_player(n.position))
                    || n.duty == Duty::Forage
                    || (n.duty == Duty::Follow && distance(n.position, self.player) > 1))
        })
    }

    pub(in crate::world) fn yield_square(&mut self, target: Point) {
        if let Some(id) = self.npc_at(target).map(|n| n.id) {
            self.npc_mut(id).position = self.player;
            self.enter_resident_web(id);
        }
    }

    pub(in crate::world) fn strike_npc(&mut self, target: Point) -> Outcome {
        if self
            .martial_weapon(self.weapon())
            .and_then(|kind| self.preview_weapon_attack(kind))
            .is_some_and(|a| !a.in_range(1))
        {
            return Outcome::Blocked;
        }
        let id = self.npc_at(target).expect("hostile NPC").id;
        let raw = if self.piloting_mech() {
            self.spend_mech_power(2);
            let mech = self.ridden_animal().expect("pilot");
            let stats = mech.melee_stats();
            let fixed = mech
                .definition
                .expect("mech")
                .combat
                .melee_damage
                .iter()
                .fold(0u16, |sum, u| sum.saturating_add(u.amount));
            fixed.saturating_add(self.roll_melee_dice(stats))
        } else {
            self.attack_damage()
        };
        let damage = raw.min(self.npc(id).expect("hostile NPC").hp);
        self.damage_dealt = damage;
        self.hurt_npc(id, damage);
        if self.npc(id).expect("hostile NPC").alive() {
            Outcome::Hit
        } else {
            #[cfg(feature = "lua")]
            if let Some(session) = &mut self.lua_session {
                session.notify_death(crate::mods::Event::NpcKilled);
            }
            Outcome::Killed
        }
    }

    /// An adjacent survivor can be attacked even while the player is outside
    /// night vision. The monster pays its own usual attack interval.
    pub(in crate::world) fn npc_melee_target(&self, actor: usize) -> Option<u32> {
        let z = &self.zombies[actor];
        if distance(z.position, self.player) <= 1
            || z.stats.melee_dice == 0
            || z.stats.melee_dice_sides == 0
            || z.definition
                .is_some_and(|d| d.flags.contains("IMMOBILE") || d.flags.contains("RIDEABLE_MECH"))
        {
            return None;
        }
        self.npcs()
            .find(|n| {
                n.alive()
                    && n.zone == self.active_zone()
                    && distance(z.position, n.position) == 1
                    && z.attitude(n.position) == MonsterAttitude::Attack
            })
            .map(|n| n.id)
    }

    pub(in crate::world) fn hurt_npc(&mut self, id: u32, damage: u16) {
        let n = self.npc_mut(id);
        n.hp = n.hp.saturating_sub(damage);
        if !n.alive() {
            self.release_resident_gear(id);
        }
    }

    pub(in crate::world) fn record_quest_kill(&mut self, kind: ZombieKind<'_>) {
        let Some(c) = self.community.as_mut() else {
            return;
        };
        let mon = self.map.catalog().monster_definition(kind.id());
        for n in &mut c.state.npcs {
            for q in n.quests_mut().filter(|q| q.status == QuestStatus::Active) {
                let def = &c.data.missions()[&q.id];
                let applies = match &def.goal {
                    Goal::KillType(id) => kind.id() == id,
                    Goal::KillSpecies(species) => mon.is_some_and(|m| m.species.contains(species)),
                    _ => false,
                };
                if applies && q.kills < def.kills {
                    q.kills += 1;
                }
            }
        }
    }

    pub(in crate::world) fn follow_across(&mut self, old: &str, departure: Point) {
        if self.community.is_none() {
            return;
        }
        let followers: Vec<_> = self
            .npcs()
            .filter(|n| n.alive() && n.zone == old && n.duty == Duty::Follow)
            .map(|n| (n.id, n.position, n.webbed))
            .collect();
        for (id, at, webbed) in followers {
            let landing =
                (webbed == 0 && self.boarded_vehicle().is_none() && distance(at, departure) <= 2)
                    .then(|| self.near_free(self.player, 1))
                    .flatten();
            if let Some(point) = landing {
                let zone = self.active_zone().to_owned();
                let n = self.npc_mut(id);
                n.position = point;
                n.zone = zone;
                n.moves = 0;
            } else {
                self.npc_mut(id).duty = Duty::Guard;
            }
        }
    }

    pub(in crate::world) fn advance_settlements(&mut self, start: u64) {
        self.record_visits();
        let Some(c) = self.community.as_mut() else {
            return;
        };
        let period = u64::from(super::super::needs::TICK);
        let ticks = self.elapsed_moves / period - start / period;
        let rates = self.map.catalog().needs_rates();
        let mut deceased = Vec::new();
        let mut failures = Vec::new();
        for n in &mut c.state.npcs {
            for _ in 0..ticks {
                if !n.alive() {
                    break;
                }
                if let Some(camp) = c
                    .state
                    .camps
                    .get_mut(&n.zone)
                    .filter(|_| matches!(n.duty, Duty::Settled | Duty::Forage))
                {
                    n.needs
                        .settle_tick(rates, &mut camp.food_kcal, &mut camp.water);
                } else {
                    n.needs.settle_tick(rates, &mut n.food_kcal, &mut n.water);
                }
                if n.needs.death.is_some() {
                    n.hp = 0;
                    deceased.push(n.id);
                }
            }
            // Check the whole book before applying failures. A lethal
            // timeout also fails other active jobs, even earlier slots.
            if c.state.events.is_some()
                && n.alive()
                && n.quests().any(|q| {
                    q.status == QuestStatus::Active
                        && q.deadline.is_some_and(|end| self.elapsed_moves > end)
                        && c.data.missions()[&q.id].events.lethal_failure
                })
            {
                n.hp = 0;
                deceased.push(n.id);
            }
            let dead = !n.alive();
            let id = n.id;
            for q in n.quests_mut().filter(|q| q.status == QuestStatus::Active) {
                if dead
                    || q.deadline
                        .is_some_and(|deadline| self.elapsed_moves > deadline)
                {
                    q.status = QuestStatus::Failed;
                    failures.push(id);
                }
            }
        }
        for id in failures {
            self.earn_trust(id, -3);
        }
        for id in deceased {
            self.release_resident_gear(id);
        }
    }

    pub(in crate::world) fn advance_npc_turn(&mut self) {
        let Some(c) = self.community.as_ref() else {
            return;
        };
        for id in 1..=c.state.npcs.len() as u32 {
            let npc = self.npc(id).expect("actor");
            if !npc.alive() || npc.zone != self.active_zone() || self.is_vehicle_passenger(id) {
                continue;
            }
            let (at, hostile, duty, strength) = (npc.position, npc.hostile, npc.duty, npc.strength);
            let (speed, might) = self.companion_bonuses(id);
            let strength = strength.saturating_add(might);
            // BN effects.json makes the mission infection permanent with
            // a speed penalty of 80 until the cure removes the effect.
            let infection = self
                .mission_rewards()
                .and_then(|r| r.residents.get(&id))
                .is_some_and(|r| r.infection);
            let pace = MOVES_PER_TURN
                .saturating_add(speed)
                .saturating_sub(if infection { 80 } else { 0 })
                .saturating_sub(npc.needs.speed_penalty())
                .saturating_sub(u32::from(npc.web_speed_penalty()))
                .max(25);
            let moves = npc.moves.saturating_add(pace).min(5_000_000);
            self.npc_mut(id).moves = moves;
            if moves < MOVES_PER_TURN {
                continue;
            }
            if let Some(index) = self.zombies.iter().position(|z| {
                distance(z.position, at) == 1 && z.attitude(at) == MonsterAttitude::Attack
            }) {
                self.npc_mut(id).moves -= MOVES_PER_TURN;
                let damage = strength.saturating_add(2);
                #[cfg(feature = "lua")]
                let maximum = self.zombies[index].max_hp();
                if self.zombies[index].hp > damage {
                    self.zombies[index].hp -= damage;
                } else if self.kill_monster(index) {
                    let n = self.npc_mut(id);
                    n.kills = n.kills.saturating_add(1);
                    #[cfg(feature = "lua")]
                    self.lua_rpg_kill(maximum, Some(id));
                }
                continue;
            }
            if hostile && distance(at, self.player) == 1 {
                self.npc_mut(id).moves -= MOVES_PER_TURN;
                let damage =
                    strength.saturating_sub(self.mutation_physical_armor(crate::DamageType::Bash));
                self.receive_damage(BodyPart::Torso, damage, InjuryKind::Bash);
                if self.hp == 0 {
                    return;
                }
            } else if duty == Duty::Forage {
                self.forage(id, at);
            } else if (duty == Duty::Follow || (hostile && self.hostile_sees_player(at)))
                && distance(at, self.player) > 1
            {
                self.walk_npc(id, at, self.player);
            } else {
                self.npc_mut(id).moves = 0;
            }
        }
    }

    fn walk_npc(&mut self, id: u32, from: Point, to: Point) {
        let Some(direction) = self
            .map
            .route_with(
                from,
                to,
                self.distance,
                MOVES_PER_TURN,
                self.occupied_mounts(),
                |cost, _| cost,
            )
            .and_then(|route| route.steps.first().copied())
        else {
            self.npc_mut(id).moves = 0;
            return;
        };
        let step = from.neighbor(direction).expect("route step");
        self.step_npc(id, from, step);
    }

    fn step_npc(&mut self, id: u32, from: Point, step: Point) {
        // npc::move_to pays for the attempt even on success. An idle NPC
        // does not call Character::wait_effects, and adjacent melee bypasses
        // move_to entirely.
        let npc = self.npc(id).expect("walker");
        if npc.webbed > 0 {
            let strength = npc.strength.saturating_add(self.companion_bonuses(id).1);
            self.npc_mut(id).moves -= MOVES_PER_TURN;
            self.struggle_resident_web(id, strength);
            return;
        }
        if step == self.player
            || self.npc_at(step).is_some()
            || self.zombies.iter().any(|z| z.position == step)
        {
            self.npc_mut(id).moves = 0;
            return;
        }
        if let Some(cost) = self.map.step_cost(from, step, self.distance) {
            if !self.npc_square_free(step) {
                self.npc_mut(id).moves = 0;
                return;
            }
            let n = self.npc_mut(id);
            if n.moves >= cost {
                n.moves -= cost;
                n.position = step;
                self.enter_resident_web(id);
            }
        } else if self.map.change_door(step, true) {
            self.refresh_senses();
            self.npc_mut(id).moves -= MOVES_PER_TURN;
        }
    }

    /// Search for an accessible square beside a cache, including when the
    /// cache itself is on a counter. The player and other actors can block a
    /// corridor. A nearer inaccessible meal must not stall the entire camp.
    fn forage_step(
        &self,
        at: Point,
        base: Point,
        provisions: &HashMap<Point, u64>,
    ) -> Option<(Point, Option<u64>)> {
        let mut seen = HashSet::from([at]);
        let mut queue = VecDeque::from([(at, at)]);
        let mut home = None;
        while let Some((p, first)) = queue.pop_front() {
            if distance(p, base) <= 1 && home.is_none() {
                home = Some((first, None));
                if provisions.is_empty() {
                    break;
                }
            }
            let neighbors = Direction::ALL.into_iter().filter_map(|d| p.neighbor(d));
            if let Some(item) = std::iter::once(p)
                .chain(neighbors.clone())
                .filter_map(|q| provisions.get(&q))
                .min()
            {
                return Some((first, Some(*item)));
            }
            for q in neighbors {
                if distance(q, base) > FORAGE_RADIUS
                    || !seen.insert(q)
                    || q == self.player
                    || self.npc_at(q).is_some()
                    || self.vehicle_at(q).is_some()
                    || self.zombies.iter().any(|z| z.position == q)
                    || !self.map.can_walk_or_open(q)
                    || self
                        .map
                        .at(q)
                        .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"))
                {
                    continue;
                }
                queue.push_back((q, if p == at { q } else { first }));
            }
        }
        home
    }

    fn forage(&mut self, id: u32, at: Point) {
        let base = self.camp().expect("settled").position;
        let mut provisions = HashMap::new();
        for (pos, item) in self.instances().filter_map(|it| {
            let pos = it.position?;
            if distance(pos, base) > FORAGE_RADIUS
                || !self
                    .map
                    .at(pos)
                    .is_some_and(|cell| !super::super::items::has_flag(cell, "SEALED"))
            {
                return None;
            }
            let food = self.food_for_npc(it.id)?;
            (food.freshness != Freshness::Rotten
                && !food.stats.unsafe_to_eat
                && (food.stats.effective_kcal() > 0 || food.stats.quench > 0))
                .then_some((pos, it.id))
        }) {
            let oldest = provisions.entry(pos).or_insert(item);
            *oldest = (*oldest).min(item);
        }
        let Some((step, item)) = self.forage_step(at, base, &provisions) else {
            // A new wall may have cut off the return trip. Keep the cargo
            // with its carrier until the player can lead them home.
            let npc = self.npc_mut(id);
            npc.duty = Duty::Guard;
            npc.moves = 0;
            return;
        };
        if step != at {
            self.step_npc(id, at, step);
        } else if let Some(item) = item {
            let food = self.food_for_npc(item).expect("selected provision");
            self.remove_portion(item, food);
            let n = self.npc_mut(id);
            n.food_kcal = n
                .food_kcal
                .saturating_add(food.stats.effective_kcal().max(0) as u32);
            n.water = n.water.saturating_add(food.stats.quench.max(0) as u32);
            n.moves -= MOVES_PER_TURN;
        } else {
            let zone = self.active_zone().to_owned();
            let n = self.npc_mut(id);
            n.duty = Duty::Settled;
            n.moves = 0;
            let food = std::mem::take(&mut n.food_kcal);
            let water = std::mem::take(&mut n.water);
            let camp = self
                .community
                .as_mut()
                .expect("enabled")
                .state
                .camps
                .get_mut(&zone)
                .expect("settled");
            camp.food_kcal = camp.food_kcal.saturating_add(food);
            camp.water = camp.water.saturating_add(water);
        }
    }
}
