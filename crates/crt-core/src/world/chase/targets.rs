//! Monsters of hostile factions choose each other as targets
//! (monster::compute_plan and monster::rate_target, src/monmove.cpp).
//!
//! No target is saved. It follows from the world and is asked again before
//! each action, so the choice draws no random number. Only the square that a
//! monster walks to is kept, in `Monster::last_seen`.

use super::{range, World, MEMORY, SCALE};
use crate::attitude::{flees, stance, Stance};
use crate::world::combat::Target;
use crate::world::{gates, Monster};
use crate::{AttackReport, Combatant, Distance, FactionRelation, MonsterAttitude, Point};
use anyhow::{ensure, Result};

/// How much a monster wants a target: the smaller distance / power wins.
/// Only a PRIORITIZE_TARGETS monster weighs targets, so for others the power
/// is always one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) struct Rating {
    pub(super) distance: u16,
    pub(super) power: i8,
}

impl Rating {
    pub(super) fn better_than(self, other: Self) -> bool {
        i32::from(self.distance) * i32::from(other.power)
            < i32::from(other.distance) * i32::from(self.power)
    }

    /// Whether a monster takes this target when no survivor is in sight. A
    /// clever one starts from a rating of 8.6, another from its sight.
    pub(super) fn within_reach(self, clever: bool, sight: u16) -> bool {
        if clever {
            5 * i32::from(self.distance) < 43 * i32::from(self.power)
        } else {
            self.distance < sight
        }
    }
}

/// monster::power_rating: the size class less one, two more for a machine
/// and two more for a monster that is hostile to the one who asks.
pub(in crate::world) fn monster_power(size_penalty: i16, electronic: bool, hostile: bool) -> i8 {
    let size = match size_penalty {
        30.. => -1,
        15..=29 => 0,
        -9..=14 => 1,
        -19..=-10 => 2,
        _ => 3,
    };
    size + if electronic { 2 } else { 0 } + if hostile { 2 } else { 0 }
}

/// What the survivor holds, as far as Character::power_rating asks.
#[derive(Clone, Copy)]
pub(in crate::world) struct Held {
    volume_ml: i64,
    gun: bool,
    /// The largest of bash, cut and stab.
    damage: i32,
}

impl Held {
    pub(in crate::world) fn of(def: &crate::ItemDefinition) -> Self {
        Self {
            volume_ml: def.volume_ml,
            gun: def.kind == "GUN",
            damage: def.bashing.max(def.cutting),
        }
    }
}

pub(in crate::world) fn survivor_power(held: Option<Held>, huge: bool, powered: bool) -> i8 {
    let weapon = match held {
        Some(w) if w.volume_ml > 250 && w.gun => 4,
        Some(w) if w.volume_ml > 250 && w.damage > 12 => 3,
        _ => 2,
    };
    if powered {
        5
    } else {
        weapon + i8::from(huge)
    }
}

/// The squares that bring a step closer, in BN's order (squares_closer_to).
fn squares_toward(from: Point, to: Point) -> Vec<Point> {
    let dx = i32::from(to.x) - i32::from(from.x);
    let dy = i32::from(to.y) - i32::from(from.y);
    let (sx, sy) = (dx.signum(), dy.signum());
    let steps = match dx.abs().cmp(&dy.abs()) {
        std::cmp::Ordering::Greater => vec![(sx, 0), (sx, 1), (sx, -1), (0, sy)],
        std::cmp::Ordering::Less => vec![(0, sy), (1, sy), (-1, sy), (sx, 0)],
        std::cmp::Ordering::Equal if dx == 0 => Vec::new(),
        std::cmp::Ordering::Equal => vec![(sx, sy), (sx, 0), (0, sy)],
    };
    steps
        .into_iter()
        .filter(|&step| step != (0, 0))
        .filter_map(|(x, y)| {
            Some(Point {
                x: u16::try_from(i32::from(from.x) + x).ok()?,
                y: u16::try_from(i32::from(from.y) + y).ok()?,
            })
        })
        .collect()
}

