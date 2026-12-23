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
    death::KillCredit, gates, items::has_flag, ranged::BlastQueue,
};
use crate::{
    BodyPart, CombatCondition, DamageType, DamageUnit, Direction, HitResult, Outcome, Point, Side, Technique, World,
    MOVES_PER_TURN,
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
        let (dx, dy) = if (dx, dy) == (0, 0) {
            (1, 0)
        } else {
            (dx, dy)
        };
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
    pub(super) fn step(&mut self, from: Point) -> Option<Point> {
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
            credit: KillCredit::Survivor,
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
        rolls: &mut Random,
        blasts: &mut BlastQueue,
    ) -> Outcome {
        let before = self.clone();
        let ThrowingBlow {
            technique: t,
            now,
            primary,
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
        let away = (
            i32::from(at.x) - i32::from(self.player.x),
            i32::from(at.y) - i32::from(self.player.y),
        );
        let throw = Throw::technique(t, away, aim, now, rolls);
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
        if primary && t.push.follow && moved && self.may_follow(flung.origin) {
            self.arrive(flung.origin);
            self.refresh_senses();
        }
        let Some(i) = self.monster_index(slot) else {
            // The throw killed it: the blow lands on nothing.
            report.damage.clear();
            self.last_target = Some(kind);
            return Outcome::Killed;
        };
        let outcome = self.damage_monster(i, report, blasts);
        if outcome == Outcome::Blocked {
            *self = before;
        }
        outcome
    }

    /// Whether the survivor steps after a thrown target, BN
    /// game::get_dangerous_tile and the tests of perform_technique.
    fn may_follow(&self, p: Point) -> bool {
        // A field of the kind that the survivor already stands in is no news.
        let field = self.harmful_field(p)
            && (!self.harmful_field(self.player)
                || self
                    .fields_at(p)
                    .any(|(kind, _)| self.field_at(self.player, kind) == 0));
        self.hp > 0
            && !self.is_riding()
            && self.boarded_vehicle().is_none()
            && self.free_square(p)
            && !self.deep(p)
            && !field
            && !self.dangerous_trap(p)
            && !self.hurts_to_step(p)
    }

    /// ROUGH ground against thin footwear, or SHARP ground against a body
    /// that is not proof against a cut of 10.
    fn hurts_to_step(&self, p: Point) -> bool {
        let flag = |at, name| self.map.at(at).is_some_and(|c| has_flag(c, name));
        let new = |name| flag(p, name) && !flag(self.player, name);
        if new("ROUGH")
            && [Side::Left, Side::Right].into_iter().any(|side| {
                self.worn_resistance(DamageType::Bash, |a, _| a.covers_foot(side)) < 5
            })
        {
            return true;
        }
        let dexterity = self.survivor.map_or(8, |s| s.dexterity);
        new("SHARP")
            && dexterity < 78
            && (BodyPart::MAIN.into_iter().chain([BodyPart::Eyes]).any(|part| {
                self.worn_resistance(DamageType::Cut, |a, worn| a.covers_on(part, worn)) < 10
            }) || [Side::Left, Side::Right].into_iter().any(|side| {
                self.worn_resistance(DamageType::Cut, |a, _| a.covers_foot(side)) < 10
            }))
    }

    /// The armor of the worn layers that `covers` picks, plus the mutations.
    fn worn_resistance(
        &self,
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
        worn + u32::from(self.mutation_armor(kind))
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
            site.bash.as_ref().map(|b| 2 * u32::from(b.max))
        });
        speed.min(strength.unwrap_or(0))
    }

    /// Break what a flight hit. An error means that the debris found no room.
    fn break_obstacle(&mut self, p: Point, strength: u16, now: u64) -> Result<()> {
        if self.vehicle_obstacle(p) {
            self.gate_impact(p, strength);
            return Ok(());
        }
        let bashable = self
            .map
            .at(p)
            .is_some_and(|t| t.furniture.unwrap_or(t.terrain).site.bash.is_some());
        if self.settlement_enabled() && bashable {
            self.bash_with_force(p, strength)?;
            self.noise(p, 95, now);
        }
        Ok(())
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
                let bashable = self
                    .map
                    .at(landing)
                    .is_some_and(|t| t.furniture.unwrap_or(t.terrain).site.bash.is_some());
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
        let units = [(DamageType::Bash, bash), (DamageType::Cut, hit.cut)]
            .map(|(kind, amount)| DamageUnit {
                kind,
                amount,
                penetration: 0,
            });
        let units = &units[..if hit.cut > 0 { 2 } else { 1 }];
        let report = AttackReport::landed(throw.by.clone(), Combatant::Resident(id));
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

    /// The saved record of a monster that the survivor threw. The steps of
    /// its path are checked with those of every other trajectory.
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
                && matches!(attack.defender, Combatant::Monster(_))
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
