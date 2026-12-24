//! Trace a shot through the local map. The preview never draws random numbers
//! or discloses the location of a monster hidden behind cover.

use super::{angle, Dispersion, RangedReport, MAX_RECOIL};
use crate::{
    random::Random,
    world::combat::{
        grade, intact, stray_miss, wound, Build, Grade, Impact, Marksman, Target, WoundRules,
    },
    AttackReport, AttackSource, Combatant, DamageUnit, HitResult, MonsterAttitude, Outcome, Point,
    ShotStats, Side, World,
};

impl Dispersion {
    /// BN combines a bounded normal weapon roll and independent uniform
    /// contributions from skill, dexterity, encumbrance and current recoil.
    fn roll(self, rolls: &mut Random) -> f64 {
        let linear: f64 = self
            .linear
            .into_iter()
            .filter(|&n| n > 0.0)
            .map(|n| n * rolls.uniform())
            .sum();
        let normal = normal_dispersion(self.weapon, rolls);
        let signed = if rolls.below(2) == 0 { 1.0 } else { -1.0 };
        ((normal + linear) * self.multiplier / 60.0).to_radians() * signed
    }
}

/// Apply the same angular error model to an unencumbered shooter. Each
/// subsequent round in the burst adds recoil before the next roll.
pub(in crate::world) fn gun_deviation(
    gun: &crate::catalog::Firearm,
    shot: &ShotStats,
    ordinal: u16,
    weather: f64,
    rng: &mut Random,
) -> f64 {
    let weapon = f64::from(shot.dispersion);
    let untrained = 1.0 - f64::from(gun.skill.min(20)) / 20.0;
    let sight = (8.0 - f64::from(gun.perception)) * 2.0;
    let recoil = f64::from(shot.recoil) * f64::from(ordinal) * untrained;
    Dispersion {
        weapon,
        linear: [
            f64::from(20_u8.saturating_sub(gun.dexterity) / 2),
            0.0,
            ((30.0 + 5.0 * weapon) * untrained + sight).max(0.0) + weather,
            0.0,
            recoil,
        ],
        multiplier: 2.0,
    }
    .roll(rng)
}

pub(in crate::world) fn normal_dispersion(max: f64, rolls: &mut Random) -> f64 {
    (max / 2.0 + rolls.normal_offset(max / 4.0)).clamp(0.0, max)
}

/// Where a projectile starts. A turret also names its own vehicle, whose
/// parts it never hits (BN `effect_on_roof` and ballistics.cpp).
#[derive(Clone, Copy)]
pub(super) struct Muzzle {
    pub from: Point,
    pub own: Option<u32>,
}

/// Who sends the shells of one trigger pull, and how they are graded.
pub(super) struct Volley {
    pub muzzle: Muzzle,
    pub by: Option<Marksman>,
    pub load: Load,
}

struct Flight {
    path: Vec<Point>,
    impact: Point,
    landing: Point,
    /// A projectile can pass several dodging creatures before the first hit.
    contacts: Vec<Contact>,
}

struct Contact {
    actor: Target,
    result: HitResult,
    size: i32,
    error: i32,
    /// The miss distance of a resident before rounding, in parts of the size:
    /// location and severity have borders that thousandths would move.
    total: f64,
    /// Only a hit under the graded rules has one.
    grade: Option<Grade>,
}

/// A resident is a medium creature, half a square.
fn resident_contact(id: u32, result: HitResult, miss: f64, grade: Option<Grade>) -> Contact {
    let error = (500.0 * miss) as i32;
    Contact {
        actor: Target::Resident(id),
        result,
        size: 500,
        // Restore checks the limit of a critical hit; rounding must not break it.
        error: if grade.is_some_and(|g| g.critical) {
            error.min(99)
        } else {
            error
        },
        total: miss,
        grade,
    }
}

/// One projectile: the square it was aimed at, the square it flies to (both
/// can lie outside the map for a pellet) and its miss distance in squares.
struct Line {
    aim: (i32, i32),
    end: (i32, i32),
    error: f64,
}

/// What the gun, the round or the thrown item does to the grading.
#[derive(Clone, Copy, Default)]
pub(super) struct Load {
    /// NOGIB ammunition: the hit never deals more than 1.25 times the health.
    intact: bool,
    no_damage: bool,
    /// HARDTOSHOOT does not make a target smaller for a wide projectile.
    wide: bool,
}

/// What the hits of one shot were.
#[derive(Clone, Copy, Default)]
pub(super) struct Strikes {
    hit: bool,
    /// At least one hit was better than a graze.
    solid: bool,
}

impl Strikes {
    fn count(&mut self, contact: &Contact) {
        if contact.result == HitResult::Hit {
            self.hit = true;
            self.solid |= !contact.grade.is_some_and(|g| g.graze);
        }
    }
}