/// The squares to the survivor as BN's rate_target counts them: the circular
/// distance is cut to whole squares. The one to a monster is rounded.
pub(in crate::world) fn survivor_gap(distance: Distance, from: Point, to: Point) -> u16 {
    match distance {
        Distance::Square => from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)),
        Distance::Circular => (squared_distance(from, to) as f64).sqrt() as u16,
    }
}

fn squared_distance(a: Point, b: Point) -> u64 {
    let (dx, dy) = (u64::from(a.x.abs_diff(b.x)), u64::from(a.y.abs_diff(b.y)));
    dx * dx + dy * dy
}

/// The monster or resident that a wild monster has in its plan.
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Quarry {
    /// Chosen monster or resident.
    pub target: Target,
    pub square: Point,
    mood: Mind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mind {
    Attacks,
    Flees,
    /// A neutral creature takes the plan and nothing is done about it. The
    /// old goal stays.
    Waits,
}

impl Quarry {
    /// The monster slot, if the monster means to attack another monster.
    pub(in crate::world) fn hunted(&self) -> Option<usize> {
        match self.target {
            Target::Monster(slot) if self.mood == Mind::Attacks => Some(slot),
            _ => None,
        }
    }

    /// The target, if the monster means to attack it.
    pub(in crate::world) fn hunted_target(&self) -> Option<Target> {
        (self.mood == Mind::Attacks).then_some(self.target)
    }

    /// Whether the quarry is a resident.
    pub(in crate::world) fn is_resident(&self) -> bool {
        matches!(self.target, Target::Resident(_))
    }
}

/// What the choice of another monster means for this action.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Hunt {
    Acted,
    Waits,
    /// No other monster is in the way of the survivor's rules.
    Survivor,
}

