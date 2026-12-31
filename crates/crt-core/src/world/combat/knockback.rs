//! What a martial technique does to the body it throws: the line of the
//! throw (BN math/tileray.cpp), the order of Character::perform_technique, the
//! follow step, and the flight of a survivor or a resident, who are struck by
//! Character::impact. `fling.rs` holds the flight of a monster.

use super::{
    fling::{impact_roll, obstacle_strength},
    targets::Target,
    AttackPath, AttackReport, Combatant, Impact, Random,
};
use crate::world::{
    death::KillCredit, gates, items::has_flag, mutations::attacks::Combo, ranged::BlastQueue,
};
use crate::{
    BodyPart, BodySite, Cell, CombatCondition, DamageType, DamageUnit, Direction, HitResult,
    Outcome, Point, Side, Technique, World, MOVES_PER_TURN,
};
use anyhow::{ensure, Result};

/// BN tileray: the squares along a direction, one step at a time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) struct Course {
    step: (i16, i16),
    size: (i32, i32),
    leftover: i32,
}

impl Course {
    /// The line that points by `(dx, dy)`. `(0, 0)` is east, as atan2 gives.
    pub(in crate::world) fn toward(dx: i32, dy: i32) -> Self {
        let (dx, dy) = if (dx, dy) == (0, 0) { (1, 0) } else { (dx, dy) };
        let length = f64::from(dx).hypot(f64::from(dy));
        let share = |n: i32| (100.0 * f64::from(n.abs()) / length).round() as i32;
        Self {
            step: (dx.signum() as i16, dy.signum() as i16),
            size: (share(dx), share(dy)),
            leftover: 0,
        }
    }

    /// The next step, each part -1, 0 or 1. A diagonal counts as vertical.
    pub(in crate::world) fn advance(&mut self) -> (i16, i16) {
        let (x, y) = self.size;
        let vertical = x <= y;
        let (major, minor) = if vertical { (y, x) } else { (x, y) };
        self.leftover += minor;
        let aside = self.leftover >= major;
        if aside {
            self.leftover -= major;
        }
        if vertical {
            (if aside { self.step.0 } else { 0 }, self.step.1)
        } else {
            (self.step.0, if aside { self.step.1 } else { 0 })
        }
    }

    /// The square after `from`, if it has coordinates.
    pub(in crate::world) fn step(&mut self, from: Point) -> Option<Point> {
        let (dx, dy) = self.advance();
        Some(Point {
            x: from.x.checked_add_signed(dx)?,
            y: from.y.checked_add_signed(dy)?,
        })
    }
}

/// A body leaves its square at a speed.
#[derive(Clone)]
pub(in crate::world) struct Throw {
    pub course: Course,
    /// Twice BN's velocity, which has half points. Ten points are one square.
    pub twice_velocity: u32,
    pub now: u64,
    /// Who threw: the attacker of every record of the flight.
    pub by: Combatant,
    /// Who gets the kills.
    pub credit: KillCredit,
}

impl Throw {
    /// The draws of a technique of the survivor: the offset of the point of
    /// aim (only with a spread), then the distance. `away` is the target seen
    /// from the attacker. A chosen direction `aim` draws nothing and goes the
    /// full distance.
    fn technique(
        t: &Technique,
        away: (i32, i32),
        aim: Option<(i32, i32)>,
        now: u64,
        credit: KillCredit,
        rolls: &mut Random,
    ) -> Self {
        let (line, distance) = if let Some(aim) = aim {
            (aim, u64::from(t.knockback))
        } else {
            let spread = i32::from(t.push.spread);
            let mut offset = || match spread {
                0 => 0,
                n => rolls.below(2 * n as u64 + 1) as i32 - n,
            };
            let (x, y) = (offset(), offset());
            (
                (away.0 - x, away.1 - y),
                1 + rolls.below(u64::from(t.knockback)),
            )
        };
        Self {
            course: Course::toward(line.0, line.1),
            twice_velocity: distance as u32 * if t.push.powerful { 25 } else { 20 },
            now,
            by: Combatant::Player,
            credit,
        }
    }
}

/// What became of a thrown body.
pub(in crate::world) struct Flung {
    pub outcome: Outcome,
    pub origin: Point,
    pub landing: Point,
    /// Whether any impact on the body had a force above 0.
    pub struck: bool,
}

impl Flung {
    pub(super) fn still(at: Point) -> Self {
        Self {
            outcome: Outcome::Hit,
            origin: at,
            landing: at,
            struck: false,
        }
    }
}

/// The blow that a technique throws with.
pub(super) struct ThrowingBlow<'t> {
    pub technique: &'t Technique,
    pub now: u64,
    /// Only the blow that the player pays for can take the survivor along.
    pub primary: bool,
    pub credit: KillCredit,
    /// Whether fangs and horns follow if the target survives the throw.
    pub natural: bool,
}

/// What Character::impact strikes against.
#[derive(Clone, Copy)]
enum Surface {
    Creature,
    Vehicle {
        sharp: bool,
        roof: bool,
    },
    Ground {
        sharp: bool,
        diggable: bool,
        swimmable: bool,
    },
}

/// The blow of one impact on a character, before armor.
struct Slam {
    force: u32,
    armor_percent: u16,
    modifier: f64,
    cut: u16,
}

/// Character::impact up to its damage. `landing` is the fall modifier when the
/// struck square is the character's own. None is no damage and no fall.
fn slam(force: u32, surface: Surface, landing: Option<f64>, absorber: bool) -> Option<Slam> {
    let mut effective = force;
    let mut modifier = landing.unwrap_or(1.0);
    let mut cut = 0;
    let mut armor = 25.0;
    match surface {
        Surface::Creature => {
            armor = 50.0;
            modifier = 1.0;
        }
        Surface::Vehicle { sharp, roof } => {
            if sharp {
                cut = force;
            }
            if roof && landing.is_some() {
                effective /= 2;
            }
        }
        Surface::Ground {
            sharp,
            diggable,
            swimmable,
        } => {
            cut = if sharp { 5 } else { 0 };
            effective += if diggable { 0 } else { 3 };
            if swimmable {
                effective /= 4;
            }
        }
    }
    if effective > 30 {
        let ratio = 30.0 / f64::from(effective);
        armor *= ratio;
        if modifier < 1.0 {
            modifier = (30.0 * modifier + modifier.powf(ratio) * f64::from(effective - 30))
                / f64::from(effective);
        }
    }
    // This test uses the force before the ground adds to it.
    if landing.is_some() && modifier < 1.0 && modifier * f64::from(force) < 5.0 {
        return None;
    }
    if absorber {
        effective = effective.saturating_sub(15);
        modifier = modifier.min(0.25);
    }
    Some(Slam {
        force: effective,
        armor_percent: armor.round() as u16,
        modifier,
        cut: cut.min(u32::from(u16::MAX)) as u16,
    })
}