/// The factor for the damage after armor. A graze loses damage before armor
/// instead, so it changes `units`.
fn graded_scale(
    grade: Grade,
    load: Load,
    animal: bool,
    max_hp: u16,
    units: &mut [DamageUnit],
    stats: Option<&ShotStats>,
) -> f64 {
    // The limit uses the damage before rounding.
    let total = stats.map_or_else(
        || units.iter().map(|u| f64::from(u.amount)).sum(),
        ShotStats::total_damage,
    ) * grade.severity;
    let whole = (load.intact || grade.critical && animal)
        .then(|| intact(total, max_hp))
        .flatten()
        .unwrap_or(1.0);
    if !grade.graze {
        return grade.severity * whole;
    }
    for unit in units {
        unit.amount = (f64::from(unit.amount) * grade.severity).round() as u16;
    }
    whole
}

/// The target size table. BN makes a HARDTOSHOOT target one size smaller.
fn size_class(size_penalty: i16, harder: bool) -> f64 {
    let rank: usize = match size_penalty {
        30 => 1,
        15 => 2,
        0 => 3,
        -10 => 4,
        _ => 5,
    };
    [0.05, 0.1, 0.25, 0.5, 0.75, 1.0][rank - usize::from(harder)]
}

/// Creature::deal_projectile_attack adds a partial dodge to the normalized
/// miss distance. Fast projectiles ignore adjustments below one percent.
pub(in crate::world) fn partial_dodge(dodge: f32, speed: u16, rolls: &mut Random) -> f64 {
    dodge_share(f64::from(dodge) * 5.0, speed, rolls)
}

/// BN multiplies the dodge of a person by five as a float and cuts the result
/// to a whole number (melee.cpp dodge_roll, creature.cpp avoid_roll).
pub(in crate::world) fn person_avoid(dodge: f32) -> f64 {
    f64::from((dodge * 5.0).trunc())
}

/// The same for an avoid roll that is already known. BN cuts the roll of a
/// person to a whole number before this division.
pub(in crate::world) fn dodge_share(avoid: f64, speed: u16, rolls: &mut Random) -> f64 {
    if avoid == 0. {
        return 0.0;
    }
    let difficulty: u64 = (0..10)
        .map(|_| 1 + rolls.below(u64::from(speed.max(1))))
        .sum();
    let adjustment = avoid / difficulty as f64;
    if adjustment < 0.01 {
        0.0
    } else {
        adjustment.min(1.0)
    }
}

