//! Companion movement and combat share the live grid, monster list, doors
//! and loot. Housekeeping also runs for residents of unloaded settlements.
use super::features::{Actor, Feature, Turn};
use super::{distance, Community, Duty, Goal, Npc, Quest, QuestStatus, World, FEATURES};
use crate::{
    world::{
        combat::{combined, Impact, Target},
        death::KillCredit,
        vehicles::{Walker, OPEN_MOVES},
    },
    AttackReport, AttackSource, BodyPart, Combatant, DamageReport, DamageType, DamageUnit,
    Direction, Freshness, HitResult, InjuryKind, MonsterAttitude, Outcome, Point, ZombieKind,
    MOVES_PER_TURN,
};
use anyhow::ensure;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const FORAGE_RADIUS: u16 = 8;

pub(super) const NEEDS: Feature = Feature {
    name: "needs",
    check: Some(|case| case.npc.needs.validate(case.npc.hp)),
    pass: |w, id, start| w.live_on_stores(id, start),
    ..Feature::NONE
};

/// The progress of a job is checked against the mission history.
pub(super) const JOBS: Feature = Feature {
    name: "jobs",
    pass: |w, id, _| w.expire_jobs(id),
    ..Feature::NONE
};

pub(super) const DECKS: Feature = Feature {
    name: "decks",
    pass: |w, id, _| w.follow_over_decks(id),
    ..Feature::NONE
};

pub(super) const BRAWL: Feature = Feature {
    name: "brawl",
    act: |w, actor| {
        if w.resident_judges() {
            return None;
        }
        w.strike_neighbor(actor)
    },
    ..Feature::NONE
};

pub(super) const FORAGE: Feature = Feature {
    name: "forage",
    check: Some(|case| {
        ensure!(
            !matches!(case.npc.duty, Duty::Settled | Duty::Forage)
                || case.saved.camps.contains_key(&case.npc.zone),
            "missing NPC camp"
        );
        Ok(())
    }),
    busy: |_, npc| npc.duty == Duty::Forage,
    act: |w, &Actor { id, at, .. }| {
        (w.resident(id).duty == Duty::Forage).then(|| {
            w.forage(id, at);
            Turn::Done
        })
    },
    ..Feature::NONE
};

pub(super) const WALK: Feature = Feature {
    name: "walk",
    check: Some(|case| {
        let npc = case.npc;
        ensure!(
            npc.duty != Duty::Follow
                || !npc.alive()
                || npc.zone == case.world.active_zone()
                // The vehicles come later, and check it then.
                || case.world.vehicles_enabled()
                    && case.world.in_wave(crate::world::gates::VEH_DECKS),
            "stranded follower"
        );
        Ok(())
    }),
    busy: |w, npc| {
        (!w.resident_judges() && npc.hostile && w.hostile_sees_player(npc))
            || w.companion_strays(npc)
    },
    act: |w, &Actor { id, at, .. }| {
        let npc = w.resident(id);
        let walks = w.companion_strays(npc)
            || (!w.resident_judges()
                && npc.hostile
                // A slanted wall between them keeps him from striking.
                && (distance(at, w.player) > 1 || w.vehicle_wall(at, w.player))
                && w.hostile_sees_player(npc));
        walks.then(|| {
            w.walk_npc(id, at, w.player);
            Turn::Done
        })
    },
    ..Feature::NONE
};

fn overdue(q: &Quest, now: u64) -> bool {
    q.status == QuestStatus::Active && q.deadline.is_some_and(|end| now > end)
}