/// BN bodyweight of a character: a fixed BMI of 25 at a height in cm.
fn body_grams(height: u64) -> u64 {
    height * height * 5 / 2
}

impl World<'_> {
    /// Whether techniques of this game throw by BN game::fling_creature.
    pub fn throws_by_impact(&self) -> bool {
        self.in_wave(gates::COMBAT_KNOCKBACK) && self.advanced_tactics_enabled()
    }

    /// Whether the next attack can use a technique whose direction the player
    /// chooses.
    pub fn can_aim_throw(&self) -> bool {
        let aimed =
            |t: &Technique| t.knockback > 0 && t.push.controlled && self.technique_is_attack(t);
        self.throws_by_impact()
            && self.hp > 0
            && self.boarded_vehicle().is_none()
            && !self.is_riding()
            && !self.mutation_powered("SHELL2")
            && if self.automatic_techniques() {
                self.weapon_techniques().any(aimed)
            } else {
                self.active_technique().is_some_and(aimed)
            }
    }

    /// Whether this blow on the monster throws it.
    pub(super) fn throws(&self, index: usize, t: &Technique) -> bool {
        t.knockback > 0
            && self.throws_by_impact()
            && !self.zombies[index].has_monster_flag("IMMOBILE")
    }

    /// The monster that [`crate::Action::Hurl`] throws, or why it cannot.
    pub(in crate::world) fn hurl_target(
        &self,
        target: Direction,
        toward: Direction,
    ) -> std::result::Result<usize, Outcome> {
        let at = self.player.neighbor(target).ok_or(Outcome::NoTarget)?;
        let index = self
            .zombies
            .iter()
            .position(|z| z.position == at)
            .ok_or(Outcome::NoTarget)?;
        if !self.can_aim_throw()
            || self.zombies[index].has_monster_flag("IMMOBILE")
            || at.neighbor(toward) == Some(self.player)
        {
            return Err(Outcome::Blocked);
        }
        Ok(index)
    }

    /// The technique of a hit in the order of Character::perform_technique,
    /// and then the blow. On `Blocked` the world is as before.
    pub(super) fn throwing_blow(
        &mut self,
        index: usize,
        report: &mut AttackReport,
        blow: ThrowingBlow<'_>,
        combo: &mut Combo,
        rolls: &mut Random,
        blasts: &mut BlastQueue,
    ) -> Outcome {
        let before = self.clone();
        let ThrowingBlow {
            technique: t,
            now,
            primary,
            credit,
            natural,
        } = blow;
        let slot = self.zombies[index].spawn_index;
        let kind = self.zombies[index].kind;
        let mut effects = t.effects;
        // The weapon drops where the target lands.
        effects.disarm = false;
        self.martial_effects(index, effects, now, rolls);
        if self.martial_selection_enabled() && t.selection.side_switch {
            self.switch_side(index);
        }
        let at = self.zombies[index].position;
        let aim = self
            .throw_aim
            .filter(|_| primary && t.push.controlled)
            .and_then(|dir| {
                let origin = Point { x: 1, y: 1 };
                let end = origin.neighbor(dir)?;
                Some((i32::from(end.x) - 1, i32::from(end.y) - 1))
            });
        let away = self.melee_delta(at);
        let throw = Throw::technique(t, away, aim, now, credit, rolls);
        self.combat_state().rolls = *rolls;
        let flung = self.hurl(Target::Monster(slot), throw, blasts);
        *rolls = self.combat_state().rolls;
        if flung.outcome == Outcome::Blocked {
            *self = before;
            return Outcome::Blocked;
        }
        let moved = flung.landing != flung.origin;
        if let Some(i) = self.monster_index(slot) {
            let actor = &mut self.zombies[i];
            if moved && !actor.has_monster_flag("FLIES") {
                let turns = |n: u64| now.saturating_add(n * u64::from(MOVES_PER_TURN));
                if t.push.controlled {
                    actor.timers.down_until = actor.down_until().max(turns(3));
                } else if !flung.struck && actor.down_until() <= now && rolls.below(4) != 0 {
                    actor.timers.down_until = turns(1);
                }
                if actor.disabled_until() > now {
                    actor.timers.release_grip();
                    actor.credit = 0;
                }
            }
            if t.effects.disarm {
                let mut effects = t.effects;
                effects.stun = 0;
                effects.down = 0;
                self.martial_effects(i, effects, now, rolls);
            }
        }
        if primary
            && t.push.follow
            && moved
            && self.zones.edge.is_none()
            && self.may_follow(flung.origin)
        {
            self.arrive(flung.origin);
            self.refresh_senses();
        }
        let Some(i) = self.monster_index(slot) else {
            // The throw killed it: the blow lands on nothing.
            report.damage.clear();
            self.last_target = Some(kind);
            return Outcome::Killed;
        };
        if natural && self.natural_body() {
            let dodge = {
                let target = &self.zombies[i];
                let defenses = self.monster_defenses(target);
                self.dodge_roll_of(target, defenses.as_deref(), now)
            };
            let accuracy = self.natural_accuracy(now);
            *combo = self.natural_strikes(i, accuracy, dodge, rolls);
        }
        let outcome = self.damage_with_combo(i, report, combo, credit, blasts);
        if outcome == Outcome::Blocked {
            *self = before;
            *combo = Combo::default();
        }
        outcome
    }

    /// Whether the survivor steps after a thrown target, BN
    /// game::get_dangerous_tile and the tests of perform_technique.
    fn may_follow(&self, p: Point) -> bool {
        self.hp > 0
            && !self.is_riding()
            && self.boarded_vehicle().is_none()
            && self.free_square(p)
            && !self.deep(p)
            && !self.dangerous_walk(p)
    }

    /// Both a follow-up after a knockback and the NPC menu ask whether a
    /// normal step would expose the survivor to a new, known hazard.
    pub(in crate::world) fn dangerous_walk(&self, p: Point) -> bool {
        // A field of the kind that the survivor already stands in is no news.
        let field = self.harmful_field(p)
            && (!self.harmful_field(self.player)
                || self
                    .fields_at(p)
                    .any(|(kind, _)| self.field_at(self.player, kind) == 0));
        field
            || self.trap_on_the_way(p)
            || (!self.vehicle_mount_flag(p, "BOARDABLE") && self.hurts_to_step(p))
    }

    /// ROUGH ground against thin footwear, or SHARP ground against a body
    /// that is not proof against a cut of 10.
    pub(in crate::world) fn hurts_to_step(&self, p: Point) -> bool {
        self.map.at(p).is_some_and(|cell| self.ground_hurts(cell))
    }

    /// The same for a square of any area.
    pub(in crate::world) fn ground_hurts(&self, cell: Cell<'_>) -> bool {
        let here = self.map.at(self.player);
        let new = |name| has_flag(cell, name) && !here.is_some_and(|c| has_flag(c, name));
        let foot = |side| match side {
            Side::Left => BodySite::FootL,
            Side::Right => BodySite::FootR,
        };
        if new("ROUGH")
            && [Side::Left, Side::Right].into_iter().any(|side| {
                self.worn_resistance(foot(side), DamageType::Bash, |a, _| a.covers_foot(side)) < 5
            })
        {
            return true;
        }
        let dexterity = self.survivor.map_or(8, |s| s.dexterity);
        new("SHARP")
            && dexterity < 78
            && (BodyPart::MAIN
                .into_iter()
                .chain([BodyPart::Eyes])
                .any(|part| {
                    self.worn_resistance(part.into(), DamageType::Cut, |a, worn| {
                        a.covers_on(part, worn)
                    }) < 10
                })
                || [Side::Left, Side::Right].into_iter().any(|side| {
                    self.worn_resistance(foot(side), DamageType::Cut, |a, _| a.covers_foot(side))
                        < 10
                }))
    }

    /// The armor of the worn layers that `covers` picks, plus the mutations.
    fn worn_resistance(
        &self,
        site: BodySite,
        kind: DamageType,
        covers: impl Fn(crate::ArmorStats, Option<Side>) -> bool,
    ) -> u32 {
        let worn = self
            .worn_armor_ids()
            .filter_map(|id| {
                let item = self.instance(id)?.kind;
                let armor = self.armor_stats(item)?;
                let damage = self.armor_damage(id)?;
                covers(armor, self.shield_side())
                    .then(|| u32::from(self.armor_profile(item)?.resistance(kind, damage)).into())?
            })
            .fold(0, u32::saturating_add);
        let natural = if self.natural_body() {
            self.mutation_resistance(site, kind) as u32
        } else {
            u32::from(self.mutation_armor(kind))
        };
        worn + natural
    }

    /// The first records of a flight of a character go before its damage.
    fn record_flight(&mut self, records: usize, report: AttackReport) {
        let log = self
            .combat_state()
            .report
            .get_or_insert_with(Default::default);
        log.attacks.insert(records.min(log.attacks.len()), report);
    }

    fn flight_surface(&self, at: Point) -> Surface {
        if self.vehicle_obstacle(at) || self.vehicle_mount_flag(at, "ROOF") {
            return Surface::Vehicle {
                sharp: self.vehicle_mount_flag(at, "SHARP"),
                roof: self.vehicle_mount_flag(at, "ROOF"),
            };
        }
        let cell = self.map.at(at);
        let flag = |name| cell.is_some_and(|c| has_flag(c, name));
        Surface::Ground {
            sharp: flag("SHARP"),
            diggable: cell.is_some_and(|c| c.terrain.flags.contains("DIGGABLE")),
            swimmable: flag("SWIMMABLE") && cell.is_some_and(|c| c.furniture.is_none()),
        }
    }

    /// Character::impact on the survivor. Returns what the body lost.
    fn survivor_impact(
        &mut self,
        force: u32,
        surface: Surface,
        landing: Option<f64>,
        throw: &Throw,
    ) -> u32 {
        if force == 0 {
            return 0;
        }
        let absorber = self.bionic_active("bio_shock_absorber");
        let Some(hit) = slam(force, surface, landing, absorber) else {
            return 0;
        };
        let before = self.damage_taken;
        if hit.modifier * f64::from(hit.force) >= 5.0 {
            for part in BodyPart::MAIN {
                let percent = self.combat_state().rolls.below(41) as u32 + 60;
                let bash = (hit.force * percent / 100).min(u32::from(u16::MAX)) as u16;
                for (kind, amount, scale) in [
                    (DamageType::Bash, bash, hit.modifier),
                    (DamageType::Cut, hit.cut, 1.0),
                ] {
                    if amount == 0 || self.hp == 0 {
                        continue;
                    }
                    let units = [DamageUnit {
                        kind,
                        amount,
                        penetration: 0,
                    }];
                    let impact = Impact {
                        units: &units,
                        scale,
                        shot: None,
                    };
                    self.resolve_impact(
                        AttackReport::landed(throw.by.clone(), Combatant::Player),
                        part,
                        impact,
                        true,
                        Some(hit.armor_percent),
                        Default::default(),
                    );
                }
            }
        }
        let lost = u32::from(self.damage_taken.saturating_sub(before));
        let falls = self.combat_state().rolls.below(1000) < (hit.modifier * 1000.0) as u64;
        if falls && self.hp > 0 && self.combat_effects_enabled() {
            let sides = (3.0 * hit.modifier) as u64 + 1;
            let seconds = 1 + self.combat_state().rolls.below(sides) as u16;
            self.inflict(CombatCondition::Downed, throw.now, seconds);
        }
        lost
    }

    /// A monster in the way of a character: both take the same blow, the
    /// thrown one first. Returns the speed that the collision took and whether
    /// the way is free.
    fn run_into(
        &mut self,
        other: usize,
        speed: u32,
        throw: &Throw,
        blasts: &mut BlastQueue,
        thrown: impl FnOnce(&mut Self, u32),
    ) -> Option<(u32, bool)> {
        let actor = &self.zombies[other];
        let hp = actor.definition.map_or(actor.max_hp(), |d| d.hp);
        let at = actor.position;
        let force = speed.min(3 * u32::from(hp));
        let mut report = AttackReport::landed(
            throw.by.clone(),
            Combatant::Monster(actor.kind.id().to_owned()),
        );
        let hit = impact_roll(&mut self.combat_state().rolls, force, 6);
        thrown(self, hit);
        self.fling_impact(other, at, hit, throw.now, &mut report);
        let outcome = self.flight_damage(other, &mut report, throw.credit, blasts);
        if outcome == Outcome::Blocked {
            return None;
        }
        self.combat_state().record(report);
        Some((force, outcome == Outcome::Killed))
    }

    /// The obstacle part of a flight: how much speed the square takes.
    fn obstacle_force(&self, p: Point, speed: u32) -> u32 {
        if self.vehicle_obstacle(p) {
            return speed.saturating_sub(2);
        }
        let strength = self.map.at(p).and_then(|tile| {
            let site = &tile.furniture.unwrap_or(tile.terrain).site;
            self.bash_rule(site).map(|b| 2 * u32::from(b.max))
        });
        speed.min(strength.unwrap_or(0))
    }

    /// Break what a flight hit. An error means that the debris found no room.
    fn break_obstacle(&mut self, p: Point, strength: u16, now: u64) -> Result<()> {
        if self.vehicle_obstacle(p) {
            self.gate_impact(p, strength);
            return Ok(());
        }
        let bashable = self.map.at(p).is_some_and(|t| {
            self.bash_rule(&t.furniture.unwrap_or(t.terrain).site)
                .is_some()
        });
        if self.settlement_enabled() && bashable {
            self.bash_with_force(p, strength)?;
            self.noise(p, 95, now);
        }
        Ok(())
    }

    pub(in crate::world) fn fling_for_balance(&mut self, body: Target, now: u64, by: Combatant) {
        let degrees = self.combat_state().rolls.below(360) as f64;
        let rad = degrees.to_radians();
        let dx = (rad.cos() * 1000.0).round() as i32;
        let dy = (rad.sin() * 1000.0).round() as i32;
        let throw = Throw {
            course: Course::toward(dx, dy),
            twice_velocity: 20,
            now,
            by,
            credit: KillCredit::Other,
        };
        let mut blasts = BlastQueue::default();
        self.hurl(body, throw, &mut blasts);
        blasts.resolve(self);
    }

    /// game::fling_creature for the survivor. Ledges stay with `climb.rs`:
    /// a square without a floor stops the flight.
    pub(super) fn fling_survivor(&mut self, throw: &Throw, blasts: &mut BlastQueue) -> Flung {
        let origin = self.player;
        let mut flung = Flung::still(origin);
        if self.hp == 0
            || self.boarded_vehicle().is_some()
            || self.is_riding()
            || self.injuries().is_none()
            || !self.combat_enabled()
        {
            return flung;
        }
        self.reset_aim();
        self.running = false;
        let records = self.combat_report().map_or(0, |log| log.attacks.len());
        let size = self.mounts.map_or((0, 175), |_| self.rider_size());
        let grams = body_grams(size.1) + self.load().weight_mg / 1000;
        let mut course = throw.course;
        let mut speed = throw.twice_velocity;
        let mut path = Vec::new();
        for _ in 0..throw.twice_velocity / 20 {
            let Some(p) = course.step(self.player) else {
                break;
            };
            let Some(tile) = self.map.at(p) else { break };
            if !self.map.supported(tile) || self.npc_at(p).is_some() {
                break;
            }
            if path.last().is_some_and(|&last| last != self.player) {
                path.pop();
            }
            path.push(p);
            let mut through = true;
            let mut taken = false;
            if let Some(other) = self.zombies.iter().position(|z| z.position == p) {
                let Some((force, dead)) =
                    self.run_into(other, speed, throw, blasts, |world, hit| {
                        flung.struck |= hit > 0;
                        world.survivor_impact(hit, Surface::Creature, None, throw);
                    })
                else {
                    flung.outcome = Outcome::Blocked;
                    return flung;
                };
                through = dead;
                taken = dead && self.zombies.iter().any(|z| z.position == p);
                speed -= force;
            } else if self.vehicle_obstacle(p) || tile.move_cost().is_none() {
                let force = self.obstacle_force(p, speed);
                let hit = impact_roll(&mut self.combat_state().rolls, force, 9);
                flung.struck |= hit > 0;
                let surface = self.flight_surface(p);
                self.survivor_impact(hit, surface, None, throw);
                let strength = obstacle_strength(grams, size.0, speed);
                if self.break_obstacle(p, strength, throw.now).is_err() {
                    flung.outcome = Outcome::Blocked;
                    return flung;
                }
                through = !self.vehicle_obstacle(p)
                    && (self.map.standing_cost(p).is_some() || self.deep(p));
                speed -= force;
            }
            if self.hp == 0 || !through {
                break;
            }
            if taken {
                continue;
            }
            if self.player != origin {
                self.enter_player_web();
            }
            self.player = p;
            flung.landing = p;
        }
        let landing = self.player;
        if landing != origin {
            for monster in &mut self.zombies {
                monster.timers.release_grip();
            }
            self.rider_scent(origin);
        }
        let swimmable = self
            .map
            .at(landing)
            .is_some_and(|c| has_flag(c, "SWIMMABLE"));
        if self.hp > 0 && !swimmable {
            let force = impact_roll(&mut self.combat_state().rolls, speed, 9);
            if force > 0 {
                flung.struck = true;
                let surface = self.flight_surface(landing);
                let modifier = self.fall_modifier();
                let lost = self.survivor_impact(force, surface, Some(modifier), throw);
                let strength = u32::from(obstacle_strength(grams, size.0, speed)).max(lost) / 4;
                let bashable = self.map.at(landing).is_some_and(|t| {
                    self.bash_rule(&t.furniture.unwrap_or(t.terrain).site)
                        .is_some()
                });
                if self.settlement_enabled() && bashable {
                    let _ = self.bash_with_force(landing, strength.min(u32::from(u16::MAX)) as u16);
                }
            }
        }
        let mut report = AttackReport::landed(throw.by.clone(), Combatant::Player);
        report.trajectory = Some(AttackPath {
            gun: None,
            origin,
            aim: None,
            path,
            landing,
        });
        self.record_flight(records, report);
        if self.hp > 0 {
            self.enter_water();
            if !swimmable {
                self.on_player_trap();
            }
            self.refresh_senses();
        }
        flung.landing = self.player;
        flung.outcome = if self.hp == 0 {
            Outcome::Killed
        } else {
            Outcome::Hit
        };
        flung
    }

    /// Character::impact on a resident, who has one pool of health, no armor
    /// and no fall.
    fn resident_impact(&mut self, id: u32, force: u32, surface: Surface, throw: &Throw) {
        if force == 0 || !self.npc(id).is_some_and(|n| n.alive()) {
            return;
        }
        let Some(hit) = slam(force, surface, None, false) else {
            return;
        };
        if hit.modifier * f64::from(hit.force) < 5.0 {
            return;
        }
        let percent = self.combat_state().rolls.below(41) as u32 + 60;
        let bash = (hit.force * percent / 100).min(u32::from(u16::MAX)) as u16;
        let units = [(DamageType::Bash, bash), (DamageType::Cut, hit.cut)].map(|(kind, amount)| {
            DamageUnit {
                kind,
                amount,
                penetration: 0,
            }
        });
        let units = &units[..if hit.cut > 0 { 2 } else { 1 }];
        let mut report = AttackReport::landed(throw.by.clone(), Combatant::Resident(id));
        if self.residents_defend() {
            report.part = Some(BodyPart::Torso);
        }
        self.hit_resident(id, report, Impact::ordinary(units));
    }

    /// game::fling_creature for a resident. Passengers stay in their seats.
    pub(super) fn fling_resident(
        &mut self,
        id: u32,
        throw: &Throw,
        blasts: &mut BlastQueue,
    ) -> Flung {
        let zone = self.active_zone().to_owned();
        let Some(origin) = self
            .npc(id)
            .filter(|n| n.alive() && n.zone == zone)
            .map(|n| n.position)
        else {
            return Flung::still(self.player);
        };
        let mut flung = Flung::still(origin);
        if self.is_vehicle_passenger(id) {
            return flung;
        }
        let records = self.combat_report().map_or(0, |log| log.attacks.len());
        let alive = |world: &Self| world.npc(id).is_some_and(|n| n.alive());
        let grams = body_grams(175);
        let mut at = origin;
        let mut course = throw.course;
        let mut speed = throw.twice_velocity;
        let mut path: Vec<Point> = Vec::new();
        for _ in 0..throw.twice_velocity / 20 {
            let Some(p) = course.step(at) else { break };
            let Some(tile) = self.map.at(p) else { break };
            if !self.map.supported(tile) || self.npc_at(p).is_some() || p == self.player {
                break;
            }
            if path.last().is_some_and(|&last| last != at) {
                path.pop();
            }
            path.push(p);
            let mut through = true;
            let mut taken = false;
            if let Some(other) = self.zombies.iter().position(|z| z.position == p) {
                let Some((force, dead)) =
                    self.run_into(other, speed, throw, blasts, |world, hit| {
                        flung.struck |= hit > 0;
                        world.resident_impact(id, hit, Surface::Creature, throw);
                    })
                else {
                    flung.outcome = Outcome::Blocked;
                    return flung;
                };
                through = dead;
                taken = dead && self.zombies.iter().any(|z| z.position == p);
                speed -= force;
            } else if self.vehicle_obstacle(p) || tile.move_cost().is_none() {
                let force = self.obstacle_force(p, speed);
                let hit = impact_roll(&mut self.combat_state().rolls, force, 9);
                flung.struck |= hit > 0;
                let surface = self.flight_surface(p);
                self.resident_impact(id, hit, surface, throw);
                let strength = obstacle_strength(grams, 0, speed);
                if self.break_obstacle(p, strength, throw.now).is_err() {
                    flung.outcome = Outcome::Blocked;
                    return flung;
                }
                through = !self.vehicle_obstacle(p) && self.map.standing_cost(p).is_some();
                speed -= force;
            }
            if !alive(self) || !through || self.map.standing_cost(p).is_none() {
                break;
            }
            if taken {
                continue;
            }
            self.npc_mut(id).position = p;
            at = p;
            flung.landing = p;
        }
        let swimmable = self.map.at(at).is_some_and(|c| has_flag(c, "SWIMMABLE"));
        if alive(self) && !swimmable {
            let force = impact_roll(&mut self.combat_state().rolls, speed, 9);
            flung.struck |= force > 0;
            let surface = self.flight_surface(at);
            self.resident_impact(id, force, surface, throw);
        }
        let mut report = AttackReport::landed(throw.by.clone(), Combatant::Resident(id));
        report.trajectory = Some(AttackPath {
            gun: None,
            origin,
            aim: None,
            path,
            landing: at,
        });
        self.record_flight(records, report);
        flung.outcome = if alive(self) {
            Outcome::Hit
        } else {
            Outcome::Killed
        };
        flung
    }

    /// The saved record of a body that the survivor or a monster threw. The
    /// steps of its path are checked with those of every other trajectory.
    pub(in crate::world) fn validate_thrown_body(
        &self,
        attack: &AttackReport,
        trail: &AttackPath,
    ) -> Result<()> {
        let range = self
            .map
            .catalog()
            .techniques()
            .map(Technique::throw_range)
            .max()
            .unwrap_or(0);
        let range = if self.in_wave(gates::COMBAT_BLAST_FLING) {
            range.max(50)
        } else {
            range
        };
        ensure!(
            self.in_wave(gates::COMBAT_KNOCKBACK)
                && trail.gun.is_none()
                && trail.aim.is_none()
                && attack.spell.is_none()
                && attack.weapon_attack.is_none()
                && attack.technique.is_none()
                && attack.block.is_none()
                && attack.aimed_mount.is_none()
                && !attack.retaliation
                && attack.source == crate::AttackSource::Melee
                && attack.result == HitResult::Hit
                && (attack.attack_roll, attack.dodge_roll) == (0, 0)
                && (matches!(attack.defender, Combatant::Monster(_))
                    || self.in_wave(gates::COMBAT_BLAST_FLING))
                && self.map.at(trail.origin).is_some()
                && trail.path.len() <= usize::from(range),
            "invalid thrown body record"
        );
        let mut previous = trail.origin;
        let mut before = previous;
        for &p in &trail.path {
            ensure!(
                self.map.at(p).is_some()
                    && previous.x.abs_diff(p.x).max(previous.y.abs_diff(p.y)) == 1,
                "invalid attack path step"
            );
            before = previous;
            previous = p;
        }
        ensure!(
            trail.landing == previous || trail.landing == before,
            "invalid landing position"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        community::CommunityCatalog, Catalog, FieldKind, Item, MapLibrary, MapSpec, Survivor, Wave,
    };
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    fn checkout() -> (&'static Catalog, &'static CommunityCatalog) {
        static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
        let (data, _) = DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_with_maps(&root).unwrap()
        });
        (data, data.community_catalog().unwrap())
    }

    fn p(x: u16) -> Point {
        Point { x, y: 0 }
    }

    /// One row of floor. `#` is a wall, `_` ground with SHARP, `~` deep water.
    fn lane(row: &str, at: u16, rolls: u64) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":[row],"fill_ter":"t_floor",
            "terrain":{"#":"t_wall","_":"t_window_frame","~":"t_water_dp"},
        }))
        .unwrap();
        let mut w = World::new(spec.build(checkout().0).unwrap(), p(at)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor {
            dexterity: 8,
            ..Survivor::new(checkout().0)
        })
        .unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.combat_state().rolls = Random(rolls);
        w
    }

    fn east(twice_velocity: u32) -> Throw {
        Throw {
            course: Course::toward(1, 0),
            twice_velocity,
            now: 0,
            by: Combatant::Monster("mon_zombie_hulk".into()),
            credit: KillCredit::Other,
        }
    }

    fn hurl(w: &mut World<'_>, body: Target, throw: Throw) -> Flung {
        w.hurl(body, throw, &mut BlastQueue::default())
    }

    fn parts(w: &World<'_>) -> Vec<u16> {
        let injuries = w.injuries().unwrap();
        BodyPart::MAIN
            .iter()
            .map(|&part| injuries.part(part).hp)
            .collect()
    }

    fn lost(before: &[u16], w: &World<'_>) -> Vec<u16> {
        before.iter().zip(parts(w)).map(|(a, b)| a - b).collect()
    }

    fn downed_seconds(w: &World<'_>) -> u64 {
        (1..=10)
            .filter(|s| w.downed_at(s * u64::from(MOVES_PER_TURN) - 1))
            .count() as u64
    }

    /// The line of a throw is BN's tileray. Walk five steps along the offsets
    /// of its table and all their mirrors; a wrong rounding of the shares (89
    /// and 45 for (2, 1)) would move one of these squares.
    #[test]
    fn a_course_follows_bn_tileray() {
        let table = [
            ((1, 0), [(1, 0), (2, 0), (3, 0), (4, 0), (5, 0)]),
            ((1, 1), [(1, 1), (2, 2), (3, 3), (4, 4), (5, 5)]),
            ((2, 1), [(1, 0), (2, 1), (3, 1), (4, 2), (5, 2)]),
            ((3, 1), [(1, 0), (2, 0), (3, 1), (4, 1), (5, 1)]),
            ((3, 2), [(1, 0), (2, 1), (3, 1), (4, 2), (5, 3)]),
            ((4, 1), [(1, 0), (2, 0), (3, 0), (4, 0), (5, 1)]),
        ];
        for ((dx, dy), squares) in table {
            for (mx, my, swap) in [
                (1, 1, false),
                (-1, 1, false),
                (1, -1, false),
                (-1, -1, false),
                (1, 1, true),
                (-1, -1, true),
            ] {
                // The exact diagonal is its own swap.
                if swap && dx == dy {
                    continue;
                }
                let turn = |x: i32, y: i32| {
                    let (x, y) = if swap { (y, x) } else { (x, y) };
                    (x * mx, y * my)
                };
                let (ax, ay) = turn(dx, dy);
                let mut course = Course::toward(ax, ay);
                let mut at = (0, 0);
                for square in squares {
                    let step = course.advance();
                    at = (at.0 + i32::from(step.0), at.1 + i32::from(step.1));
                    assert_eq!(at, turn(square.0, square.1), "({ax}, {ay})");
                }
            }
        }
        assert_eq!(Course::toward(0, 0).advance(), (1, 0));
    }

    /// The offset of the point of aim bends a throw. Count the first step of
    /// every offset of spread 1 and 2 for a target to the east: these are the
    /// odds that BN has.
    #[test]
    fn a_spread_bends_the_first_step_with_bn_odds() {
        for (spread, expected) in [
            (
                1,
                vec![
                    ((0, -1), 1),
                    ((0, 1), 1),
                    ((1, -1), 1),
                    ((1, 0), 5),
                    ((1, 1), 1),
                ],
            ),
            (
                2,
                vec![
                    ((-1, -1), 1),
                    ((-1, 0), 1),
                    ((-1, 1), 1),
                    ((0, -1), 4),
                    ((0, 1), 4),
                    ((1, -1), 2),
                    ((1, 0), 10),
                    ((1, 1), 2),
                ],
            ),
        ] {
            let mut seen = std::collections::BTreeMap::new();
            for x in -spread..=spread {
                for y in -spread..=spread {
                    *seen.entry(Course::toward(1 - x, -y).advance()).or_insert(0) += 1;
                }
            }
            assert_eq!(seen.into_iter().collect::<Vec<_>>(), expected, "{spread}");
        }
    }

    /// Character::impact by the numbers of BN: armor shares, the hard ground,
    /// the rescale above 30, the landing that costs nothing and the shock
    /// absorber. Each expected value is worked out by hand.
    #[test]
    fn a_slam_follows_character_impact() {
        let floor = Surface::Ground {
            sharp: false,
            diggable: false,
            swimmable: false,
        };
        let creature = slam(5, Surface::Creature, None, false).unwrap();
        assert_eq!(
            (creature.force, creature.armor_percent, creature.modifier),
            (5, 50, 1.0)
        );
        let wall = slam(5, floor, None, false).unwrap();
        assert_eq!((wall.force, wall.armor_percent, wall.cut), (8, 25, 0));
        // 0.84 * 5 < 5: nothing, although the ground would add 3.
        assert!(slam(5, floor, Some(0.84), false).is_none());
        assert_eq!(slam(6, floor, Some(0.84), false).unwrap().force, 9);
        // Force 60 on open ground: 63, armor 25 * 30 / 63, modifier
        // (30 * 0.5 + 0.5^(30/63) * 33) / 63 = 0.6146.
        let hard = slam(60, floor, Some(0.5), false).unwrap();
        assert_eq!(hard.armor_percent, 12);
        assert!((hard.modifier - 0.6146).abs() < 0.001, "{}", hard.modifier);
        let soft = slam(20, floor, None, true).unwrap();
        assert_eq!((soft.force, soft.modifier), (8, 0.25));
        let sharp = Surface::Vehicle {
            sharp: true,
            roof: true,
        };
        let roof = slam(20, sharp, Some(1.0), false).unwrap();
        assert_eq!((roof.force, roof.cut), (10, 20));
    }

    /// The common function throws the survivor against a wall at speed 10.
    /// BN rolls force 1 (effective 4: no damage) or 2 (effective 5: 3 to 5 on
    /// each of six parts) and knocks a character down for 1 to 4 seconds.
    #[test]
    fn the_survivor_hits_a_wall_by_character_impact() {
        let mut seen = [false; 2];
        for rolls in 0..200 {
            let mut w = lane("..#", 1, rolls);
            let before = parts(&w);
            let flung = hurl(&mut w, Target::Player, east(20));
            assert_eq!((flung.outcome, w.player()), (Outcome::Hit, p(1)));
            let lost = lost(&before, &w);
            if lost.iter().all(|&n| n == 0) {
                seen[0] = true;
            } else {
                assert!(lost.iter().all(|n| (3..=5).contains(n)), "{lost:?}");
                seen[1] = true;
            }
            assert!((1..=4).contains(&downed_seconds(&w)));
        }
        assert_eq!(seen, [true; 2]);
    }

    /// Landing on open floor after three squares. The fall modifier of a
    /// dexterity 8 survivor without clothes or dodge is 0.84: force 3 to 5
    /// costs nothing, force 6 costs 4 to 8 per part, and 84 % fall.
    #[test]
    fn the_survivor_lands_by_the_fall_modifier() {
        let (mut free, mut hurt, mut falls) = (0, 0, 0);
        for rolls in 0..1000 {
            let mut w = lane("..........", 1, rolls);
            assert_eq!(w.fall_modifier(), 0.84);
            let before = parts(&w);
            hurl(&mut w, Target::Player, east(60));
            assert_eq!(w.player(), p(4));
            let lost = lost(&before, &w);
            if lost.iter().all(|&n| n == 0) {
                free += 1;
                assert_eq!(downed_seconds(&w), 0);
            } else {
                assert!(lost.iter().all(|n| (4..=8).contains(n)), "{lost:?}");
                hurt += 1;
                falls += u32::from(downed_seconds(&w) > 0);
                assert!(downed_seconds(&w) <= 3);
            }
        }
        assert!(free > 0 && hurt > 0);
        assert!((falls * 100 / hurt).abs_diff(84) <= 8, "{falls}/{hurt}");
    }

    /// A monster in the way takes the same blow as the survivor: at speed 30
    /// force 5 to 10. A zombie loses at most 60, the survivor at most 10 on a
    /// part, and the flight ends on the square before it.
    #[test]
    fn the_survivor_runs_into_a_monster() {
        for rolls in 0..40 {
            let mut w = lane("......", 1, rolls);
            w.spawn_monster(p(2), "mon_zombie").unwrap();
            let hp = w.zombies[0].hp;
            let before = parts(&w);
            hurl(&mut w, Target::Player, east(60));
            assert_eq!(w.player(), p(1));
            let taken = hp - w.zombies[0].hp;
            assert!(taken <= 60, "{taken}");
            assert!(lost(&before, &w).iter().all(|&n| n <= 10 + 6));
        }
    }

    /// A resident is thrown by the same function: the wall takes its health
    /// once, the record names the resident, and nobody falls.
    #[test]
    fn a_resident_is_thrown_by_the_same_function() {
        let (_, community) = checkout();
        let mut hurt = false;
        for rolls in 0..40 {
            let mut w = lane("....#", 0, rolls);
            w.enable_community(community).unwrap();
            let id = w.spawn_npc("NPC_evac_shelter_survivor", p(3)).unwrap();
            let hp = w.npc(id).unwrap().hp;
            hurl(&mut w, Target::Resident(id), east(40));
            assert_eq!(w.npc(id).unwrap().position, p(3));
            hurt |= w.npc(id).unwrap().hp < hp;
        }
        assert!(hurt);
    }

    /// A kill by somebody else's throw is not the survivor's, and a throw
    /// toward the survivor stops before the survivor's square.
    #[test]
    fn a_throw_by_another_gives_no_kill_and_stops_at_the_survivor() {
        let mut w = lane("...#..", 0, 7);
        w.spawn_monster(p(2), "mon_squirrel").unwrap();
        w.zombies[0].hp = 1;
        let slot = w.zombies[0].spawn_index;
        hurl(&mut w, Target::Monster(slot), east(80));
        assert!(w.zombies.is_empty());
        assert_eq!(w.kills(), 0);

        let mut w = lane("......", 1, 7);
        w.spawn_monster(p(3), "mon_zombie").unwrap();
        let slot = w.zombies[0].spawn_index;
        let mut back = east(80);
        back.course = Course::toward(-1, 0);
        let flung = hurl(&mut w, Target::Monster(slot), back);
        assert_eq!((flung.landing, w.player()), (p(2), p(1)));
    }

    /// A game saved on the turn of a throw has to open again, whoever threw
    /// and whoever flew: a hulk, a mech, a tendril, a technique or blast of
    /// the survivor. Throw the survivor, a resident and a monster over open
    /// floor, into a wall and into a crowd, and restore the save each time.
    /// Hulks live through it, so no death has to be counted here.
    #[test]
    fn a_save_opens_after_any_throw() {
        let (_, community) = checkout();
        let throwers = [
            Combatant::Player,
            Combatant::Monster("mon_zombie_hulk".into()),
            Combatant::Monster("mon_zombie_crushed_giant".into()),
            Combatant::Monster("mon_mech_lifter".into()),
        ];
        for (row, crowd) in [("............", false), ("...#", false), ("........", true)] {
            for (n, by) in throwers.iter().enumerate() {
                for body in 0..3 {
                    let person = "NPC_evac_shelter_survivor";
                    let mut w = lane(row, if body == 0 { 2 } else { 0 }, 7 + n as u64);
                    w.enable_community(community).unwrap();
                    let flying = match body {
                        0 => Target::Player,
                        1 => Target::Resident(w.spawn_npc(person, p(2)).unwrap()),
                        _ => {
                            w.spawn_monster(p(2), "mon_zombie_hulk").unwrap();
                            Target::Monster(w.zombies[0].spawn_index)
                        }
                    };
                    if crowd {
                        w.spawn_monster(p(4), "mon_zombie_hulk").unwrap();
                        w.spawn_npc(person, p(6)).unwrap();
                    }
                    let mut copy = w.clone();
                    let mut throw = east(200);
                    throw.by = by.clone();
                    hurl(&mut w, flying, throw);
                    let log = w.combat_report().unwrap();
                    assert!(log.attacks.iter().any(|a| a.trajectory.is_some()));
                    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                        .unwrap_or_else(|e| panic!("{row} {crowd} {by:?} {body}: {e:#}"));
                    assert_eq!(copy.combat_report(), w.combat_report());
                }
            }
        }
    }

    /// Loot that finds no room blocks the whole attack: the technique throw
    /// restores the world as it was, so no kill happens twice.
    #[test]
    fn a_throw_whose_loot_has_no_room_changes_nothing() {
        let data = checkout().0;
        let t = data.technique("tec_karate_roundhouse").unwrap();
        for seed in 0..64 {
            let mut w = lane("......", 1, seed);
            w.spawn_monster(p(2), "mon_zombie").unwrap();
            w.zombies[0].hp = 1;
            // No square accepts an empty stack, so the death cannot drop it.
            w.zombies[0].held = vec![(Item::Battery, 0)];
            let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
            let mut report =
                AttackReport::landed(Combatant::Player, Combatant::Monster("mon_zombie".into()));
            let mut rolls = Random(seed);
            let mut combo = Combo::default();
            let outcome = w.throwing_blow(
                0,
                &mut report,
                ThrowingBlow {
                    technique: t,
                    now: 0,
                    primary: true,
                    credit: KillCredit::Survivor,
                    natural: false,
                },
                &mut combo,
                &mut rolls,
                &mut BlastQueue::default(),
            );
            if outcome == Outcome::Blocked {
                assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), before);
                return;
            }
        }
        panic!("the loot never ran out of room");
    }

    /// game::get_dangerous_tile: the survivor follows onto free floor, and not
    /// into fire, deep water, another creature or SHARP ground.
    #[test]
    fn the_follow_step_refuses_dangerous_squares() {
        let w = lane("...._~", 1, 1);
        assert!(w.may_follow(p(2)));
        assert!(!w.may_follow(p(4)), "SHARP");
        assert!(!w.may_follow(p(5)), "deep water");
        assert!(!w.may_follow(p(1)), "occupied by the survivor");
        let mut burning = lane("......", 1, 1);
        burning
            .enable_environment(crate::Calendar::default(), 1)
            .unwrap();
        burning.add_field(p(2), FieldKind::Fire, 3).unwrap();
        assert!(!burning.may_follow(p(2)), "fire");
        burning.add_field(p(1), FieldKind::Fire, 3).unwrap();
        assert!(
            burning.may_follow(p(2)),
            "already in the same kind of field"
        );
        let mut crowded = lane("......", 1, 1);
        crowded.spawn_monster(p(2), "mon_zombie").unwrap();
        assert!(!crowded.may_follow(p(2)), "occupied");
    }

    /// game::prompt_dangerous_tile and "Dive into the water?" ask before a
    /// normal step. Put each kind of square beside the survivor. Plain floor
    /// and a creature that attacks anyway need no question.
    #[test]
    fn a_step_names_what_bn_asks_about() {
        use crate::{Direction::East, StepDanger, StepWarning};
        assert!(lane("......", 1, 1).step_warning(East).is_none());
        let sharp = lane(".._...", 1, 1);
        let Some(StepWarning::Danger(found)) = sharp.step_warning(East) else {
            panic!("SHARP");
        };
        assert!(matches!(found[..], [StepDanger::Ground(cell)] if has_flag(cell, "SHARP")));
        let shore = lane("..~...", 1, 1);
        assert!(matches!(shore.step_warning(East), Some(StepWarning::Water)));
        let swimmer = lane(".~~...", 1, 1);
        assert!(swimmer.step_warning(East).is_none(), "already in the water");
        let mut enemy = lane(".._...", 1, 1);
        enemy.spawn_monster(p(2), "mon_zombie").unwrap();
        assert!(enemy.step_warning(East).is_none(), "an attack");
    }
}