impl World<'_> {
    /// Whether monsters fight each other. A death without the survivor's
    /// credit needs the lifecycle to stay in balance with the save.
    pub fn faction_fights(&self) -> bool {
        self.in_wave(gates::COMBAT_MONSTER_TARGETS)
            && self.combat_enabled()
            && self.lifecycle.is_some()
    }

    /// Whether the last action had a fight that concerns the survivor. Blows
    /// between monsters alone do not end a wait, as in BN. From
    /// `combat-resident-targets`, blows at non-follower surviving residents
    /// do not stop a wait either. Earlier campaigns stop for every report.
    pub fn survivor_fought(&self) -> bool {
        self.combat_report().is_some_and(|log| {
            let splits = self.faction_fights() || self.residents_hunted();
            !splits
                || !log.armor_damage.is_empty()
                || log.attacks.iter().any(|a| self.concerns_survivor(a))
        })
    }

    /// Neither the survivor nor the animal under them takes part.
    pub fn between_monsters(attack: &AttackReport) -> bool {
        matches!(attack.attacker, Combatant::Monster(_))
            && matches!(attack.defender, Combatant::Monster(_))
            && attack.aimed_mount.is_none()
    }

    pub(in crate::world) fn faction_rules(&self) -> Option<u64> {
        let monsters = self.faction_fights();
        let residents = self.residents_hunted();
        if !monsters && !residents {
            return None;
        }
        let mut hash = self.map.catalog().faction_rules();
        if residents {
            let mut fp = crate::fingerprint::Fingerprint::new();
            fp.record(&(hash, self.faction_monsters()))
                .expect("faction rules hash");
            hash = fp.finish();
        }
        Some(hash)
    }

    pub(in crate::world) fn check_faction_rules(&self, saved: Option<u64>) -> Result<()> {
        ensure!(
            self.faction_rules() == saved,
            "monster faction relations changed"
        );
        Ok(())
    }

    pub(in crate::world) fn faction_of<'r>(&'r self, m: &'r Monster<'_>) -> &'r str {
        if self.in_wave(gates::B_MONSTER_ECOLOGY) {
            if let Some(faction) = m
                .native
                .as_ref()
                .and_then(|n| n.ecology.as_ref())
                .and_then(|e| e.faction.as_deref())
            {
                return faction;
            }
        }
        self.monster_definition(m.kind)
            .map_or("", |def| def.default_faction.as_str())
    }

    /// Morale and anger. With FACTION_MEMORY the anger against a faction is
    /// only what was saved against it.
    pub(in crate::world) fn temper(&self, m: &Monster<'_>, against: Option<&str>) -> (i32, i32) {
        let def = self.monster_definition(m.kind);
        let mood = m.mood();
        let morale = mood.morale.unwrap_or_else(|| def.map_or(0, |d| d.morale));
        let anger = match against {
            Some(faction) if m.has_monster_flag("FACTION_MEMORY") => m.anger_towards(faction),
            _ => mood
                .anger
                .unwrap_or_else(|| def.map_or(0, |d| d.aggression)),
        };
        (morale, anger)
    }

    fn is_zombie(&self, m: &Monster<'_>) -> bool {
        self.faction_of(m) == "zombie"
            || self
                .monster_definition(m.kind)
                .is_some_and(|d| d.species.contains("ZOMBIE"))
    }

    /// monster::attitude_to for two different monsters.
    pub(in crate::world) fn attitude_to_monster(
        &self,
        actor: &Monster<'_>,
        other: &Monster<'_>,
    ) -> Stance {
        let ridden = self.ridden_slot() == Some(other.spawn_index);
        if !ridden && other.has_monster_flag("RIDEABLE_MECH") {
            return Stance::Neutral;
        }
        let relation = self
            .map
            .catalog()
            .faction_relation(self.faction_of(actor), self.faction_of(other));
        let (mine, theirs) = (actor.on_survivors_side(), other.on_survivors_side());
        let wild = !mine && !theirs;
        if mine && theirs
            || wild && relation == FactionRelation::Friendly
            || self.has_mutation("PROF_FERAL") && self.is_zombie(actor) && self.is_zombie(other)
        {
            return Stance::Friendly;
        }
        let fungal = |m: &Monster<'_>| {
            self.monster_definition(m.kind)
                .is_some_and(|d| d.species.contains("FUNGUS"))
        };
        if self.has_mutation("THRESH_MYCUS") && (mine && fungal(other) || theirs && fungal(actor)) {
            return Stance::Friendly;
        }
        let (morale, anger) = self.temper(actor, Some(self.faction_of(other)));
        // Factions only count between two wild creatures.
        let relation = if wild {
            relation
        } else {
            FactionRelation::ByMood
        };
        stance(relation, morale, anger)
    }

    pub(in crate::world) fn survivor_threat(&self) -> i8 {
        let held = self
            .weapon()
            .and_then(|item| self.item_definition(item))
            .map(Held::of);
        let huge = self
            .mutations()
            .filter_map(|m| m.body_size.as_deref())
            .last()
            == Some("HUGE");
        let powered = self.worn_armor_ids().any(|id| {
            self.instance(id)
                .and_then(|item| self.item_definition(item.kind))
                .is_some_and(|def| def.flags.contains("POWERARMOR_EXO"))
        });
        survivor_power(held, huge, powered)
    }

    /// The monsters that the faction of this one does not leave alone and
    /// that are near enough to see, the nearest and oldest first. Sight is
    /// not tested here.
    pub(in crate::world) fn rivals(
        &self,
        actor: &Monster<'_>,
        sight: u16,
    ) -> Vec<(u16, usize, usize)> {
        let mine = self.faction_of(actor);
        let ridden = self.ridden_slot();
        let mut found: Vec<_> = self
            .zombies
            .iter()
            .enumerate()
            .filter_map(|(index, m)| {
                if m.spawn_index == actor.spawn_index || Some(m.spawn_index) == ridden {
                    return None;
                }
                let gap = self.distance_to(actor.position, m.position);
                if !(1..=sight).contains(&gap) {
                    return None;
                }
                if !matches!(
                    self.map
                        .catalog()
                        .faction_relation(mine, self.faction_of(m)),
                    FactionRelation::ByMood | FactionRelation::Hate
                ) || (self.residents_hunted() && !self.may_be_hunted(m))
                    || (m.on_survivors_side() && !self.pets_hunted())
                {
                    return None;
                }
                Some((gap, m.spawn_index, index))
            })
            .collect();
        found.sort_unstable();
        found
    }

    /// The monster or resident that this wild one has in its plan, if one
    /// beats the survivor. A clever monster gives a tie with the survivor to
    /// the resident or other monster, a plain one to the survivor. Between a
    /// resident and a monster, the resident keeps a tie. Among equal monsters
    /// the oldest one is taken.
    pub(in crate::world) fn quarry(&self, index: usize, now: u64) -> Option<Quarry> {
        let actor = &self.zombies[index];
        let monster_fights = self.faction_fights();
        let hunt_residents = self.residents_hunted();
        if !(monster_fights || hunt_residents)
            || self.ridden_slot() == Some(actor.spawn_index)
            || actor.on_survivors_side()
        {
            return None;
        }
        let def = self.monster_definition(actor.kind)?;
        let sight = def.vision_day.max(def.vision_night);
        let clever = actor.has_monster_flag("PRIORITIZE_TARGETS");
        let gap = survivor_gap(self.distance, actor.position, self.player);
        let survivor =
            ((clever || gap < sight) && self.sees_survivor(actor, now)).then(|| Rating {
                distance: gap,
                power: if clever { self.survivor_threat() } else { 1 },
            });
        let resident = hunt_residents
            .then(|| self.resident_quarry(index, survivor, now))
            .flatten();
        let mut best: Option<(Rating, Target)> =
            resident.map(|(id, rating, _)| (rating, Target::Resident(id)));
        if monster_fights {
            const MAX_MONSTER_POWER: i8 = 7;
            let upper_power = if clever { MAX_MONSTER_POWER } else { 1 };
            for (distance, _, other) in self.rivals(actor, sight) {
                let upper = Rating {
                    distance,
                    power: upper_power,
                };
                let can_beat = match (best, survivor) {
                    (Some((held, _)), _) => upper.better_than(held),
                    (None, Some(held)) if clever => !held.better_than(upper),
                    (None, Some(held)) => upper.better_than(held),
                    (None, None) => upper.within_reach(clever, sight),
                };
                if !can_beat {
                    break;
                }
                let target = &self.zombies[other];
                let power = if clever {
                    monster_power(
                        self.monster_definition(target.kind)
                            .map_or(0, |d| d.combat.size_penalty),
                        target.has_monster_flag("ELECTRONIC"),
                        self.attitude_to_monster(target, actor) == Stance::Hostile,
                    )
                } else {
                    1
                };
                if power <= 0 {
                    continue;
                }
                let rating = Rating { distance, power };
                let beats = match (best, survivor) {
                    (Some((held, _)), _) => rating.better_than(held),
                    (None, Some(held)) if clever => !held.better_than(rating),
                    (None, Some(held)) => rating.better_than(held),
                    (None, None) => rating.within_reach(clever, sight),
                };
                if beats && self.sees_actor_at(actor, target.position, 100, now) {
                    best = Some((rating, Target::Monster(target.spawn_index)));
                }
            }
        }
        let target = best?.1;
        let square = self.target_square(target)?;
        let (morale, anger) = self.temper(actor, None);
        // monster::is_fleeing also gives way to a survivor who is close, but
        // never for a monster with 100 of anger or morale.
        let shies = survivor.is_some()
            && anger < 100
            && morale < 100
            && match actor.attitude(self.player) {
                MonsterAttitude::Flee => true,
                // BN rounds this distance, unlike the one of the rating.
                MonsterAttitude::Follow => self.distance_to(actor.position, self.player) <= 4,
                _ => false,
            };
        // The flight after a blow of HIT_AND_RUN, from any victim.
        let runs = actor.retreat_until().is_some();
        let mood = match target {
            Target::Monster(slot) => {
                let other = &self.zombies[self.monster_index(slot).expect("live quarry")];
                // The end of monster::attitude. BN measures to its goal, which
                // for a monster that hunts or flees is as far as the quarry.
                let keeps_away = morale >= 0
                    && anger >= 10
                    && actor.has_monster_flag("KEEP_DISTANCE")
                    && self.distance_to(actor.position, square) < def.tracking_distance;
                if runs || shies || keeps_away || flees(morale, anger, actor.hp, actor.stats.hp) {
                    Mind::Flees
                } else if self.attitude_to_monster(actor, other) == Stance::Hostile {
                    Mind::Attacks
                } else {
                    Mind::Waits
                }
            }
            Target::Resident(id) => {
                let npc = self.npc(id).expect("live resident quarry");
                let fac = self.resident_monster_faction(npc);
                let relation = self
                    .map
                    .catalog()
                    .faction_relation(self.faction_of(actor), fac);
                let attitude = actor.attitude_to_person(square, fac, relation);
                if runs || shies || attitude == MonsterAttitude::Flee {
                    Mind::Flees
                } else if attitude == MonsterAttitude::Attack {
                    Mind::Attacks
                } else {
                    Mind::Waits
                }
            }
            _ => unreachable!("the survivor is not a quarry"),
        };
        Some(Quarry {
            target,
            square,
            mood,
        })
    }

    /// The monster that the one in `slot` attacks or walks to, for tests and
    /// comparisons with BN. None stands for the survivor or for nobody.
    pub fn monster_quarry(&self, slot: usize) -> Option<usize> {
        self.quarry(self.monster_index(slot)?, self.elapsed_moves)?
            .hunted()
    }

    /// The resident that the monster in `slot` attacks or walks to, for
    /// tests and replay diagnostics.
    pub fn hunted_resident(&self, slot: usize) -> Option<u32> {
        let quarry = self.quarry(self.monster_index(slot)?, self.elapsed_moves)?;
        match quarry.hunted_target()? {
            Target::Resident(id) => Some(id),
            _ => None,
        }
    }

    /// One action against another monster or resident, or on the way to a goal
    /// that the survivor's rules would forget. `opened` counts the doors of this act.
    /// One action against another monster or resident, reusing an already
    /// computed `quarry` when `named_attack_turn` stayed idle.
    pub(super) fn hunt_with_quarry(
        &mut self,
        index: usize,
        now: u64,
        opened: &mut u64,
        precomputed: Option<Option<Quarry>>,
    ) -> Hunt {
        if !(self.faction_fights() || self.residents_hunted()) || self.targets_mount(index, now) {
            return Hunt::Survivor;
        }
        let quarry = match precomputed {
            Some(q) => q,
            None => self.quarry(index, now),
        };
        let actor = &self.zombies[index];
        let fixed = actor.has_monster_flag("IMMOBILE") || actor.has_monster_flag("RIDEABLE_MECH");
        let goal = actor
            .last_seen
            .filter(|&(p, until)| p != actor.position && p != self.player && now <= until)
            .map(|(p, _)| p);
        let Some(quarry) = quarry else {
            // BN keeps the goal of a monster that no longer cares about the
            // survivor.
            let calm = !actor.on_survivors_side()
                && actor.attitude(self.player) == MonsterAttitude::Ignore;
            return match goal {
                Some(goal) if calm && !fixed => self.walk_to(index, goal, false, now, opened),
                _ => Hunt::Survivor,
            };
        };
        if fixed {
            self.zombies[index].credit = 0;
            return Hunt::Waits;
        }
        let gait = self.in_wave(gates::COMBAT_MONSTER_GAIT);
        match quarry.mood {
            Mind::Flees if gait => {
                if self.gait_act(index, quarry.square, false, true, now, opened) {
                    Hunt::Acted
                } else {
                    Hunt::Waits
                }
            }
            Mind::Flees => {
                if self.zombies[index].has_monster_flag("STATIONARY") {
                    self.zombies[index].credit = 0;
                    return Hunt::Waits;
                }
                let Some((next, cost)) = self.flee_step(&self.zombies[index], quarry.square) else {
                    self.zombies[index].credit = 0;
                    return Hunt::Waits;
                };
                if !self.zombies[index].spend(cost) {
                    return Hunt::Waits;
                }
                self.zombies[index].position = next;
                self.on_monster_trap(index, now);
                Hunt::Acted
            }
            Mind::Waits => match goal {
                Some(goal) => self.walk_to(index, goal, false, now, opened),
                None if gait => {
                    self.idle_step(index, now);
                    Hunt::Waits
                }
                None => {
                    self.zombies[index].credit = 0;
                    Hunt::Waits
                }
            },
            Mind::Attacks => {
                self.zombies[index].last_seen = Some((quarry.square, now.saturating_add(MEMORY)));
                if range(self.zombies[index].position, quarry.square) == 1 {
                    match quarry.target {
                        Target::Monster(slot) => {
                            let enemy = self.monster_index(slot).expect("live quarry");
                            self.strike_rival(index, enemy, now)
                        }
                        Target::Resident(id) => self.strike_resident_quarry(index, id, now),
                        _ => unreachable!("the survivor is not a quarry"),
                    }
                } else {
                    self.walk_to(index, quarry.square, true, now, opened)
                }
            }
        }
    }

    /// One action on the way to `goal`. `seen` says that it is a creature in
    /// sight.
    fn walk_to(
        &mut self,
        index: usize,
        goal: Point,
        seen: bool,
        now: u64,
        opened: &mut u64,
    ) -> Hunt {
        if self.in_wave(gates::COMBAT_MONSTER_GAIT) {
            return if self.gait_act(index, goal, seen, false, now, opened) {
                Hunt::Acted
            } else {
                Hunt::Waits
            };
        }
        let actor = &self.zombies[index];
        if actor.credit < 50 * SCALE {
            return Hunt::Waits;
        }
        if let Some(hunt) = self.strike_blocker(index, goal, now) {
            return hunt;
        }
        // It strikes a hostile monster ahead, but takes no step. BN lets it
        // idle, so no moves are stored for the blows to come.
        if self.zombies[index].has_monster_flag("STATIONARY") {
            self.zombies[index].credit = 0;
            return Hunt::Waits;
        }
        let Some((next, cost)) = self.pursuit_step(&self.zombies[index], goal) else {
            if self.monster_bash(index, goal, now) {
                return Hunt::Waits;
            }
            self.zombies[index].credit = 0;
            return Hunt::Waits;
        };
        if self.shove_and_step(index, (i32::from(goal.x), i32::from(goal.y)), next, now) {
            return Hunt::Acted;
        }
        let actor = &mut self.zombies[index];
        if !actor.spend(cost) {
            return Hunt::Waits;
        }
        actor.position = next;
        actor.finish_rally(now);
        self.on_monster_trap(index, now);
        Hunt::Acted
    }

    /// A plain blow at another monster. PACIFIST never attacks, and BN's
    /// attack_at fails against a monster without melee dice.
    pub(super) fn strike_rival(&mut self, index: usize, enemy: usize, now: u64) -> Hunt {
        let actor = &self.zombies[index];
        let cost = u32::from(actor.stats.attack_cost);
        if actor.has_monster_flag("PACIFIST") || actor.stats.melee_dice == 0 {
            self.zombies[index].credit = 0;
            return Hunt::Waits;
        }
        if !self.zombies[index].spend(cost) {
            return Hunt::Waits;
        }
        let slot = self.zombies[index].spawn_index;
        self.ally_strike(index, enemy, now);
        self.start_retreat(slot, now);
        Hunt::Acted
    }

    /// A plain blow at a resident quarry. PACIFIST and zero-dice monsters
    /// cannot strike residents.
    fn strike_resident_quarry(&mut self, index: usize, id: u32, now: u64) -> Hunt {
        let actor = &self.zombies[index];
        let cost = u32::from(actor.stats.attack_cost);
        if actor.has_monster_flag("PACIFIST") || actor.stats.melee_dice == 0 {
            self.zombies[index].credit = 0;
            return Hunt::Waits;
        }
        if !self.zombies[index].spend(cost) {
            return Hunt::Waits;
        }
        let slot = self.zombies[index].spawn_index;
        if self.residents_defend() {
            self.strike_resident(index, id, now);
        } else {
            self.strike_resident_plain(index, id);
        }
        self.start_retreat(slot, now);
        Hunt::Acted
    }

    /// The monster on the square straight ahead. A hostile one is struck. An
    /// ATTACKMON brute without PUSH_MON also strikes any other one, with the
    /// chance that BN's choice among the squares leaves it on that square.
    /// None means that the way is for the ordinary step.
    pub(super) fn strike_blocker(&mut self, index: usize, goal: Point, now: u64) -> Option<Hunt> {
        if !self.faction_fights() {
            return None;
        }
        let actor = &self.zombies[index];
        let origin = actor.position;
        let squares = squares_toward(origin, goal);
        let ahead = *squares.first()?;
        let ridden = self.ridden_slot();
        let enemy = self
            .zombies
            .iter()
            .position(|m| m.position == ahead && Some(m.spawn_index) != ridden)?;
        if actor.stats.melee_dice == 0 || actor.has_monster_flag("PACIFIST") {
            return None;
        }
        if self.attitude_to_monster(actor, &self.zombies[enemy]) == Stance::Hostile {
            return Some(self.strike_rival(index, enemy, now));
        }
        if !actor.has_monster_flag("ATTACKMON")
            || actor.has_monster_flag("PUSH_MON")
            || actor.has_monster_flag("STATIONARY")
            || actor.on_survivors_side()
        {
            return None;
        }
        let free = squares[1..]
            .iter()
            .filter(|&&p| {
                squared_distance(p, goal) < squared_distance(origin, goal)
                    && p != self.player
                    && self.zombies.iter().all(|m| m.position != p)
                    && self.monster_step_cost(actor, origin, p).is_some()
            })
            .count();
        // Draw only for an action that can happen now, or a slow monster
        // would try its luck again in every slice of time.
        let cost = u64::from(actor.stats.attack_cost.max(50));
        if actor.credit < cost * SCALE {
            return Some(Hunt::Waits);
        }
        if free > 0 && self.combat_state().rolls.below(1 << free) != 0 {
            return None;
        }
        Some(self.strike_rival(index, enemy, now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    /// The numbers of monster::power_rating and Character::power_rating, and
    /// the comparison of distance / power without floating point.
    #[test]
    fn ratings_follow_bn() {
        let sizes = [30, 15, 0, -10, -20].map(|p| monster_power(p, false, false));
        assert_eq!(sizes, [-1, 0, 1, 2, 3]);
        assert_eq!(monster_power(0, true, true), 5);
        let held = |volume_ml, gun, damage| {
            Some(Held {
                volume_ml,
                gun,
                damage,
            })
        };
        assert_eq!(survivor_power(None, false, false), 2);
        assert_eq!(survivor_power(held(200, false, 30), false, false), 2);
        assert_eq!(survivor_power(held(1000, true, 1), false, false), 4);
        assert_eq!(survivor_power(held(1000, false, 13), false, false), 3);
        assert_eq!(survivor_power(held(1000, false, 12), true, false), 3);
        assert_eq!(survivor_power(held(1000, true, 1), true, true), 5);
        let rating = |distance, power| Rating { distance, power };
        assert!(rating(9, 3).better_than(rating(10, 2)));
        assert!(!rating(10, 2).better_than(rating(5, 1)));
        assert!(!rating(5, 1).better_than(rating(10, 2)));
        assert!(rating(25, 3).within_reach(true, 40));
        assert!(!rating(26, 3).within_reach(true, 40));
        assert!(rating(8, 1).within_reach(true, 40));
        assert!(!rating(9, 1).within_reach(true, 40));
        assert!(!rating(40, 1).within_reach(false, 40));
    }

    /// A BN save can hold any anger and morale. The sums do not overflow and
    /// hate counts in every mood.
    #[test]
    fn extreme_moods_do_not_overflow() {
        assert!(flees(i32::MIN, i32::MIN, 80, 80));
        assert!(flees(i32::MIN, i32::MAX, 0, 80));
        assert!(!flees(i32::MAX, i32::MAX, 80, 80));
        for (morale, anger) in [(i32::MIN, i32::MIN), (i32::MAX, i32::MAX)] {
            assert_eq!(
                stance(FactionRelation::Hate, morale, anger),
                Stance::Hostile
            );
            assert_eq!(
                stance(FactionRelation::Neutral, morale, anger),
                Stance::Neutral
            );
        }
        assert_eq!(
            stance(FactionRelation::ByMood, -1, i32::MAX),
            Stance::Neutral
        );
        assert_eq!(stance(FactionRelation::ByMood, 0, 10), Stance::Hostile);
    }

    /// The order of squares_closer_to decides which square is straight ahead.
    #[test]
    fn candidate_squares_come_in_bn_order() {
        assert_eq!(
            squares_toward(at(5, 5), at(9, 6)),
            [at(6, 5), at(6, 6), at(6, 4), at(5, 6)]
        );
        assert_eq!(
            squares_toward(at(5, 5), at(5, 1)),
            [at(5, 4), at(6, 4), at(4, 4)]
        );
        assert_eq!(
            squares_toward(at(5, 5), at(7, 7)),
            [at(6, 6), at(6, 5), at(5, 6)]
        );
        assert_eq!(squares_toward(at(0, 0), at(3, 0)), [at(1, 0), at(1, 1)]);
        assert!(squares_toward(at(5, 5), at(5, 5)).is_empty());
    }

    /// What: the `quarry()` early-break upper bound (`MAX_MONSTER_POWER = 7`
    /// for `clever`, `1` for plain) never skips any candidate that could beat
    /// the current best or survivor. Why: `opt-sim-loop` `[SAFE-5]`. How:
    /// exhaustively check every `(distance, power)` against every `best` and
    /// `survivor` rating within sight.
    #[test]
    fn quarry_early_break_upper_bound_is_exact() {
        for clever in [false, true] {
            let max_p = if clever { 7 } else { 1 };
            let powers: &[i8] = if clever { &[1, 2, 3, 4, 5, 6, 7] } else { &[1] };
            for sight in [1_u16, 10, 40] {
                for best_opt in [
                    None,
                    Some(Rating {
                        distance: 3,
                        power: 2,
                    }),
                    Some(Rating {
                        distance: 15,
                        power: 5,
                    }),
                ] {
                    for surv_opt in [
                        None,
                        Some(Rating {
                            distance: 5,
                            power: 2,
                        }),
                        Some(Rating {
                            distance: 12,
                            power: 5,
                        }),
                    ] {
                        for d in 1..=sight {
                            let upper = Rating {
                                distance: d,
                                power: max_p,
                            };
                            let can_beat = match (best_opt, surv_opt) {
                                (Some(held), _) => upper.better_than(held),
                                (None, Some(held)) if clever => !held.better_than(upper),
                                (None, Some(held)) => upper.better_than(held),
                                (None, None) => upper.within_reach(clever, sight),
                            };
                            if !can_beat {
                                for d2 in d..=sight {
                                    for &p in powers {
                                        let r = Rating {
                                            distance: d2,
                                            power: p,
                                        };
                                        let beats = match (best_opt, surv_opt) {
                                            (Some(held), _) => r.better_than(held),
                                            (None, Some(held)) if clever => !held.better_than(r),
                                            (None, Some(held)) => r.better_than(held),
                                            (None, None) => r.within_reach(clever, sight),
                                        };
                                        assert!(
                                            !beats,
                                            "early break skipped {r:?} (clever={clever}, best={best_opt:?}, surv={surv_opt:?}, sight={sight})"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
