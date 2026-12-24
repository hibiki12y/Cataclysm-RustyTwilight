//! game::fling_creature for every throw: a martial technique, the SMASH of a
//! mech and, through [`World::hurl`], later monster attacks and blasts. Travel
//! distance is fixed at launch. Collisions reduce the force of later impacts
//! and the landing.
use super::{
    knockback::{Course, Flung, Throw},
    targets::Target,
    AttackPath, AttackReport, Combatant, DamageReport, Random,
};
use crate::world::{death::KillCredit, ranged::BlastQueue};
use crate::{world::items::has_flag, DamageType, Direction, Outcome, Point, World, MOVES_PER_TURN};

/// BN fling_bash_damage with a body of `grams`, at twice the velocity.
pub(super) fn obstacle_strength(grams: u64, size_penalty: i16, twice_velocity: u32) -> u16 {
    let percent = (grams * 100 / 60_000).clamp(10, 200) as u32;
    let bonus = match size_penalty {
        -10 => 4,
        -20 => 8,
        _ => 0,
    };
    (twice_velocity / 2 * percent / 100 + bonus).min(u32::from(u16::MAX)) as u16
}

/// Store twice the velocity to retain the half point from odd maximum HP.
pub(super) fn impact_roll(rolls: &mut Random, twice_force: u32, divisor: u32) -> u32 {
    let lo = twice_force / 2;
    (lo + rolls.below(u64::from(twice_force - lo) + 1) as u32) / divisor
}