impl World<'_> {
    pub(in crate::world) fn obstacle(&self, p: Point) -> bool {
        self.vehicle_opaque(p) || self.map.at(p).and_then(|c| c.move_cost()).is_none()
    }

    /// The muzzle of the survivor's own gun.
    pub(super) fn hand_muzzle(&self) -> Muzzle {
        Muzzle {
            from: self.player,
            own: None,
        }
    }

    fn own_square(&self, muzzle: Muzzle, p: Point) -> bool {
        muzzle
            .own
            .is_some_and(|id| self.vehicle_at(p).is_some_and(|v| v.id == id))
    }

    /// Whether the step from `before` to `p` ends a projectile.
    fn stops(&self, muzzle: Muzzle, before: Point, p: Point) -> bool {
        if self.own_square(muzzle, p) {
            return false;
        }
        self.obstacle(p)
            || self
                .vehicle_corner(before, p)
                .is_some_and(|walls| !self.own_square(muzzle, walls[0]))
    }

    /// Include the first solid obstacle. A transparent window can stop a shot,
    /// and an opaque, walkable square does not necessarily stop one.
    pub fn projectile_path(&self, target: Point) -> Vec<Point> {
        self.muzzle_path(self.hand_muzzle(), target)
    }

    pub(super) fn muzzle_path(&self, muzzle: Muzzle, target: Point) -> Vec<Point> {
        if target == muzzle.from || self.map.at(target).is_none() {
            return Vec::new();
        }
        let mut path = Vec::new();
        let mut before = muzzle.from;
        for p in muzzle.from.line_to(target) {
            path.push(p);
            if self.stops(muzzle, before, p) {
                break;
            }
            before = p;
        }
        path
    }

    pub(in crate::world) fn blocked_at(&self, target: Point) -> Option<Point> {
        self.muzzle_blocked_at(self.hand_muzzle(), target)
    }

    pub(super) fn muzzle_blocked_at(&self, muzzle: Muzzle, target: Point) -> Option<Point> {
        let mut before = muzzle.from;
        muzzle.from.line_to(target).find(|&p| {
            let from = std::mem::replace(&mut before, p);
            self.stops(muzzle, from, p)
        })
    }

    pub(in crate::world) fn target_size(&self, index: usize, wide: bool) -> f64 {
        let Some(def) = self.monster_definition(self.zombies[index].kind) else {
            return 0.5;
        };
        size_class(
            def.combat.size_penalty,
            !wide && def.flags.contains("HARDTOSHOOT"),
        )
    }

    /// `target_size` with the flags of the individual monster as well.
    fn graded_size(&self, index: usize, wide: bool) -> f64 {
        let actor = &self.zombies[index];
        let Some(def) = self.monster_definition(actor.kind) else {
            return 0.5;
        };
        size_class(
            def.combat.size_penalty,
            !wide && actor.has_monster_flag("HARDTOSHOOT"),
        )
    }

    /// BN projectile_attack passes over a friend next to the shooter and over
    /// a digging monster that is not next to the shooter.
    fn passes_over(&self, from: Point, index: usize, point: Point) -> bool {
        let actor = &self.zombies[index];
        let distance = self.distance_to(from, point);
        if distance <= 1 {
            actor.attitude(self.player) == MonsterAttitude::Friend
        } else {
            actor.has_monster_flag("DIGS")
        }
    }

    /// Creature::dodge_roll gives whole fifths of a point. A monster that is
    /// down cannot dodge, a tied one half as well.
    fn shot_dodge(&self, index: usize) -> f32 {
        let actor = &self.zombies[index];
        if actor.down_until() > self.elapsed_moves {
            return 0.0;
        }
        let dodge = self
            .monster_definition(actor.kind)
            .map_or(0., |def| {
                self.monster_dodge(actor, def.combat.dodge, self.elapsed_moves)
            })
            .max(0.);
        // `monster_dodge` already halves for a rope or a web that binds.
        let dodge = if actor.leash_state().tied && actor.bound().is_none() {
            dodge / 2.0
        } else {
            dodge
        };
        (dodge * 5.0).trunc() / 5.0
    }

    fn on_map(&self, (x, y): (i32, i32)) -> Option<Point> {
        let p = Point {
            x: u16::try_from(x).ok()?,
            y: u16::try_from(y).ok()?,
        };
        self.map.at(p).map(|_| p)
    }

    /// The squares toward `end`, up to an obstacle or the edge of the map.
    fn flight_squares(&self, muzzle: Muzzle, end: (i32, i32)) -> Vec<Point> {
        if let Some(end) = self.on_map(end) {
            return self.muzzle_path(muzzle, end);
        }
        // Point cannot be negative. The line does not change when both ends
        // move, and every end lies within weapon range of the shooter.
        const SHIFT: i32 = 4096;
        let shift = |v: i32| (v + SHIFT) as u16;
        let from = Point {
            x: shift(i32::from(muzzle.from.x)),
            y: shift(i32::from(muzzle.from.y)),
        };
        let to = Point {
            x: shift(end.0),
            y: shift(end.1),
        };
        let mut path = Vec::new();
        let mut before = muzzle.from;
        for q in from.line_to(to) {
            let Some(p) = self.on_map((i32::from(q.x) - SHIFT, i32::from(q.y) - SHIFT)) else {
                break;
            };
            path.push(p);
            if self.stops(muzzle, before, p) {
                break;
            }
            before = p;
        }
        path
    }

    fn aim_line(&self, from: Point, target: Point, delta: f64) -> Line {
        let distance = f64::from(self.distance_to(from, target));
        let error = (2.0 * (1.0 - delta.cos())).sqrt() * distance;
        let end = if error < 1.0 {
            target
        } else {
            // ballistics.cpp caps a wild miss at thirty degrees.
            let heading = angle(from, target)
                + delta.clamp(-std::f64::consts::FRAC_PI_6, std::f64::consts::FRAC_PI_6);
            let length =
                f64::from(from.x.abs_diff(target.x)).hypot(f64::from(from.y.abs_diff(target.y)));
            let x = (f64::from(from.x) + length * heading.cos()).round() as u16;
            let y = (f64::from(from.y) + length * heading.sin()).round() as u16;
            Point {
                x: x.min(self.map.width() - 1),
                y: y.min(self.map.height() - 1),
            }
        };
        Line {
            aim: (i32::from(target.x), i32::from(target.y)),
            end: (i32::from(end.x), i32::from(end.y)),
            error,
        }
    }

    /// ranged::get_pellet_target: each pellet gets a square of its own around
    /// the square of the shell, and whoever stands there is its target.
    fn pellet_line(&self, from: Point, shell: &Line, half_angle: u16, rolls: &mut Random) -> Line {
        let square = if half_angle == 0 {
            shell.end
        } else {
            let (turn, x, y) = (rolls.uniform(), rolls.uniform(), rolls.uniform());
            let from = (i32::from(from.x), i32::from(from.y));
            let (dx, dy) = (shell.end.0 - from.0, shell.end.1 - from.1);
            let heading = f64::from(dy).atan2(f64::from(dx))
                + (2.0 * turn - 1.0) * f64::from(half_angle).to_radians();
            let distance = f64::from(dx).hypot(f64::from(dy)).max(1.0);
            // BN roll_remainder: away from zero as often as the fraction.
            let round = |v: f64, u: f64| {
                v.trunc() as i32
                    + if u < v.fract().abs() {
                        v.signum() as i32
                    } else {
                        0
                    }
            };
            let square = (
                from.0 + round(distance * heading.cos(), x),
                from.1 + round(distance * heading.sin(), y),
            );
            if square == from {
                (from.0 + dx.signum(), from.1 + dy.signum())
            } else {
                square
            }
        };
        Line {
            aim: square,
            end: square,
            error: 0.0,
        }
    }

    /// Trace one projectile. `by` selects the graded rules; without it the
    /// flight and its draws are those of earlier campaigns.
    #[allow(clippy::too_many_arguments)]
    fn flight(
        &self,
        muzzle: Muzzle,
        target: Point,
        line: &Line,
        wide: bool,
        speed: u16,
        by: Option<&Marksman>,
        rolls: &mut Random,
    ) -> Flight {
        let from = muzzle.from;
        let aim_square = self.on_map(line.aim);
        // Without the graded rules `line` has the miss distance of the whole
        // shell, but BN aims each pellet at a square of its own.
        let (own_square, own_error) = if by.is_none() && wide {
            (self.on_map(line.end), 0.0)
        } else {
            (aim_square, line.error)
        };
        // ballistics.cpp: how far the shot misses what stands where it was
        // aimed. It decides how easily others on the way are hit.
        let aim = own_square.map_or_else(
            || (own_error / 0.1).min(1.0),
            |p| {
                self.aim_miss(p, own_error, |i| match by {
                    Some(_) => self.graded_size(i, wide),
                    None => self.target_size(i, wide),
                })
            },
        );
        let mut flight = Flight {
            path: Vec::new(),
            impact: from,
            landing: from,
            contacts: Vec::new(),
        };
        for point in self.flight_squares(muzzle, line.end) {
            flight.path.push(point);
            flight.impact = point;
            if self.stops(muzzle, flight.landing, point) {
                return flight;
            }
            flight.landing = point;
            // The roof and walls of the turret's own vehicle shield whoever
            // is inside it (BN skips those squares with all that stands there).
            if self.own_square(muzzle, point) && self.inside_at(point) {
                continue;
            }
            if let Some(id) = self.resident_in_line(from, point, target) {
                // The miss distance in parts of the size of a person.
                let own = Some(point) == own_square;
                let mut miss = if own {
                    own_error / 0.5
                } else {
                    stray_miss(aim, 0.5, rolls.uniform())
                };
                if miss >= 1.0 {
                    if own {
                        flight
                            .contacts
                            .push(resident_contact(id, HitResult::Miss, miss, None));
                    }
                    continue;
                }
                miss += dodge_share(person_avoid(self.resident_dodge(id)), speed, rolls);
                if miss >= 1.0 {
                    flight
                        .contacts
                        .push(resident_contact(id, HitResult::Dodge, miss, None));
                    continue;
                }
                let grade = by.map(|by| grade(miss, by, &Build::person(), rolls));
                flight
                    .contacts
                    .push(resident_contact(id, HitResult::Hit, miss, grade));
                return flight;
            }
            let Some(index) = self.zombies.iter().position(|m| m.position == point) else {
                continue;
            };
            let actor = Target::Monster(self.zombies[index].spawn_index);
            let contact = match by {
                Some(by) => {
                    if self.passes_over(from, index, point) {
                        continue;
                    }
                    let size = self.graded_size(index, wide);
                    let size_thousandths = (1000.0 * size) as i32;
                    let missed = if Some(point) == own_square {
                        if own_error >= size {
                            flight.contacts.push(Contact {
                                actor,
                                result: HitResult::Miss,
                                size: size_thousandths,
                                error: (1000.0 * own_error) as i32,
                                total: own_error,
                                grade: None,
                            });
                            continue;
                        }
                        own_error / size
                    } else {
                        // Never a critical hit, and often no hit at all.
                        let missed = stray_miss(aim, size, rolls.uniform());
                        if missed >= 1.0 {
                            continue;
                        }
                        missed
                    };
                    let goodhit = missed + partial_dodge(self.shot_dodge(index), speed, rolls);
                    let mut contact = Contact {
                        actor,
                        result: HitResult::Dodge,
                        size: size_thousandths,
                        error: (1000.0 * goodhit * size) as i32,
                        total: goodhit,
                        grade: None,
                    };
                    if goodhit < 1.0 {
                        let actor = &self.zombies[index];
                        let build = Build::from_flags(|f| actor.has_monster_flag(f));
                        let grade = grade(goodhit, by, &build, rolls);
                        if grade.critical {
                            // Restore checks this limit; rounding must not break it.
                            contact.error = contact.error.min((size_thousandths - 1) / 5);
                        }
                        contact.result = HitResult::Hit;
                        contact.grade = Some(grade);
                    }
                    contact
                }
                None => {
                    let size = self.target_size(index, wide);
                    let mut offset = if point == target { line.error } else { 0.0 };
                    let mut result = HitResult::Miss;
                    if offset < size {
                        let m = &self.zombies[index];
                        let dodge = self.monster_definition(m.kind).map_or(0., |def| {
                            self.monster_dodge(m, def.combat.dodge, self.elapsed_moves)
                                .max(0.)
                        });
                        offset += size * partial_dodge(dodge, speed, rolls);
                        result = if offset >= size {
                            HitResult::Dodge
                        } else {
                            HitResult::Hit
                        };
                    }
                    Contact {
                        actor,
                        result,
                        size: (1000.0 * size) as i32,
                        error: (1000.0 * offset) as i32,
                        total: offset,
                        grade: None,
                    }
                }
            };
            let hit = contact.result == HitResult::Hit;
            flight.contacts.push(contact);
            if hit {
                return flight;
            }
        }
        if !flight.path.contains(&target)
            && self.sees(from, target)
            && self.muzzle_blocked_at(muzzle, target).is_none()
        {
            // A pellet that went elsewhere misses by the distance
            // between its square and the one the player aimed at.
            let error = if aim_square == Some(target) {
                line.error
            } else {
                let dx = line.aim.0 - i32::from(target.x);
                let dy = line.aim.1 - i32::from(target.y);
                f64::from(dx).hypot(f64::from(dy)).max(1.0)
            };
            if let Some(index) = self.zombies.iter().position(|m| m.position == target) {
                if by.is_some() && self.passes_over(from, index, target) {
                    return flight;
                }
                let size = if by.is_some() {
                    self.graded_size(index, wide)
                } else {
                    self.target_size(index, wide)
                };
                flight.contacts.push(Contact {
                    actor: Target::Monster(self.zombies[index].spawn_index),
                    result: HitResult::Miss,
                    size: (1000.0 * size) as i32,
                    error: (1000.0 * error) as i32,
                    total: error,
                    grade: None,
                });
            } else if let Some(id) = self.resident_in_line(from, target, target) {
                flight
                    .contacts
                    .push(resident_contact(id, HitResult::Miss, error / 0.5, None));
            }
        }
        flight
    }

    /// The gun and the round of a shot under the graded rules.
    fn gun_load(&self, ammo: crate::Item) -> Load {
        let weapon = self.firing_weapon_id();
        let gun = weapon
            .and_then(|id| self.firing_gun(id))
            .map(|g| g.reliability.effects.grading());
        // A mech gun has no round.
        self.load_of(gun, ammo, weapon == Some(0))
    }

    pub(super) fn load_of(
        &self,
        gun: Option<(bool, bool, bool)>,
        ammo: crate::Item,
        mech: bool,
    ) -> Load {
        let round = self
            .map
            .catalog()
            .turret_ammo(ammo)
            .filter(|_| !mech)
            .map(|a| a.effects.grading());
        let mut load = Load::default();
        for (nogib, no_damage, wide) in gun.into_iter().chain(round) {
            load.intact |= nogib;
            load.no_damage |= no_damage;
            load.wide |= wide;
        }
        load.wide |= !mech && self.item_definition(ammo).is_some_and(|d| d.liquid);
        load
    }

    /// NO_RANGED_CRIT is a trait of BN that stops the aimed bonus of guns.
    pub(super) fn has_no_ranged_crit(&self) -> bool {
        const TRAIT: &str = "NO_RANGED_CRIT";
        match self.mutations {
            Some(_) => self.has_mutation(TRAIT),
            None => self.training().is_some_and(|t| t.has_trait(TRAIT)),
        }
    }

    /// The survivor's grading for a shot or throw at the present moment.
    pub(super) fn marksman(&self, skill: u8, rested: bool, gun: bool) -> Marksman {
        let dexterity = self.spell_survivor().map_or(8, |s| s.dexterity);
        Marksman::survivor(
            u16::from(dexterity) + u16::from(self.perception()),
            skill,
            rested,
            !(gun && self.has_no_ranged_crit()),
        )
    }

    fn projectile_hit(
        &mut self,
        contact: &Contact,
        damage: &[DamageUnit],
        stats: Option<&ShotStats>,
        load: Load,
    ) {
        let slot = match contact.actor {
            Target::Monster(slot) => slot,
            Target::Resident(id) => {
                return self.resident_projectile_hit(id, contact, damage, stats, load)
            }
            Target::Player | Target::Vehicle { .. } => return,
        };
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let actor = &self.zombies[index];
        let mut report = AttackReport {
            technique: None,
            trajectory: None,
            aimed_mount: None,
            weapon_attack: None,
            spell: None,
            block: None,
            source: AttackSource::Projectile,
            attacker: Combatant::Player,
            unseen_attacker: false,
            defender: Combatant::Monster(actor.kind.id().to_owned()),
            result: contact.result,
            part: None,
            retaliation: false,
            attack_roll: contact.size,
            dodge_roll: contact.error,
            damage: Vec::new(),
        };
        let mut blasts = Default::default();
        if contact.grade.is_some_and(|g| g.critical) {
            report.result = HitResult::Critical;
        }
        if contact.result == HitResult::Hit {
            let mut units = damage.to_vec();
            let mut scale = 1.0;
            if let Some(grade) = contact.grade {
                let animal = self.zombies[index].has_monster_flag("ANIMAL");
                let hp = self.zombies[index].max_hp();
                scale = graded_scale(grade, load, animal, hp, &mut units, stats);
            }
            if load.no_damage {
                units.clear();
            }
            self.monster_hit_units(
                index,
                &mut report,
                Impact {
                    units: &units,
                    scale,
                    shot: stats,
                },
            );
            let hit = self.land_blow(index, crate::world::mood::Culprit::Character, |world| {
                world.damage_monster(index, &mut report, &mut blasts)
            });
            if hit == Outcome::Blocked {
                for row in &mut report.damage {
                    row.dealt = 0;
                }
            }
        }
        self.combat_state().record(report);
        blasts.resolve(self);
    }

    /// A shot or throw of the survivor strikes a resident like a monster
    /// strikes anybody: by location and severity, then armor.
    fn resident_projectile_hit(
        &mut self,
        id: u32,
        contact: &Contact,
        damage: &[DamageUnit],
        stats: Option<&ShotStats>,
        load: Load,
    ) {
        let mut report = AttackReport {
            technique: None,
            trajectory: None,
            aimed_mount: None,
            weapon_attack: None,
            spell: None,
            block: None,
            source: AttackSource::Projectile,
            attacker: Combatant::Player,
            unseen_attacker: false,
            defender: Combatant::Resident(id),
            result: contact.result,
            part: None,
            retaliation: false,
            attack_roll: contact.size,
            dodge_roll: contact.error,
            damage: Vec::new(),
        };
        if contact.result != HitResult::Hit {
            self.record_blow(report);
            return;
        }
        let mut units = damage.to_vec();
        let (part, scale, critical) = if let Some(grade) = contact.grade {
            let hp = self.npc(id).expect("struck resident").part_max(grade.part);
            let scale = graded_scale(grade, load, false, hp, &mut units, stats);
            (grade.part, scale, grade.critical)
        } else {
            let mut rolls = self.combat_state().rolls;
            let rules = WoundRules {
                flat: false,
                critical: true,
                no_crits: false,
                cap_all_limbs: true,
            };
            let wound = wound(contact.total, rules, &mut units, &mut rolls);
            self.combat_state().rolls = rolls;
            (wound.part, wound.scale, wound.critical)
        };
        if load.no_damage {
            units.clear();
        }
        report.part = Some(part);
        if critical {
            report.result = HitResult::Critical;
        }
        self.hit_resident(
            id,
            report,
            Impact {
                units: &units,
                scale,
                shot: stats,
            },
        );
        if self.npc(id).is_some_and(|n| !n.alive()) {
            self.notify_npc_killed();
        }
    }

    /// The resident on `target` whom the survivor sees and aims at. A
    /// passenger must be able to leave the car once angry.
    pub(super) fn aimed_resident(&self, target: Point) -> Result<Option<u32>, Outcome> {
        if !self.in_wave(crate::gates::COMBAT_LINE_OF_FIRE) || !self.can_see(target) {
            return Ok(None);
        }
        let Some(id) = self.npc_at(target).map(|n| n.id) else {
            return Ok(None);
        };
        let aboard = self
            .boarded_vehicle()
            .zip(self.npc(id))
            .is_some_and(|(v, n)| v.occupies(n.position));
        if aboard {
            let mut trial = self.clone();
            trial.anger(id);
            if trial.release_hostile_riders().is_err() {
                return Err(Outcome::Blocked);
            }
        }
        Ok(Some(id))
    }

    /// BN makes the target of a confirmed shot angry, hit or not.
    pub(super) fn anger_aimed(&mut self, aimed: Option<u32>) {
        if let Some(id) = aimed {
            self.anger(id);
        }
    }

    /// An angry passenger leaves the seat after the last round.
    pub(in crate::world) fn set_down_angry(&mut self, aimed: Option<u32>) {
        let Some(id) = aimed else {
            return;
        };
        self.release_dead_riders();
        // A clone proved before the shot that an exit is free, but the shot
        // itself can fill it. The passenger is then already off the seat
        // list, and a save refuses them in the car: take the nearest square.
        if self.release_hostile_riders().is_err() {
            let Some(seat) = self.npc(id).map(|n| n.position) else {
                return;
            };
            let free = (0..self.map.height())
                .flat_map(|y| (0..self.map.width()).map(move |x| Point { x, y }))
                .filter(|&p| {
                    p != self.player
                        && self.map.standing_cost(p).is_some()
                        && self.npc_at(p).is_none()
                        && self.vehicle_at(p).is_none()
                        && !self.zombies.iter().any(|m| m.position == p)
                })
                .min_by_key(|&p| (self.distance_to(seat, p), p.y, p.x));
            if let Some(free) = free {
                self.npc_mut(id).position = free;
                self.enter_resident_web(id);
            }
        }
    }

    pub(super) fn fire(&mut self, target: Point) -> Result<(Outcome, u32), Outcome> {
        let mut shot = self.shot(target)?;
        let aimed = self.aimed_resident(target)?;
        let mut event = crate::GunEvent {
            weapon: self.firing_weapon_id().expect("previewed gun"),
            ..Default::default()
        };
        let mut hits = 0;
        let mut strikes = Strikes::default();
        // A burst keeps its original square. Each round traces the changed
        // map again, so killing a bystander can open a path to the target.
        for _ in 0..shot.preview.shots {
            if self.hp == 0 || self.firing_weapon_id() != Some(event.weapon) {
                break;
            }
            if event.weapon == 0 {
                let (cost, _) = self.mech_gun().expect("integrated gun");
                if self.mech_charge().unwrap_or(0) < cost {
                    break;
                }
                self.spend_mech_power(cost);
                let state = self.ranged_state();
                state.aim = Some(target);
                let previous = if event.fired == 0 {
                    shot.start_recoil
                } else {
                    state.recoil
                };
                state.recoil = ((previous + f64::from(shot.stats.recoil)) / 2.0).min(MAX_RECOIL);
                if event.fired == 0 {
                    self.anger_aimed(aimed);
                }
                let volley = self.hand_volley(&shot);
                let first = event.fired == 0;
                hits += u16::from(self.fire_shell(&volley, target, &shot, first, &mut strikes));
                event.fired += 1;
                continue;
            }
            let wear = event.damage;
            let previous = event.attachment;
            if !self.check_gun(shot.ammo, &mut event) {
                break;
            }
            if event.damage > wear
                || (event.attachment != previous && event.attachment.is_some_and(|p| p.destroyed))
            {
                shot.stats = self.loaded_shot(event.weapon).expect("loaded gun");
            }
            let Some(ammo) = self.consume_round() else {
                break;
            };
            debug_assert_eq!(ammo, shot.ammo);
            if event.fired == 0 {
                self.survivor.as_mut().expect("ranged survivor").stamina -= shot.draw_stamina;
                let state = self.ranged_state();
                state.aim = Some(target);
                state.recoil = if shot.reload_and_shoot {
                    MAX_RECOIL
                } else {
                    (shot.start_recoil + f64::from(shot.stats.recoil)).min(MAX_RECOIL)
                };
            }
            if self.piloting_mech() {
                self.ranged_state().recoil /= 2.0;
            }
            if event.fired == 0 {
                self.anger_aimed(aimed);
            }
            let volley = self.hand_volley(&shot);
            let first = event.fired == 0;
            hits += u16::from(self.fire_shell(&volley, target, &shot, first, &mut strikes));
            event.fired += 1;
        }
        if event.failure.is_some() || event.cycled || event.damage > 0 || event.attachment.is_some()
        {
            self.ranged_state().gun_event = Some(event);
        }
        if event.fired == 0 {
            if event.failure.is_none() {
                return Err(Outcome::NoAmmo);
            }
            // BN accepts the target before the misfire.
            self.anger_aimed(aimed);
            self.set_down_angry(aimed);
            // BN still applies the attack time and post-trigger recoil.
            let state = self.ranged_state();
            state.aim = Some(target);
            state.recoil = if shot.reload_and_shoot {
                MAX_RECOIL
            } else {
                (shot.start_recoil + f64::from(shot.stats.recoil)).min(MAX_RECOIL)
            };
            return Ok((Outcome::Misfire, shot.preview.move_cost));
        }
        // BN queries gun_recoil after consuming the last round. An empty
        // chamber contributes zero. A blast that broke aim takes precedence.
        if self.burst_fire_enabled()
            && !self.piloting_mech()
            && !shot.reload_and_shoot
            && self.aim_target() == Some(target)
            && self.wielded_ranged().is_some_and(|g| g.rounds == 0)
        {
            self.ranged_state().recoil = shot.start_recoil;
        }
        if let Some(mut burst) = shot.burst.take() {
            burst.fired = event.fired;
            burst.hits = hits;
            self.ranged_state()
                .report
                .as_mut()
                .expect("fired projectile")
                .burst = Some(burst);
        }
        self.mark_grazed(strikes);
        self.set_down_angry(aimed);
        Ok((Outcome::Fired, shot.preview.move_cost))
    }

    /// A set `grazed` tells the client and the restore check that every hit
    /// of the action was a graze.
    pub(super) fn mark_grazed(&mut self, strikes: Strikes) {
        if let Some(report) = self.ranged_state().report.as_mut() {
            report.grazed = strikes.hit && !strikes.solid;
        }
    }

    /// The volley of the survivor's own gun at this moment.
    fn hand_volley(&self, shot: &super::Shot) -> Volley {
        let graded = self.grades_shots();
        // The draw of a bow is already paid.
        let by = graded.then(|| {
            let rested = self
                .survivor
                .is_some_and(|s| s.stamina >= self.stamina_max());
            self.marksman(shot.skill, rested, true)
        });
        Volley {
            muzzle: self.hand_muzzle(),
            by,
            load: if graded {
                self.gun_load(shot.ammo)
            } else {
                Load::default()
            },
        }
    }

    pub(super) fn fire_shell(
        &mut self,
        volley: &Volley,
        target: Point,
        shot: &super::Shot,
        first: bool,
        strikes: &mut Strikes,
    ) -> bool {
        let mut hit = false;
        let catalog = self.map.catalog();
        let Volley { muzzle, by, load } = *volley;
        let graded = by.is_some();
        let deviation = shot.dispersion.roll(&mut self.ranged_state().rolls);
        let pellets = shot.stats.pellets.max(1);
        let shell = (graded && pellets > 1).then(|| self.aim_line(muzzle.from, target, deviation));
        for pellet in 0..pellets {
            let spread = if pellets > 1 && !graded {
                (2.0 * self.ranged_state().rolls.uniform() - 1.0)
                    * f64::from(shot.stats.half_angle).to_radians()
            } else {
                0.0
            };
            let mut rolls = self.ranged_state().rolls;
            let line = match &shell {
                Some(shell) => {
                    self.pellet_line(muzzle.from, shell, shot.stats.half_angle, &mut rolls)
                }
                None => self.aim_line(muzzle.from, target, deviation + spread),
            };
            let flight = self.flight(
                muzzle,
                target,
                &line,
                if graded { load.wide } else { pellets > 1 },
                shot.stats.speed,
                by.as_ref(),
                &mut rolls,
            );
            self.ranged_state().rolls = rolls;
            for contact in &flight.contacts {
                hit |= contact.result == HitResult::Hit;
                strikes.count(contact);
                self.projectile_hit(contact, &shot.stats.damage, Some(&shot.stats), load);
            }
            if first && pellet == 0 {
                self.ranged_state().report = Some(RangedReport {
                    target,
                    impact: flight.impact,
                    projectile: self.item_id(shot.ammo).to_owned(),
                    path: flight.path,
                    pellets,
                    explosion_radius: shot.stats.explosion.map_or(0, |e| e.radius),
                    thrown: None,
                    burst: None,
                    grazed: false,
                    turrets: Vec::new(),
                });
            }
            if let Some(stats) = shot.stats.explosion {
                let fiery = self.map.catalog().shot_is_fiery(shot.ammo);
                self.fired_blast(flight.landing, stats, fiery);
            } else if pellets == 1 {
                let chance = catalog
                    .ammo_stats(shot.ammo)
                    .map_or(1, |a| a.dont_recover_one_in);
                if chance > 1 && self.ranged_state().rolls.below(u64::from(chance)) != 0 {
                    // A recoverable projectile is lost if the tile cannot hold another item.
                    self.recover_projectile(flight.landing, shot.ammo);
                }
            }
        }
        hit
    }

    pub(super) fn throw_item(&mut self, id: u64, target: Point) -> Result<u32, Outcome> {
        let preview = self.throw_preview(id, target)?;
        let aimed = self.aimed_resident(target)?;
        let item = self.instance(id).expect("throwable item");
        let (weight, _) = self.thrown_dimensions(item);
        let arms = self.arm_encumbrance(Side::Left) + self.arm_encumbrance(Side::Right);
        let stamina = u32::try_from(weight / 16_000 + u64::from(arms) * 2 + 50).unwrap_or(u32::MAX);
        let survivor = self.survivor.expect("ranged survivor");
        let assist = self.throw_assist();
        let strength = assist.unwrap_or(survivor.strength);
        let damage = self
            .map
            .catalog()
            .throw_damage_with_weight(item.kind, strength, weight);
        let dispersion = Dispersion {
            weapon: f64::from(preview.dispersion),
            linear: [0.0; 5],
            multiplier: 1.0,
        };
        // A throw pays its stamina before the projectile flies.
        let graded = self.grades_shots();
        let by = graded.then(|| {
            let rested = if assist.is_some() {
                survivor.stamina
            } else {
                survivor.stamina.saturating_sub(stamina)
            } >= self.stamina_max();
            self.marksman(self.skill("throw"), rested, false)
        });
        let load = if graded {
            let definition = self.item_definition(item.kind);
            Load {
                intact: false,
                no_damage: definition.is_some_and(|d| d.flags.contains("NO_DAMAGE")),
                wide: self
                    .thrown_dimensions(self.instance(id).expect("throwable item"))
                    .1
                    > 500,
            }
        } else {
            Load::default()
        };
        let mut rolls = self.ranged_state().rolls;
        let speed = strength.ilog2() as u16;
        let delta = dispersion.roll(&mut rolls);
        let muzzle = self.hand_muzzle();
        let flight = self.flight(
            muzzle,
            target,
            &self.aim_line(muzzle.from, target, delta),
            load.wide,
            speed,
            by.as_ref(),
            &mut rolls,
        );
        let explosive = self.charge_stats(id);
        let burning = self.fuse_burning(id);
        let released = if burning {
            self.release_lit(id, flight.landing)
        } else {
            self.release_thrown(id, explosive.is_none().then_some(flight.landing))
        };
        if !released {
            return Err(Outcome::CannotThrow);
        }
        self.ranged_state().rolls = rolls;
        if assist.is_some() {
            self.spend_mech_power(3);
        } else {
            self.survivor.as_mut().expect("ranged survivor").stamina =
                survivor.stamina.saturating_sub(stamina);
        }
        self.anger_aimed(aimed);
        // A thrown bolas tangles and does no damage (BN NO_DAMAGE).
        let harmless = self
            .item_definition(item.kind)
            .is_some_and(|def| def.flags.contains("NO_DAMAGE"));
        let mut strikes = Strikes::default();
        for contact in &flight.contacts {
            strikes.count(contact);
            let units: &[DamageUnit] = if harmless && matches!(contact.actor, Target::Resident(_)) {
                &[]
            } else {
                &damage
            };
            self.projectile_hit(contact, units, None, load);
        }
        self.set_down_angry(aimed);
        let projectile = self.item_id(item.kind).to_owned();
        self.ranged_state().report = Some(RangedReport {
            target,
            impact: flight.landing,
            path: flight.path,
            projectile: projectile.clone(),
            pellets: 1,
            explosion_radius: explosive.map_or(0, |e| e.radius),
            thrown: Some(id),
            burst: None,
            grazed: false,
            turrets: Vec::new(),
        });
        self.mark_grazed(strikes);
        if let Some(stats) = explosive.filter(|_| !burning) {
            self.arm_explosive(projectile, flight.landing, stats, None);
        }
        Ok(preview.move_cost)
    }
}

#[cfg(test)]
mod tests;