impl World<'_> {
    fn hostile_sees_player(&self, npc: &Npc) -> bool {
        let at = npc.position;
        let d = distance(at, self.player);
        let range = if self.blind_resident(npc) {
            1
        } else if self.rpg_traits_enabled() {
            12 * self.survivor_visibility() / 100
        } else {
            12
        };
        u32::from(d) <= range && self.sees(at, self.player)
    }

    fn companion_strays(&self, n: &Npc) -> bool {
        if self.orders_enabled() {
            self.orders_companion_strays(n)
        } else {
            n.duty == Duty::Follow && distance(n.position, self.player) > 1
        }
    }

    /// Awake on the player's floor and free to move.
    fn takes_turns(&self, n: &Npc) -> bool {
        n.alive() && n.zone == self.active_zone() && !self.is_vehicle_passenger(n.id)
    }

    pub(in crate::world) fn has_active_npcs(&self) -> bool {
        self.npcs().any(|n| {
            self.takes_turns(n)
                && FEATURES
                    .iter()
                    .any(|f| f.name != "survival" && (f.busy)(self, n))
        }) || self.npcs().any(|n| {
            self.takes_turns(n)
                && FEATURES
                    .iter()
                    .find(|f| f.name == "survival")
                    .is_some_and(|f| (f.busy)(self, n))
        })
    }

    pub(in crate::world) fn yield_square(&mut self, target: Point) {
        if let Some(id) = self.npc_at(target).map(|n| n.id) {
            self.npc_mut(id).position = self.player;
            self.spoil_aim(id);
            self.enter_resident_web(id);
        }
    }

    pub(in crate::world) fn strike_npc(&mut self, target: Point, cost: &mut u32) -> Outcome {
        self.strike_person(target, cost, false)
    }

    /// A blow from afar uses no technique and no mech.
    pub(in crate::world) fn strike_person(
        &mut self,
        target: Point,
        cost: &mut u32,
        reach: bool,
    ) -> Outcome {
        let from_afar = reach.then(|| {
            let (dx, dy) = self.melee_delta(target);
            dx.abs().max(dy.abs()) as u16
        });
        if self
            .martial_weapon(self.weapon())
            .and_then(|kind| self.attack_on_a_person(kind, from_afar))
            .is_some_and(|a| !a.in_range(from_afar.unwrap_or(1)))
        {
            return Outcome::Blocked;
        }
        let id = self.npc_at(target).expect("hostile NPC").id;
        let piloting = self.piloting_mech();
        if piloting {
            self.spend_mech_power(2);
        }
        let lesson = self.swing_lesson(self.weapon(), from_afar);
        if self.residents_defend() {
            let (mut report, swings) = self.swing_at_resident(id, from_afar);
            if report.part.is_none() {
                self.record_blow(report);
                self.damage_dealt = 0;
                // The world adds the stumble itself without a choice of
                // techniques.
                if self.martial_selection_enabled() && !piloting {
                    *cost = cost.saturating_add(self.stumble_cost());
                }
                self.practice_swing(lesson, false);
                return Outcome::Missed;
            }
            let now = self.elapsed_moves;
            // Fangs and horns come after the blow hits and before its damage.
            let (natural, landed) = self.natural_attacks_on_resident(id);
            if self.resident(id).alive() {
                self.damage_dealt = natural
                    .saturating_add(self.hit_resident_swings(id, report, swings, false, true, now));
            } else {
                // The resident is dead: the record stays, without damage.
                report.damage = swings
                    .into_iter()
                    .map(|s| {
                        let raw = s.value();
                        DamageReport {
                            kind: s.kind,
                            raw,
                            blocked: 0,
                            dealt: 0,
                            flared: crate::world::Flared::None,
                        }
                    })
                    .collect();
                report.cap_damage(0);
                self.record_blow(report);
                self.damage_dealt = natural;
            }
            if let Some(practice) = landed {
                self.practice("unarmed", practice, 10);
            }
        } else {
            let (attacker, units) = if piloting {
                let mech = self.ridden_animal().expect("pilot");
                let stats = mech.melee_stats();
                let mech = mech.definition.expect("mech");
                let bash = self.roll_melee_dice(stats);
                (
                    Combatant::Monster(mech.id.clone()),
                    combined(&mech.combat.melee_damage, bash),
                )
            } else if self.combat_enabled() {
                let unit = |row: DamageReport| DamageUnit {
                    kind: row.kind,
                    amount: row.raw,
                    penetration: 0,
                };
                let swing = self.average_swing(self.weapon());
                (Combatant::Player, swing.into_iter().map(unit).collect())
            } else {
                (Combatant::Player, combined(&[], self.attack_damage()))
            };
            let mut blow = AttackReport::landed(attacker, self.combatant(Target::Resident(id)));
            // Fangs and horns come after the blow hits and before its damage.
            let (natural, landed) = self.natural_attacks_on_resident(id);
            if self.resident(id).alive() {
                self.damage_dealt =
                    natural.saturating_add(self.hit_resident(id, blow, Impact::ordinary(&units)));
            } else {
                // The resident is dead: the record stays, without damage.
                blow.damage.extend(Impact::ordinary(&units).unarmored());
                blow.cap_damage(0);
                self.record_blow(blow);
                self.damage_dealt = natural;
            }
            if let Some(practice) = landed {
                self.practice("unarmed", practice, 10);
            }
        }
        // Nothing for a pilot, which practice_swing sees itself.
        self.practice_swing(lesson, true);
        if self.npc(id).expect("hostile NPC").alive() {
            Outcome::Hit
        } else if self.is_hallu_npc_id(id) {
            Outcome::Killed
        } else {
            // A mech strikes for its pilot, and BN's event needs a
            // character as the killer (`npc.cpp:2821`).
            if !self.piloting_mech() {
                let name = self.npc(id).expect("hostile NPC").name.clone();
                self.happened(crate::Happening::KillPerson { name });
            }
            self.notify_npc_killed();
            Outcome::Killed
        }
    }

    /// The natural attacks of the survivor on a resident. Returns the health
    /// that was lost and the practice if any attack landed.
    fn natural_attacks_on_resident(&mut self, id: u32) -> (u16, Option<u32>) {
        if !self.natural_body() || !self.combat_enabled() || self.piloting_mech() {
            return (0, None);
        }
        let defends = self.residents_defend();
        let now = self.elapsed_moves;
        let accuracy = defends.then(|| self.natural_accuracy(now));
        let size = if defends {
            self.mounts.map_or(0, |_| self.rider_size().0)
        } else {
            0
        };
        let mut rolls = self.combat_state().rolls;
        let selected = self.natural_attacks(&mut rolls);
        if defends {
            self.combat_state().rolls = rolls;
        }
        let mut lost = 0_u16;
        let mut landed = false;
        for attack in selected {
            if !self.resident(id).alive() {
                break;
            }
            if let Some(accuracy) = accuracy {
                let attack_roll = (crate::world::combat::hit_roll(
                    &mut self.combat_state().rolls,
                    accuracy,
                ) * 0.8) as i32;
                let mut report = self.face(id, Combatant::Player, attack_roll, size, now);
                report.mutation = Some(attack.strike());
                if report.result == HitResult::Hit {
                    let swings = attack.swings();
                    lost = lost.saturating_add(
                        self.hit_resident_swings(id, report, swings, false, true, now),
                    );
                    landed = true;
                } else {
                    self.record_blow(report);
                }
            } else {
                let target = self.combatant(Target::Resident(id));
                let mut report = AttackReport::landed(Combatant::Player, target);
                report.mutation = Some(attack.strike());
                let units = attack.units();
                lost = lost.saturating_add(self.hit_resident(id, report, Impact::ordinary(&units)));
                landed = true;
            }
        }
        let practice = if defends {
            landed.then(|| self.combat_state().rolls.below(11) as u32)
        } else {
            let practice = landed.then(|| rolls.below(11) as u32);
            self.combat_state().rolls = rolls;
            practice
        };
        (lost, practice)
    }

    /// Tell the mods that the survivor killed a resident.
    pub(in crate::world) fn notify_npc_killed(&mut self) {
        #[cfg(feature = "lua")]
        if let Some(session) = &mut self.lua_session {
            session.notify_committed(crate::mods::Event::NpcKilled);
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

    /// Apply a hit's damage, armor, pain and wounds to a resident without
    /// recording a combat report.
    pub(in crate::world) fn wound_resident(
        &mut self,
        id: u32,
        report: &mut AttackReport,
        impact: Impact<'_>,
    ) -> u16 {
        if self.vanish_hallu_npc(id) {
            return 0;
        }
        match report.part {
            Some(part)
                if report.source == AttackSource::Projectile
                    && self.in_wave(crate::gates::COMBAT_LINE_OF_FIRE) =>
            {
                report.damage.extend(self.resident_armor(id, part, &impact));
            }
            _ => report.damage.extend(impact.unarmored()),
        }
        self.pain_of_blow(id, report);
        let lost = if report.part.is_some() && self.residents_defend() {
            let now = self.elapsed_moves;
            self.wound(id, report, false, now)
        } else {
            // A blow without a known part takes the torso.
            let part = report.part.unwrap_or(BodyPart::Torso);
            let lost = report.cap_damage(self.resident(id).part_hp(part));
            self.hurt_part(id, part, lost);
            lost
        };
        if self.in_wave(2) {
            // A dead passenger leaves the seat free.
            self.release_dead_riders();
        }
        if self.resident(id).alive() {
            if let Some(part) = report.part {
                self.jolt(id, part);
            }
        }
        lost
    }

    /// The hit of a shot or another attack on a resident that has a report.
    /// A melee attack that the resident can dodge goes to
    /// [`World::hit_resident_swings`]. Return the lost health.
    pub(in crate::world) fn hit_resident(
        &mut self,
        id: u32,
        mut report: AttackReport,
        impact: Impact<'_>,
    ) -> u16 {
        let lost = self.wound_resident(id, &mut report, impact);
        self.record_blow(report);
        lost
    }

    /// Lost health without a report, such as from hunger. New attacks use
    /// [`World::hit_resident`].
    pub(in crate::world) fn hurt_npc(&mut self, id: u32, damage: u16) {
        if self.vanish_hallu_npc(id) {
            return;
        }
        self.pain_of_loss(id, damage);
        self.hurt_part(id, BodyPart::Torso, damage);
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
        let orders = self.orders_enabled();
        if orders {
            let on_old: Vec<u32> = self
                .npcs()
                .filter(|n| n.alive() && n.zone == old)
                .map(|n| n.id)
                .collect();
            for id in on_old {
                self.set_order_rest(id, None);
            }
        }
        let stairs = self.in_wave(super::super::gates::NPC_SURVIVAL)
            && crate::overmap::LevelCoord::from_zone_id(old)
                .zip(crate::overmap::LevelCoord::from_zone_id(self.active_zone()))
                .is_some_and(|(a, b)| a.region == b.region && a.z != b.z);
        let decks = self.vehicle_at(self.player).is_some_and(|v| v.has_decks());
        let max_gap = if stairs || decks { 4 } else { 2 };
        // Who is on a deck above or below the old floor stays behind with it.
        let left =
            |n: &&Npc| n.zone == old || n.zone != self.active_zone() && !self.follows_on_deck(n);
        let followers: Vec<_> = self
            .npcs()
            .filter(|n| n.alive() && n.duty == Duty::Follow)
            .filter(left)
            // Who has a seat in the vehicle of the survivor keeps it.
            .filter(|n| !self.is_vehicle_passenger(n.id))
            .map(|n| {
                let busy = orders && self.companion_has_order_or_rest(n);
                (n.id, n.zone.clone(), n.position, n.webbed, busy)
            })
            .collect();
        for (id, from, at, webbed, busy) in followers {
            let landing = (!busy
                && from == old
                && webbed == 0
                && self.boarded_vehicle().is_none()
                && distance(at, departure) <= max_gap)
                .then(|| {
                    let deck = self.near_on_deck(self.player);
                    if deck.is_some() || self.on_upper_deck() {
                        return deck;
                    }
                    self.near_free(self.player, 1).or_else(|| {
                        stairs.then(|| {
                            self.near_free(self.player, 2)
                                .or_else(|| self.near_free(self.player, 3))
                        })?
                    })
                })
                .flatten();
            if let Some(point) = landing {
                let zone = self.active_zone().to_owned();
                if orders {
                    self.clear_orders_on_leave(id);
                }
                self.move_to_floor(id, zone, point);
            } else if !self.follows_on_deck(self.resident(id)) {
                let hostile = self.resident(id).hostile;
                self.npc_mut(id).duty = Duty::Guard;
                if orders
                    && !hostile
                    && self.companion_place(id).is_none()
                    && self.zone_map(&from).is_some_and(|m| m.at(at).is_some())
                {
                    self.set_order_place(id, Some(at));
                }
            }
        }
    }

    /// Somebody arrives on another floor and has no turn left there.
    pub(in crate::world) fn move_to_floor(&mut self, id: u32, zone: String, at: Point) {
        let n = self.npc_mut(id);
        n.position = at;
        n.zone = zone;
        n.moves = 0;
        self.forget_move_debt(id);
        self.spoil_aim(id);
    }

    pub(in crate::world) fn advance_settlements(&mut self, start: u64) {
        self.record_visits();
        for id in 1..=self.npcs().count() as u32 {
            for feature in FEATURES {
                (feature.pass)(self, id, start);
            }
        }
    }

    fn live_on_stores(&mut self, id: u32, start: u64) {
        if self.is_hallu_npc_id(id) {
            return;
        }
        if self.in_wave(crate::world::gates::NPC_SURVIVAL) {
            return self.live(id, start);
        }
        let period = u64::from(super::super::needs::TICK);
        let mut now = (start / period + 1) * period;
        let rates = self.map.catalog().needs_rates();
        while now <= self.elapsed_moves {
            let asleep = self.companion_sleep_state(id);
            let state = &mut self.community.as_mut().expect("enabled").state;
            let n = &mut state.npcs[id as usize - 1];
            if n.hp == 0 {
                return;
            }
            let (food, water) = match n.duty {
                Duty::Settled | Duty::Forage => state.camps.get_mut(&n.zone),
                Duty::Guard | Duty::Follow => None,
            }
            .map_or((&mut n.food_kcal, &mut n.water), |camp| {
                (&mut camp.food_kcal, &mut camp.water)
            });
            n.needs.settle_tick(rates, food, water, asleep);
            if n.needs.death.is_some() {
                return self.hurt_npc(id, u16::MAX);
            }
            self.companion_sleep_tick(id, now);
            now += period;
        }
    }

    fn expire_jobs(&mut self, id: u32) {
        let now = self.elapsed_moves;
        let Community { state, data, .. } = self.community.as_ref().expect("enabled");
        let n = &state.npcs[id as usize - 1];
        // Check the whole book before applying failures. A lethal
        // timeout also fails other active jobs, even earlier slots.
        if state.events.is_some()
            && n.alive()
            && n.quests()
                .any(|q| overdue(q, now) && data.missions()[&q.id].events.lethal_failure)
        {
            self.hurt_npc(id, u16::MAX);
        }
        self.fail_jobs(id, now);
    }

    /// Fail the jobs that ran out, and every running job of a dead resident.
    fn fail_jobs(&mut self, id: u32, now: u64) {
        let n = self.npc_mut(id);
        let dead = !n.alive();
        let mut failures = 0;
        for q in n.quests_mut() {
            if overdue(q, now) || (dead && q.status == QuestStatus::Active) {
                q.status = QuestStatus::Failed;
                failures += 1;
            }
        }
        for _ in 0..failures {
            self.earn_trust(id, -3);
        }
    }

    /// End what a dead or hostile resident cannot keep: the conversation and,
    /// for the dead, the running jobs. A save with either of them is refused.
    /// The clock calls this last, and so do the actions that can end without
    /// it, such as the collapse that also kills the survivor, and those that
    /// hurt after their time, such as the shutters of the ranch.
    pub(in crate::world) fn settle_residents(&mut self) {
        let now = self.elapsed_moves;
        for id in 1..=self.npcs().count() as u32 {
            let npc = self.resident(id);
            let dead = !npc.alive();
            if dead || npc.hostile {
                self.drop_mission_talk(id);
            }
            if dead {
                self.fail_jobs(id, now);
            }
        }
    }

    pub(in crate::world) fn advance_npc_turn(&mut self) {
        const NPC_PARALLEL_THRESHOLD: usize = 3;
        struct NpcSpecPlan {
            id: u32,
            combat: Option<super::combat::CombatSpec>,
            way_to: Option<super::survival::WayToSpec>,
        }
        let eligible: Vec<u32> = (1..=self.npcs().count() as u32)
            .filter(|&id| {
                let npc = self.resident(id);
                self.takes_turns(npc) && !self.is_hallu_npc_id(id)
            })
            .collect();
        let speculative: Vec<NpcSpecPlan> = if eligible.len() >= NPC_PARALLEL_THRESHOLD {
            let opts = self.parallel_options().with_grain(1);
            crate::parallel::par_map_indexed(&eligible, opts, |_, &id| NpcSpecPlan {
                id,
                combat: self.speculate_combat(id),
                way_to: self.speculate_way_to(id),
            })
        } else {
            Vec::new()
        };
        for id in 1..=self.npcs().count() as u32 {
            let npc = self.resident(id);
            if !self.takes_turns(npc) {
                continue;
            }
            if self.is_hallu_npc_id(id) {
                self.npc_mut(id).moves = 0;
                continue;
            }
            let (at, strength) = (npc.position, npc.strength);
            let might = self.companion_bonuses(id).1;
            let pace = self.resident_pace(id);
            let pace = self.pay_move_debt(id, pace);
            let moves = self.resident(id).moves.saturating_add(pace).min(5_000_000);
            self.npc_mut(id).moves = moves;
            let low = moves < MOVES_PER_TURN;
            if low && !self.gun_ready(id) {
                continue;
            }
            let npc_name = self.resident(id).name.clone();
            self.lua_npc_turn(id, &npc_name);
            let actor = Actor {
                id,
                at,
                strength: strength.saturating_add(might),
            };
            let spec = speculative
                .binary_search_by_key(&id, |s| s.id)
                .ok()
                .map(|i| &speculative[i]);
            if low {
                if self.combat_turn_with(&actor, spec.and_then(|s| s.combat.as_ref()))
                    == Some(Turn::Murder)
                {
                    return;
                }
                continue;
            }
            match FEATURES.iter().find_map(|f| match f.name {
                "combat" => self.combat_turn_with(&actor, spec.and_then(|s| s.combat.as_ref())),
                "survival" => self.look_after_with(&actor, spec.and_then(|s| s.way_to.as_ref())),
                _ => (f.act)(self, &actor),
            }) {
                Some(Turn::Done) => {}
                Some(Turn::Murder) => return,
                None => {
                    self.idle_gun_work(id);
                    self.npc_mut(id).moves = 0;
                }
            }
        }
    }

    /// The moves that a resident gains in a second.
    pub(super) fn resident_pace(&self, id: u32) -> u32 {
        let npc = self.resident(id);
        // BN effects.json makes the mission infection permanent with
        // a speed penalty of 80 until the cure removes the effect.
        let infection = self
            .mission_rewards()
            .and_then(|r| r.residents.get(&id))
            .is_some_and(|r| r.infection);
        MOVES_PER_TURN
            .saturating_add(self.companion_bonuses(id).0)
            .saturating_sub(if infection { 80 } else { 0 })
            .saturating_sub(npc.needs.speed_penalty())
            .saturating_sub(u32::from(npc.web_speed_penalty()))
            .saturating_sub(npc.ail_speed_penalty(self.elapsed_moves))
            .max(25)
    }

    pub(super) fn resident(&self, id: u32) -> &Npc {
        self.npc(id).expect("registered NPC")
    }

    /// A monster within reach comes first, then a hostile strikes the player.
    fn strike_neighbor(&mut self, &Actor { id, at, strength }: &Actor) -> Option<Turn> {
        if let Some(index) = self.zombies.iter().position(|z| {
            distance(z.position, at) == 1
                && z.attitude(at) == MonsterAttitude::Attack
                && !self.vehicle_wall(at, z.position)
        }) {
            self.npc_mut(id).moves -= MOVES_PER_TURN;
            let damage = strength.saturating_add(2);
            let foe = &self.zombies[index];
            // BN says nothing of a fight between others that nobody sees. A
            // record would also wake a sleeper, even one in the next square.
            let witnessed = !self.asleep() && !self.attacker_unseen(at);
            let mut blow = AttackReport::landed(
                Combatant::Resident(id),
                self.combatant(Target::Monster(foe.spawn_index)),
            );
            blow.damage.push(DamageReport {
                kind: DamageType::Bash,
                raw: damage,
                blocked: 0,
                dealt: damage.min(foe.hp),
                flared: crate::world::Flared::None,
            });
            self.resident_hits_monster(id, index, blow, u32::from(damage), witnessed);
            return Some(Turn::Done);
        }
        if !self.resident(id).hostile
            || distance(at, self.player) != 1
            || self.vehicle_wall(at, self.player)
        {
            return None;
        }
        self.npc_mut(id).moves -= MOVES_PER_TURN;
        // Worn armor does not count here yet: the NPC combat packages add it.
        let (raw, damage) = if self.natural_body() {
            let unit = DamageUnit {
                kind: DamageType::Bash,
                amount: strength,
                penetration: 0,
            };
            let part = BodyPart::Torso;
            let left = self.passive_protect(part.into(), part, &unit, f32::from(strength), 100);
            let raw = f64::from(strength) * self.bone_factor(unit.kind);
            let row = DamageReport::absorbed(unit.kind, raw, left, 1.0);
            (row.raw, row.dealt)
        } else {
            let armor = self.mutation_physical_armor(DamageType::Bash);
            (strength, strength.saturating_sub(armor))
        };
        let mut blow = AttackReport::landed(Combatant::Resident(id), Combatant::Player);
        blow.unseen_attacker = self.attacker_unseen(at);
        blow.part = Some(BodyPart::Torso);
        let before = self.damage_taken;
        self.receive_damage(BodyPart::Torso, damage, InjuryKind::Bash);
        let row = DamageReport {
            kind: DamageType::Bash,
            raw,
            blocked: raw - damage,
            dealt: damage,
            flared: crate::world::Flared::None,
        };
        blow.damage.push(row);
        blow.cap_damage(self.damage_taken.saturating_sub(before));
        self.record_blow(blow);
        // BN on_hit: the melee skill of the resident is the lesson.
        let melee = self.community.as_ref().and_then(|c| {
            let mut skills = c.teacher_levels(self.resident(id))?;
            skills
                .find(|&(skill, ..)| skill == "melee")
                .map(|row| row.2)
        });
        self.practice_failed_dodge(
            crate::world::combat::Contact::Contest.struck(f32::from(melee.unwrap_or(0))),
        );
        Some(if self.hp == 0 {
            Turn::Murder
        } else {
            Turn::Done
        })
    }

    /// A resident's blow that struck a monster: the kill is theirs, under the
    /// survivor's credit so that the sum of their kills stays within reach.
    pub(in crate::world) fn resident_hits_monster(
        &mut self,
        id: u32,
        index: usize,
        mut blow: AttackReport,
        damage: u32,
        witnessed: bool,
    ) -> crate::world::combat::Passed {
        #[cfg(feature = "lua")]
        let maximum = self.zombies[index].max_hp();
        let mut blasts = Default::default();
        let outcome = self.land_blow(index, crate::world::mood::Culprit::Character, |world| {
            world.hit_in(index, damage, KillCredit::Shared, &mut blasts)
        });
        if outcome == Outcome::Blocked {
            blow.cap_damage(0);
        }
        if outcome == Outcome::Hit && self.resident_judges() {
            self.bleed_from_hit(index, &blow.damage);
        }
        let passed = crate::world::combat::Passed::of(&blow.damage);
        if witnessed {
            self.record_blow(blow);
        }
        blasts.resolve(self);
        if outcome == Outcome::Killed {
            let n = self.npc_mut(id);
            n.kills = n.kills.saturating_add(1);
            #[cfg(feature = "lua")]
            self.lua_rpg_kill(maximum, Some(id));
        }
        passed
    }

    pub(super) fn walk_npc(&mut self, id: u32, from: Point, to: Point) {
        let doors = self.in_wave(crate::world::gates::VEH_ACCESS_DOORS);
        let decks = self.vehicle_decks(Walker::Npc);
        let extra = self.order_avoid_squares(id, from, to, true);
        let pricer = self.resident_pricer(id);
        let Some(direction) = self
            .map
            .route_with(
                from,
                to,
                self.distance,
                MOVES_PER_TURN,
                self.occupied_mounts().filter(|_| !doors).chain(extra),
                self.in_wave(crate::world::gates::W_LOCKS),
                pricer,
                (&decks, &|a, b| self.vehicle_wall(a, b)),
            )
            .and_then(|route| route.steps.first().copied())
        else {
            self.npc_mut(id).moves = 0;
            return;
        };
        let step = from.neighbor(direction).expect("route step");
        self.step_npc(id, from, step);
    }

    pub(in crate::world) fn step_npc(&mut self, id: u32, from: Point, step: Point) {
        self.move_resident(id, from, step, false);
    }

    /// A companion asked to move aside can spend the next turn's moves.
    /// Normal AI movement still waits for enough accumulated moves.
    pub(super) fn move_resident(&mut self, id: u32, from: Point, step: Point, immediate: bool) {
        // npc::move_to pays for the attempt even on success. An idle NPC
        // does not call Character::wait_effects, and adjacent melee bypasses
        // move_to entirely.
        let npc = self.npc(id).expect("walker");
        if npc.webbed > 0 {
            let strength = npc.strength.saturating_add(self.companion_bonuses(id).1);
            self.spend_moves(id, MOVES_PER_TURN);
            self.spoil_aim(id);
            self.struggle_resident_web(id, strength);
            return;
        }
        let step = self.resident_stumble(id, from, step);
        if step == from {
            self.npc_mut(id).moves = 0;
            return;
        }
        // BN asks the wall of a slanted vehicle before it looks at who is
        // behind it.
        if self.vehicle_wall(from, step)
            || step == self.player
            || self.npc_at(step).is_some()
            || self.zombies.iter().any(|z| z.position == step)
        {
            self.spoil_aim(id);
            self.npc_mut(id).moves = 0;
            return;
        }
        #[cfg(feature = "lua")]
        if !self.lua_try_move_npc(id, from, step) {
            self.npc_mut(id).moves = 0;
            return;
        }
        let doors = self.in_wave(crate::world::gates::VEH_ACCESS_DOORS);
        let cost = self.resident_step_cost(id, from, step);
        if let Some(cost) = cost {
            if !self.npc_can_enter(step) {
                self.spoil_aim(id);
                self.npc_mut(id).moves = 0;
                return;
            }
            if immediate || self.resident(id).moves >= cost {
                self.spend_moves(id, cost);
                self.npc_mut(id).position = step;
                self.spoil_aim(id);
                self.enter_resident_web(id);
                self.resident_slips(id);
                self.maybe_close_door(id, from);
            }
        } else if doors && self.vehicle_at(step).is_some() {
            self.spoil_aim(id);
            if self.move_door(from, step, true, Walker::Npc) {
                self.spend_moves(id, OPEN_MOVES);
            } else {
                self.npc_mut(id).moves = 0;
            }
        } else if !self.may_open(step, from) {
            self.spoil_aim(id);
            self.npc_mut(id).moves = 0;
        } else if self.map.change_door(step, true) {
            self.refresh_senses();
            self.spoil_aim(id);
            self.spend_moves(id, MOVES_PER_TURN);
        }
    }

    /// Search for an accessible square beside a cache, including when the
    /// cache itself is on a counter. The player and other actors can block a
    /// corridor. A nearer inaccessible meal must not stall the entire camp.
    pub(in crate::world) fn forage_step(
        &self,
        at: Point,
        base: Point,
        provisions: &BTreeMap<Point, u64>,
    ) -> Option<(Point, Option<u64>)> {
        let mut seen = BTreeSet::from([at]);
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
                // BN takes nothing through the wall of a slanted vehicle.
                .chain(neighbors.clone().filter(|&q| !self.vehicle_wall(p, q)))
                .filter_map(|q| provisions.get(&q))
                .min()
            {
                return Some((first, Some(*item)));
            }
            for q in neighbors {
                if distance(q, base) > FORAGE_RADIUS
                    // Another square can still lead there.
                    || self.vehicle_wall(p, q)
                    || !seen.insert(q)
                    || q == self.player
                    || self.npc_at(q).is_some()
                    || self.zombies.iter().any(|z| z.position == q)
                    || if self.vehicle_at(q).is_some() {
                        self.foothold(q).is_none() && !self.npc_can_open(q)
                    } else {
                        !self.map.can_walk_or_open(q)
                            || !self.may_open(q, p)
                                && self.map.at(q).and_then(crate::Cell::move_cost).is_none()
                    }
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
        let mut provisions = BTreeMap::new();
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
                && !self.resident_refuses(it.id)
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