impl World<'_> {
    fn fling_strength(&self, index: usize, twice_velocity: u32) -> u16 {
        let def = self.zombies[index].definition;
        let grams = def.map_or(60_000, |d| d.weight_mg.max(0) / 1000);
        let size = def.map_or(0, |d| d.combat.size_penalty);
        obstacle_strength(grams.max(0) as u64, size, twice_velocity)
    }

    /// The flung creature first, then everybody it ran into.
    fn record_fling(&mut self, report: AttackReport, collisions: Vec<AttackReport>) {
        self.combat_state().record(report);
        for collision in collisions {
            self.combat_state().record(collision);
        }
    }

    /// monster::impact applies sharp terrain before bash and uses half
    /// the bash armor. Only the landing tile, never a crossed tile, trips a trap.
    pub(super) fn fling_impact(
        &mut self,
        index: usize,
        at: Point,
        force: u32,
        now: u64,
        report: &mut AttackReport,
    ) -> u32 {
        if force == 0 {
            return 0;
        }
        let actor = &self.zombies[index];
        let defense = self.monster_defenses(actor);
        let scale = if actor.has_monster_flag("FLIES") {
            0
        } else {
            match defense.as_ref().map(|d| d.size_penalty) {
                Some(30) => 2,
                Some(15) => 6,
                Some(-10) => 14,
                Some(-20) => 20,
                _ => 10,
            }
        };
        let mut damage = |kind, raw: u32, divisor: u32| {
            let armor = defense.as_ref().map_or(0, |d| d.resistance(kind)) / divisor;
            let raw = raw.min(u32::from(u16::MAX)) as u16;
            let blocked = armor.min(u32::from(raw)) as u16;
            report.damage.push(DamageReport {
                kind,
                raw,
                blocked,
                dealt: raw - blocked,
                flared: crate::world::Flared::None,
            });
        };
        let sharp = self.map.at(at).is_some_and(|c| has_flag(c, "SHARP"));
        if sharp {
            damage(DamageType::Cut, scale, 1);
        }
        let raw = 6 * force * scale / 10;
        damage(DamageType::Bash, raw, 2);
        let turns = self
            .combat_state()
            .rolls
            .below(u64::from(3 * scale / 10 + 2));
        if turns > 0 && self.advanced_tactics_enabled() {
            let until = now.saturating_add(turns * u64::from(MOVES_PER_TURN));
            let down = &mut self.zombies[index].timers.down_until;
            *down = (*down).max(until);
        }
        raw + if sharp { scale } else { 0 }
    }

    /// Damage, terrain changes, death loot and the five-charge payment
    /// commit together. In particular, a full loot stack cannot duplicate a kill.
    pub(in crate::world) fn hydraulic_strike(
        &mut self,
        index: usize,
        velocity: u32,
        report: AttackReport,
        rolls: Random,
    ) -> Outcome {
        let origin = self.zombies[index].position;
        let beside = Direction::ALL
            .into_iter()
            .any(|d| self.player.neighbor(d) == Some(origin));
        if !beside {
            return Outcome::Blocked;
        }
        let throw = Throw {
            course: Course::toward(
                i32::from(origin.x) - i32::from(self.player.x),
                i32::from(origin.y) - i32::from(self.player.y),
            ),
            twice_velocity: velocity * 2,
            now: self.elapsed_moves,
            by: report.attacker.clone(),
            credit: KillCredit::Shared,
        };
        let mut next = self.clone();
        next.combat_state().rolls = rolls;
        let mut blasts = Default::default();
        // A burst on the way cannot push the creature off its line.
        next.airborne = Some(next.zombies[index].spawn_index);
        let mut flung = Flung::still(origin);
        let result = next.fling(index, &throw, report, &mut blasts, &mut flung);
        next.airborne = None;
        if result != Outcome::Blocked {
            next.spend_mech_power(5);
            blasts.resolve(&mut next);
            *self = next;
        }
        result
    }

    /// BN game::fling_creature for any creature. The caller launches it, this
    /// function resolves the flight, the collisions, the landing and its trap,
    /// and records every report. Deaths leave their bursts in `blasts`, which
    /// the caller resolves. `Blocked`, for loot that found no room, leaves a
    /// half-finished world: the caller must restore its copy. Vehicles, the
    /// ridden mount, passengers and IMMOBILE creatures are not thrown.
    pub(in crate::world) fn hurl(
        &mut self,
        body: Target,
        throw: Throw,
        blasts: &mut BlastQueue,
    ) -> Flung {
        match body {
            Target::Monster(slot) => {
                let Some(index) = self.monster_index(slot) else {
                    return Flung::still(self.player);
                };
                let actor = &self.zombies[index];
                let mut flung = Flung::still(actor.position);
                if actor.has_monster_flag("IMMOBILE") || self.ridden_index() == Some(index) {
                    return flung;
                }
                let report = AttackReport::landed(
                    throw.by.clone(),
                    Combatant::Monster(actor.kind.id().to_owned()),
                );
                let before = self.airborne.replace(slot);
                flung.outcome = self.fling(index, &throw, report, blasts, &mut flung);
                self.airborne = before;
                flung
            }
            Target::Player => self.fling_survivor(&throw, blasts),
            Target::Resident(id) => self.fling_resident(id, &throw, blasts),
            Target::Vehicle { .. } => Flung::still(self.player),
        }
    }

    /// Damage that a collision or a landing does to a monster.
    pub(super) fn flight_damage(
        &mut self,
        index: usize,
        report: &mut AttackReport,
        credit: KillCredit,
        blasts: &mut BlastQueue,
    ) -> Outcome {
        match credit {
            KillCredit::Survivor | KillCredit::Shared => {
                self.damage_monster_as(index, report, credit, blasts)
            }
            KillCredit::Other => {
                let damage = report.impact_damage();
                report.cap_damage(self.zombies[index].hp);
                let outcome = self.hit_in(index, damage, KillCredit::Other, blasts);
                if outcome == Outcome::Hit {
                    self.bleed_from_hit(index, &report.damage);
                }
                outcome
            }
        }
    }

    fn fling(
        &mut self,
        mut index: usize,
        throw: &Throw,
        mut report: AttackReport,
        blasts: &mut BlastQueue,
        flung: &mut Flung,
    ) -> Outcome {
        let slot = self.zombies[index].spawn_index;
        let origin = self.zombies[index].position;
        let mut course = throw.course;
        let mut path = Vec::new();
        let mut secondary = Vec::new();
        let mut speed = throw.twice_velocity;
        let mut dead = false;
        for _ in 0..throw.twice_velocity / 20 {
            let Some(p) = course.step(self.zombies[index].position) else {
                break;
            };
            let Some(tile) = self.map.at(p) else { break };
            if !self.map.supported(tile) || self.npc_at(p).is_some() || p == self.player {
                break;
            }
            // A creature that stopped short tries again, perhaps elsewhere
            // on a slanted line. Its last attempt stands for both.
            if path
                .last()
                .is_some_and(|&last| last != self.zombies[index].position)
            {
                path.pop();
            }
            if path.last() != Some(&p) {
                path.push(p);
            }
            let mut through = true;
            let mut taken = false;
            if let Some(other) = self.zombies.iter().position(|z| z.position == p) {
                let actor = &self.zombies[other];
                let force =
                    speed.min(3 * u32::from(actor.definition.map_or(actor.max_hp(), |d| d.hp)));
                let mut collision = AttackReport::new(
                    report.attacker.clone(),
                    Combatant::Monster(actor.kind.id().to_owned()),
                    0,
                    0,
                );
                let hit = impact_roll(&mut self.combat_state().rolls, force, 6);
                flung.struck |= hit > 0;
                self.fling_impact(index, p, hit, throw.now, &mut report);
                self.fling_impact(other, p, hit, throw.now, &mut collision);
                through = match self.flight_damage(other, &mut collision, throw.credit, blasts) {
                    Outcome::Blocked => return Outcome::Blocked,
                    Outcome::Killed => {
                        index = self.monster_index(slot).expect("moving target");
                        // The death itself can push somebody onto the square.
                        // As in BN the next step then hits the newcomer.
                        taken = self.in_wave(1) && self.zombies.iter().any(|z| z.position == p);
                        true
                    }
                    _ => false,
                };
                secondary.push(collision);
                speed -= force;
            } else if self.vehicle_obstacle(p) || tile.move_cost().is_none() {
                let vehicle = self.vehicle_obstacle(p);
                let bash = self.bash_rule(&tile.furniture.unwrap_or(tile.terrain).site);
                let force = if vehicle {
                    speed.saturating_sub(2)
                } else {
                    speed.min(bash.map_or(0, |b| 2 * u32::from(b.max)))
                };
                let hit = impact_roll(&mut self.combat_state().rolls, force, 9);
                flung.struck |= hit > 0;
                self.fling_impact(index, p, hit, throw.now, &mut report);
                let strength = self.fling_strength(index, speed);
                if vehicle {
                    self.gate_impact(p, strength);
                } else if self.settlement_enabled()
                    && bash.is_some_and(|b| {
                        tile.furniture.is_some()
                            || b.terrain.as_deref().is_some_and(|id| id != "t_null")
                            || self.in_wave(2)
                    })
                {
                    if self.bash_with_force(p, strength).is_err() {
                        return Outcome::Blocked;
                    }
                    // What the cover carried can bury the creature.
                    let Some(alive) = self.monster_index(slot) else {
                        self.record_fling(report, secondary);
                        return Outcome::Killed;
                    };
                    index = alive;
                    self.noise(p, 95, throw.now);
                    // Somebody from the storey above can land there first.
                    // The next step then hits the newcomer.
                    taken = self.in_wave(2) && self.zombies.iter().any(|z| z.position == p);
                }
                through = !self.vehicle_obstacle(p) && self.map.standing_cost(p).is_some();
                speed -= force;
            }
            let hp = self.zombies[index].hp;
            dead = report.impact_damage() >= u32::from(hp);
            if dead
                || !through
                || self.map.standing_cost(p).is_none()
                || self.zombies[index]
                    .definition
                    .is_some_and(|d| !d.allows_water_depth(self.map.at(p).expect("fling square")))
            {
                break;
            }
            if taken {
                continue;
            }
            self.zombies[index].position = p;
            self.zombies[index].timers.release_grip();
            flung.landing = p;
        }
        let landing = self.zombies[index].position;
        let lands = !dead
            && !self.zombies[index].has_monster_flag("FLIES")
            && self
                .map
                .at(landing)
                .is_some_and(|c| !has_flag(c, "SWIMMABLE"));
        if lands {
            let force = impact_roll(&mut self.combat_state().rolls, speed, 9);
            flung.struck |= force > 0;
            let raw = self.fling_impact(index, landing, force, throw.now, &mut report);
            if force > 0
                && self.settlement_enabled()
                && self.map.at(landing).is_some_and(|tile| {
                    self.bash_rule(&tile.furniture.unwrap_or(tile.terrain).site)
                        .is_some()
                })
            {
                let strength = self
                    .fling_strength(index, speed)
                    .max(raw.min(u32::from(u16::MAX)) as u16)
                    / 4;
                let _ = self.bash_with_force(landing, strength);
                let Some(alive) = self.monster_index(slot) else {
                    self.record_fling(report, secondary);
                    return Outcome::Killed;
                };
                index = alive;
            }
        }
        flung.landing = landing;
        report.trajectory = Some(AttackPath {
            gun: None,
            origin,
            aim: None,
            path,
            landing,
        });
        let outcome = self.flight_damage(index, &mut report, throw.credit, blasts);
        self.record_fling(report, secondary);
        if lands && outcome == Outcome::Hit {
            let slot = self.zombies[index].spawn_index;
            self.on_monster_trap(index, throw.now);
            if !self.zombies.iter().any(|m| m.spawn_index == slot) {
                return Outcome::Killed;
            }
        }
        outcome
    }
}
