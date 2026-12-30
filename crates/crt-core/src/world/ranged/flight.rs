//! Trace a shot through the local map. The preview never draws random numbers
//! or discloses the location of a monster hidden behind cover.

use super::{angle, Dispersion, RangedReport, MAX_RECOIL};
use crate::{
    catalog::{Disabling, Energy, FlightTags},
    random::Random,
    world::{
        combat::{
            grade, intact, line_beyond, stray_miss, wound, Build, CoverHit, Grade, Impact,
            Marksman, Passed, Reach, Target, WoundRules,
        },
        gates,
    },
    AttackReport, AttackSource, Combatant, DamageType, DamageUnit, HitResult, MonsterAttitude,
    Outcome, Point, ShotStats, Side, World,
};

impl Dispersion {
    /// BN combines a bounded normal weapon roll and independent uniform
    /// contributions from skill, dexterity, encumbrance and current recoil.
    pub(in crate::world) fn roll(self, rolls: &mut Random) -> f64 {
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

/// How a thrown vessel ends where it lands.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Breakage {
    Shatters,
    Bursts,
}

struct Flight {
    path: Vec<Point>,
    impact: Point,
    landing: Point,
    /// A projectile can pass several dodging creatures before the first hit.
    contacts: Vec<Contact>,
    cover: Option<CoverHit>,
    /// BN `missed_by` when nothing was struck: how far the projectile missed
    /// what stands at the aimed square, in parts of its size.
    aim_miss: f64,
}

impl Flight {
    fn struck(&self) -> Option<&Contact> {
        self.contacts.iter().find(|c| c.result == HitResult::Hit)
    }

    /// BN `character_gets_headshot` for a shot or pellet (`ranged.cpp`): a
    /// miss within a tenth, whether or not something was struck. A hit
    /// counts after the dodge; a dodge leaves the miss of the aim.
    fn shot_to_head(&self) -> bool {
        self.struck().map_or(self.aim_miss, |c| c.goodhit) <= 0.1
    }

    /// For a throw BN also asks for a creature that was struck.
    fn throw_to_head(&self) -> bool {
        self.struck().is_some_and(|c| c.goodhit <= 0.1)
    }
}

/// One projectile under way.
struct Flying<'a> {
    muzzle: Muzzle,
    speed: u16,
    /// HARDTOSHOOT does not make a target smaller for a wide projectile.
    wide: bool,
    /// The range of a gun. A throw ends at its target.
    range: Option<u16>,
    /// Whether the end point is aimed at, which a thrown item never is.
    aimed: bool,
    /// It carries an item that can stick in a body.
    carries: bool,
    energy: Energy,
    base: Option<&'a ShotStats>,
}

/// What one projectile brings to whoever it meets.
#[derive(Clone, Copy)]
struct Sighting {
    target: Point,
    /// The square that this projectile was shot at.
    own_square: Option<Point>,
    own_error: f64,
    /// The miss distance there, which counts for everybody else on the way.
    aim: f64,
    wide: bool,
    speed: u16,
    /// The cover rules: everybody on the way is judged as BN does.
    cover: bool,
}

impl Flying<'_> {
    /// The damage as it is now, with the cartridge behind it for a gun.
    fn round(&self) -> (Vec<DamageUnit>, Option<ShotStats>) {
        match self.base {
            Some(base) => {
                let shot = self.energy.shot(base);
                (shot.damage.clone(), Some(shot))
            }
            None => (self.energy.units(), None),
        }
    }
}

pub(super) struct Contact {
    actor: Target,
    result: HitResult,
    size: i32,
    error: i32,
    /// The miss distance of a resident before rounding, in parts of the size:
    /// location and severity have borders that thousandths would move.
    total: f64,
    /// Only a hit under the graded rules has one.
    pub(super) grade: Option<Grade>,
    /// The miss distance after the dodge in parts of the size.
    goodhit: f64,
    /// A monster used its uncanny dodge, which costs it moves.
    uncanny: bool,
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
        goodhit: miss,
        uncanny: false,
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
    /// The disabling flags of a thrown item, and the item itself.
    thrown: Disabling,
    thrown_item: Option<crate::Item>,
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

    /// The squares that the preview draws: from the cover rules on up to the
    /// first square that no shot can get through.
    pub fn shot_path(&self, target: Point) -> Vec<Point> {
        if !self.in_wave(gates::COMBAT_COVER_DAMAGE) {
            return self.projectile_path(target);
        }
        if target == self.player || self.map.at(target).is_none() {
            return Vec::new();
        }
        let mut path = Vec::new();
        for p in self.player.line_to(target) {
            path.push(p);
            if self.shot_wall_for_sure(p) {
                break;
            }
        }
        path
    }

    /// The first square before the end of the preview that can take part of a
    /// shot, so that its aim is not clear.
    pub(super) fn cover_at(&self, target: Point) -> Option<Point> {
        if !self.in_wave(gates::COMBAT_COVER_DAMAGE) {
            return None;
        }
        self.shot_path(target)
            .into_iter()
            .find(|&p| self.shot_cover(p))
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
        let cover = self.in_wave(gates::COMBAT_COVER_DAMAGE);
        let mut before = muzzle.from;
        muzzle.from.line_to(target).find(|&p| {
            let from = std::mem::replace(&mut before, p);
            if cover {
                !self.own_square(muzzle, p) && self.shot_wall_for_sure(p)
            } else {
                self.stops(muzzle, from, p)
            }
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

    /// The squares toward `end`, up to the edge of the map.
    fn squares_toward(&self, from: Point, end: (i32, i32)) -> Vec<Point> {
        // Point cannot be negative. The line does not change when both ends
        // move, and every end lies within weapon range of the shooter.
        const SHIFT: i32 = 4096;
        let shift = |v: i32| (v + SHIFT) as u16;
        let from = Point {
            x: shift(i32::from(from.x)),
            y: shift(i32::from(from.y)),
        };
        let to = Point {
            x: shift(end.0),
            y: shift(end.1),
        };
        from.line_to(to)
            .map_while(|q| self.on_map((i32::from(q.x) - SHIFT, i32::from(q.y) - SHIFT)))
            .collect()
    }

    /// The squares toward `end`, up to an obstacle or the edge of the map.
    fn flight_squares(&self, muzzle: Muzzle, end: (i32, i32)) -> Vec<Point> {
        if let Some(end) = self.on_map(end) {
            return self.muzzle_path(muzzle, end);
        }
        let mut path = Vec::new();
        let mut before = muzzle.from;
        for p in self.squares_toward(muzzle.from, end) {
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

    /// The creature on `point` that the projectile meets, and what comes of
    /// it. `None` when nothing there counts. A `Miss` stands for the one who
    /// was aimed at.
    fn meet_creature(
        &self,
        from: Point,
        point: Point,
        sighting: &Sighting,
        by: Option<&Marksman>,
        rolls: &mut Random,
    ) -> Option<Contact> {
        let Sighting {
            target,
            own_square,
            own_error,
            aim,
            wide,
            speed,
            cover,
        } = *sighting;
        if let Some(id) = self.resident_in_line(from, point, target) {
            // The miss distance in parts of the size of a person.
            let own = Some(point) == own_square;
            let mut miss = if own {
                own_error / 0.5
            } else {
                stray_miss(aim, 0.5, rolls.uniform())
            };
            if miss >= 1.0 {
                return own.then(|| resident_contact(id, HitResult::Miss, miss, None));
            }
            miss += dodge_share(person_avoid(self.resident_dodge(id)), speed, rolls);
            if miss >= 1.0 {
                return Some(resident_contact(id, HitResult::Dodge, miss, None));
            }
            let grade = by.map(|by| grade(miss, by, &Build::person(), rolls));
            return Some(resident_contact(id, HitResult::Hit, miss, grade));
        }
        let index = self.zombies.iter().position(|m| m.position == point)?;
        let actor = Target::Monster(self.zombies[index].spawn_index);
        if (by.is_some() || cover) && self.passes_over(from, index, point) {
            return None;
        }
        Some(match by {
            Some(by) => {
                let size = self.graded_size(index, wide);
                let size_thousandths = (1000.0 * size) as i32;
                let missed = if Some(point) == own_square {
                    if own_error >= size {
                        return Some(Contact {
                            actor,
                            result: HitResult::Miss,
                            size: size_thousandths,
                            error: (1000.0 * own_error) as i32,
                            total: own_error,
                            grade: None,
                            goodhit: own_error / size,
                            uncanny: false,
                        });
                    }
                    own_error / size
                } else {
                    // Never a critical hit, and often no hit at all.
                    let missed = stray_miss(aim, size, rolls.uniform());
                    if missed >= 1.0 {
                        return None;
                    }
                    missed
                };
                // BN's uncanny dodge comes before the ordinary one.
                if missed < 1.0 && self.uncanny_draw(index, rolls) {
                    return Some(Contact {
                        actor,
                        result: HitResult::Dodge,
                        size: size_thousandths,
                        error: (1000.0 * missed * size) as i32,
                        total: missed,
                        grade: None,
                        goodhit: missed,
                        uncanny: true,
                    });
                }
                let goodhit = missed + partial_dodge(self.shot_dodge(index), speed, rolls);
                let mut contact = Contact {
                    actor,
                    result: HitResult::Dodge,
                    size: size_thousandths,
                    error: (1000.0 * goodhit * size) as i32,
                    total: goodhit,
                    grade: None,
                    goodhit,
                    uncanny: false,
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
                let mut offset = if point == target {
                    own_error
                } else if cover {
                    // BN gives everybody on the way a miss distance of their own.
                    stray_miss(aim, size, rolls.uniform()) * size
                } else {
                    0.0
                };
                let mut result = HitResult::Miss;
                let uncanny = offset < size && self.uncanny_draw(index, rolls);
                if uncanny {
                    result = HitResult::Dodge;
                } else if offset < size {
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
                } else if cover && point != target {
                    return None;
                }
                Contact {
                    actor,
                    result,
                    size: (1000.0 * size) as i32,
                    error: (1000.0 * offset) as i32,
                    total: offset,
                    grade: None,
                    goodhit: offset / size,
                    uncanny,
                }
            }
        })
    }

    /// The miss of the one who was aimed at, when the projectile went
    /// elsewhere and never came near.
    fn wild_miss(
        &self,
        muzzle: Muzzle,
        target: Point,
        line: &Line,
        wide: bool,
        graded: bool,
    ) -> Option<Contact> {
        let from = muzzle.from;
        if !self.sees(from, target) || self.muzzle_blocked_at(muzzle, target).is_some() {
            return None;
        }
        // A pellet that went elsewhere misses by the distance
        // between its square and the one the player aimed at.
        let error = if self.on_map(line.aim) == Some(target) {
            line.error
        } else {
            let dx = line.aim.0 - i32::from(target.x);
            let dy = line.aim.1 - i32::from(target.y);
            f64::from(dx).hypot(f64::from(dy)).max(1.0)
        };
        if let Some(index) = self.zombies.iter().position(|m| m.position == target) {
            if graded && self.passes_over(from, index, target) {
                return None;
            }
            let size = if graded {
                self.graded_size(index, wide)
            } else {
                self.target_size(index, wide)
            };
            Some(Contact {
                actor: Target::Monster(self.zombies[index].spawn_index),
                result: HitResult::Miss,
                size: (1000.0 * size) as i32,
                error: (1000.0 * error) as i32,
                total: error,
                grade: None,
                goodhit: error / size,
                uncanny: false,
            })
        } else {
            let id = self.resident_in_line(from, target, target)?;
            Some(resident_contact(id, HitResult::Miss, error / 0.5, None))
        }
    }

    /// ballistics.cpp: how far the shot misses what stands where it was
    /// aimed. It decides how easily others on the way are hit.
    fn line_miss(&self, square: Option<Point>, error: f64, wide: bool, graded: bool) -> f64 {
        square.map_or_else(
            || (error / 0.1).min(1.0),
            |p| {
                self.aim_miss(p, error, |i| {
                    if graded {
                        self.graded_size(i, wide)
                    } else {
                        self.target_size(i, wide)
                    }
                })
            },
        )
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
        // Without the graded rules `line` has the miss distance of the whole
        // shell, but BN aims each pellet at a square of its own.
        let (own_square, own_error) = if by.is_none() && wide {
            (self.on_map(line.end), 0.0)
        } else {
            (self.on_map(line.aim), line.error)
        };
        let sighting = Sighting {
            target,
            own_square,
            own_error: if by.is_some() { own_error } else { line.error },
            aim: self.line_miss(own_square, own_error, wide, by.is_some()),
            wide,
            speed,
            cover: false,
        };
        let mut flight = Flight {
            path: Vec::new(),
            impact: from,
            landing: from,
            contacts: Vec::new(),
            cover: None,
            aim_miss: sighting.aim,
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
            let Some(contact) = self.meet_creature(from, point, &sighting, by, rolls) else {
                continue;
            };
            let hit = contact.result == HitResult::Hit;
            flight.contacts.push(contact);
            if hit {
                return flight;
            }
        }
        if !flight.path.contains(&target) {
            flight
                .contacts
                .extend(self.wild_miss(muzzle, target, line, wide, by.is_some()));
        }
        flight
    }

    /// The flight of one projectile from the cover rules on: every square
    /// takes what it takes, and creatures are hit on the way. It applies its
    /// own hits, because each one changes what flies on.
    fn fly(
        &mut self,
        target: Point,
        line: &Line,
        mut shell: Flying<'_>,
        by: Option<&Marksman>,
        mut load: Load,
        rolls: &mut Random,
    ) -> Flight {
        let muzzle = shell.muzzle;
        let from = muzzle.from;
        let tags = shell.energy.tags;
        load.no_damage |= tags.no_damage;
        let own_square = self.on_map(line.aim);
        let end = self.on_map(line.end);
        let sighting = Sighting {
            target: own_square.unwrap_or(target),
            own_square,
            own_error: line.error,
            aim: self.line_miss(own_square, line.error, shell.wide, by.is_some()),
            wide: shell.wide,
            speed: shell.speed,
            cover: true,
        };
        // BN no_overshoot: a shot at an empty open square ends there.
        let open = own_square.is_some_and(|p| {
            self.zombies.iter().all(|m| m.position != p)
                && self.npc_at(p).is_none()
                && !self.shot_solid(p)
        });
        let range = shell
            .range
            .unwrap_or_else(|| self.distance_to(from, target));
        let squares = match end {
            Some(end) => {
                let extend =
                    shell.range.is_some() && line.error < 1.0 && !tags.no_overshoot && !open;
                line_beyond(self, from, end, range, extend)
            }
            None => self.squares_toward(from, line.end),
        };
        let squares: Vec<_> = squares
            .into_iter()
            .take_while(|&p| self.distance_to(from, p) <= range)
            .collect();
        let mut flight = Flight {
            path: Vec::new(),
            impact: from,
            landing: from,
            contacts: Vec::new(),
            cover: None,
            aim_miss: sighting.aim,
        };
        let mut before = from;
        let mut reach = Reach::new(squares.len(), shell.energy.tire());
        let mut moving = true;
        // A wall or a body took all that was left.
        let mut spent = false;
        for (i, &p) in squares.iter().enumerate() {
            if !reach.covers(i) || !(moving || tags.stream) || self.map.resident(p).is_none() {
                break;
            }
            before = flight.landing;
            flight.path.push(p);
            flight.impact = p;
            if self.own_square(muzzle, p) && self.inside_at(p) {
                flight.landing = p;
                continue;
            }
            // BN shoots one of the two squares of a closed corner first.
            if let Some(walls) = self.vehicle_corner(before, p) {
                if !self.own_square(muzzle, walls[0]) {
                    let wall = walls[rolls.below(2) as usize];
                    let met = self.shoot_square(from, wall, &mut shell.energy, false, rolls);
                    CoverHit::keep(&mut flight.cover, met.cover);
                    if shell.energy.total() <= 0.0 {
                        spent = true;
                        break;
                    }
                }
            }
            flight.landing = p;
            if let Some(contact) = self.meet_creature(from, p, &sighting, by, rolls) {
                let result = contact.result;
                let (damage, stats) = shell.round();
                // The hit can draw from the same dice.
                self.ranged_state().rolls = *rolls;
                let passed = self.projectile_hit(&contact, &damage, stats.as_ref(), load);
                *rolls = self.ranged_state().rolls;
                flight.contacts.push(contact);
                if let Some(passed) = passed {
                    shell.energy.through_body(passed.before, passed.passed);
                    moving = shell.energy.total() > 0.0 && !tags.stops;
                    reach.tired(&mut shell.energy);
                    if shell.carries && rolls.below(100) + 1 > shell.energy.total().max(0.0) as u64
                    {
                        break;
                    }
                }
                // A dodge keeps the square behind the creature safe.
                if result != HitResult::Miss {
                    continue;
                }
            }
            if !self.own_square(muzzle, p) {
                let total = shell.energy.total();
                let aimed = shell.aimed && end == Some(p);
                let met = self.shoot_square(from, p, &mut shell.energy, aimed, rolls);
                CoverHit::keep(&mut flight.cover, met.cover);
                let left = shell.energy.total();
                moving = left > 0.0 || tags.no_damage && !self.shot_solid(p);
                if left < total {
                    reach.tired(&mut shell.energy);
                }
                if !moving && self.shot_solid(p) && !self.shot_thin(p) {
                    spent = true;
                    break;
                }
            }
        }
        if flight.landing != from && self.shot_solid(flight.landing) {
            flight.landing = before;
        }
        // A wild shot never reached the square that was aimed at. One that a
        // wall stopped says nothing, as without the cover rules.
        if !spent && !flight.path.contains(&target) && end != Some(target) {
            if let Some(contact) = self.wild_miss(muzzle, target, line, shell.wide, by.is_some()) {
                self.ranged_state().rolls = *rolls;
                self.projectile_hit(&contact, &[], None, load);
                *rolls = self.ranged_state().rolls;
                flight.contacts.push(contact);
            }
        }
        flight
    }

    /// The draw of an uncanny dodge from the dice of the flight.
    fn uncanny_draw(&self, index: usize, rolls: &mut Random) -> bool {
        let chance = self.uncanny_chance(index, self.elapsed_moves);
        chance.is_some_and(|chance| rolls.uniform() < chance)
    }

    /// Charge the uncanny dodges of one flight, before a death among its
    /// contacts moves the monsters.
    fn charge_uncanny(&mut self, contacts: &[Contact]) {
        for contact in contacts.iter().filter(|c| c.uncanny) {
            let index = match contact.actor {
                Target::Monster(slot) => self.monster_index(slot),
                _ => None,
            };
            if let Some(index) = index {
                self.pay_uncanny_dodge(index);
            }
        }
    }

    /// The gun and the round of a shot under the graded rules.
    fn gun_load(&self, ammo: crate::Item) -> Load {
        let weapon = self.firing_weapon_id();
        let gun = weapon
            .and_then(|id| self.firing_gun(id))
            .map(|g| g.reliability.effects.grading());
        // A mech gun has no round.
        self.load_of(gun, ammo, self.mech_weapon().is_some())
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
            .loaded_ammo(ammo)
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
    ) -> Option<Passed> {
        let slot = match contact.actor {
            Target::Monster(slot) => slot,
            Target::Resident(id) => {
                return self.resident_projectile_hit(id, contact, damage, stats, load)
            }
            Target::Player | Target::Vehicle { .. } => return None,
        };
        let index = self.monster_index(slot)?;
        self.mark_struck(index);
        let actor = &self.zombies[index];
        let mut report = AttackReport {
            effects: Vec::new(),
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
            mutation: None,
            attack_roll: contact.size,
            dodge_roll: contact.error,
            damage: Vec::new(),
        };
        let mut blasts = Default::default();
        let mut passed = None;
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
            // Read before the health cuts the rows.
            passed = Some(Passed::of(&report.damage));
            let hit = self.land_blow(index, crate::world::mood::Culprit::Character, |world| {
                world.damage_monster(index, &mut report, &mut blasts)
            });
            if hit == Outcome::Blocked {
                for row in &mut report.damage {
                    row.dealt = 0;
                }
            } else {
                if let (Some(stats), Some(index)) = (stats, self.monster_index(slot)) {
                    self.ignite_by_round(index, stats.flight);
                }
                let tags = stats.map_or(load.thrown, |s| s.flight.disabling);
                if tags.any() {
                    let drop = match stats {
                        Some(stats) => stats.drop.clone(),
                        None => load.thrown_item.map(|item| self.item_id(item).to_owned()),
                    };
                    self.disable_by_projectile(slot, tags, drop.as_deref(), contact, &report);
                }
            }
        }
        self.combat_state().record(report);
        blasts.resolve(self);
        passed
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
    ) -> Option<Passed> {
        let mut report = AttackReport {
            mutation: None,
            effects: Vec::new(),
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
            return None;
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
        let lost = self.hit_resident(
            id,
            report,
            Impact {
                units: &units,
                scale,
                shot: stats,
            },
        );
        // Read before a death adds reports of its own.
        let passed = self.last_passed();
        let tags = stats.map_or(load.thrown, |s| s.flight.disabling);
        self.disable_resident(id, tags, part, lost, critical);
        if !self.is_hallu_npc_id(id) {
            if let Some(name) = self.npc(id).filter(|n| !n.alive()).map(|n| n.name.clone()) {
                self.happened(crate::Happening::KillPerson { name });
                self.notify_npc_killed();
            }
        }
        passed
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
        if aboard && !self.can_release_hostile_riders(id) {
            return Err(Outcome::Blocked);
        }
        Ok(Some(id))
    }

    /// Pure read-only exit-square check matching `release_hostile_riders` when
    /// `newly_hostile` turns hostile, avoiding a full `World::clone()`.
    fn can_release_hostile_riders(&self, newly_hostile: u32) -> bool {
        let Some(v) = self.boarded_vehicle().filter(|v| !v.is_upper_deck()) else {
            return true;
        };
        let angers_new = self
            .npc(newly_hostile)
            .is_some_and(|n| n.alive() && !self.is_hallu_npc_id(n.id));
        let seats = &self.fleet.as_ref().expect("aboard").state.passengers;
        let angry: Vec<_> = seats
            .iter()
            .map(|(&id, &offset)| (id, offset))
            .filter(|&(id, _)| {
                (angers_new && id == newly_hostile) || self.npc(id).is_some_and(|n| n.hostile)
            })
            .collect();
        let mut claimed = Vec::with_capacity(angry.len());
        for (_, offset) in angry {
            let from = v.position(offset).expect("registered seat");
            let dest = v
                .parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .flat_map(|at| {
                    crate::Direction::ALL
                        .into_iter()
                        .filter_map(move |dir| at.neighbor(dir))
                })
                .filter(|&p| {
                    super::super::vehicles::road(&self.map, p)
                        && self.player != p
                        && self.npc_at(p).is_none()
                        && !self.zombies.iter().any(|z| z.position == p)
                        && self.vehicle_at(p).is_none()
                        && !claimed.contains(&p)
                })
                .min_by_key(|&p| {
                    (
                        self.distance_to(from, p),
                        u32::from(from.x.abs_diff(p.x)) + u32::from(from.y.abs_diff(p.y)),
                        p.y,
                        p.x,
                    )
                });
            let Some(dest) = dest else {
                return false;
            };
            claimed.push(dest);
        }
        true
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
            if event.weapon == 0 && self.mech_weapon().is_some() {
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
            let aux_mod = if event.weapon != 0 {
                self.selected_auxiliary(event.weapon).map(|a| a.mod_id)
            } else {
                None
            };
            if aux_mod.is_none() {
                let previous = event.attachment;
                if !self.check_gun(shot.ammo, &mut event) {
                    break;
                }
                if event.damage > wear
                    || (event.attachment != previous
                        && event.attachment.is_some_and(|p| p.destroyed))
                {
                    shot.stats = self.loaded_shot(event.weapon).expect("loaded gun");
                }
            }
            let next = match aux_mod {
                Some(mid) => self.consume_auxiliary_round(mid),
                None => self.consume_round(),
            };
            let Some(ammo) = next else {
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
        let gun_id = if event.weapon == 0 {
            self.shotgun_arm()
                .map_or("integrated_gun", |item| self.item_id(item))
                .to_owned()
        } else {
            self.instance(event.weapon)
                .map(|g| self.item_id(g.kind).to_owned())
                .unwrap_or_default()
        };
        let ammo_id = (!shot.reload_and_shoot).then(|| self.item_id(shot.ammo).to_owned());
        self.lua_on_shoot(target, i32::from(event.fired), &gun_id, ammo_id.as_deref());
        Ok((Outcome::Fired, shot.preview.move_cost))
    }

    /// A set `grazed` tells the client and the restore check that every hit
    /// of the action was a graze.
    pub(super) fn mark_grazed(&mut self, strikes: Strikes) {
        if let Some(report) = self.ranged_state().report.as_mut() {
            report.grazed = strikes.hit && !strikes.solid;
        }
    }

    fn fire_cone(
        &mut self,
        target: Point,
        shot: &super::Shot,
        cone: crate::catalog::ConeShape,
        first: bool,
        strikes: &mut Strikes,
    ) -> bool {
        let origin = self.player;
        let tiles = super::cone::cone_tiles(
            origin,
            target,
            cone,
            |p| self.map.at(p).is_some(),
            |p| self.shot_solid(p),
        );
        let mut hit = false;
        let mut rolls = self.ranged_state().rolls;
        let load = self.gun_load(shot.ammo);

        for &p in &tiles {
            let close = p.x.abs_diff(origin.x).max(p.y.abs_diff(origin.y)) <= 1;
            let targets: Vec<Target> = self
                .zombies
                .iter()
                .filter(|m| {
                    m.position == p
                        && !(close && m.attitude(self.player) == MonsterAttitude::Friend)
                })
                .map(|m| Target::Monster(m.spawn_index))
                .chain(
                    self.npc_at(p)
                        .filter(|n| !(close && self.is_ally(n)))
                        .map(|n| Target::Resident(n.id)),
                )
                .collect();

            for actor in targets {
                // BN ranged_aoe.cpp:150: atk.missed_by = rng_float( 0.15, 0.45 );
                let missed_by = 0.15 + rolls.uniform() * 0.30;
                let contact = Contact {
                    actor,
                    result: HitResult::Hit,
                    size: 500,
                    error: (500.0 * missed_by) as i32,
                    total: missed_by,
                    grade: None,
                    goodhit: missed_by,
                    uncanny: false,
                };
                self.ranged_state().rolls = rolls;
                self.projectile_hit(&contact, &shot.stats.damage, Some(&shot.stats), load);
                rolls = self.ranged_state().rolls;
                strikes.count(&contact);
                hit = true;
            }
        }
        self.ranged_state().rolls = rolls;

        if first {
            let impact = tiles.last().copied().unwrap_or(origin);
            self.ranged_state().report = Some(RangedReport {
                target,
                impact,
                projectile: self.item_id(shot.ammo).to_owned(),
                path: tiles,
                pellets: 1,
                explosion_radius: shot.stats.explosion.map_or(0, |e| e.radius),
                thrown: None,
                burst: None,
                cover: None,
                grazed: false,
                turrets: Vec::new(),
            });
        }
        hit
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
        if self.in_wave(gates::COMBAT_SHOT_PATHS) {
            if let Some(cone) = shot.stats.cone {
                return self.fire_cone(target, shot, cone, first, strikes);
            }
        }
        let mut hit = false;
        let held = self.bound_monsters();
        let catalog = self.map.catalog();
        let Volley { muzzle, by, load } = *volley;
        let graded = by.is_some();
        let deviation = shot.dispersion.roll(&mut self.ranged_state().rolls);
        let pellets = shot.stats.pellets.max(1);
        let cover = self.in_wave(gates::COMBAT_COVER_DAMAGE);
        let chance = catalog
            .ammo_stats(shot.ammo)
            .map_or(1, |a| a.dont_recover_one_in);
        // BN decides before the flight whether the round can be recovered,
        // and such a round can stick in the body that it hits.
        let tags = shot.stats.flight;
        let recovered = cover
            && pellets == 1
            && !tags.no_recovery
            && shot.stats.explosion.is_none()
            && chance > 1
            && self.ranged_state().rolls.below(u64::from(chance)) != 0;
        // The shell is aimed once, and each pellet flies without error at a
        // point of its own, as BN fires them.
        let shell = ((graded || cover) && pellets > 1)
            .then(|| self.aim_line(muzzle.from, target, deviation));
        let mut in_head = false;
        for pellet in 0..pellets {
            let spread = if pellets > 1 && shell.is_none() {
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
            let wide = if graded { load.wide } else { pellets > 1 };
            let flight = if cover {
                let flying = Flying {
                    muzzle,
                    wide,
                    speed: shot.stats.speed,
                    range: Some(shot.stats.range),
                    aimed: true,
                    carries: recovered || tags.leaves_item,
                    energy: Energy::of_shot(&shot.stats),
                    base: Some(&shot.stats),
                };
                self.fly(target, &line, flying, by.as_ref(), load, &mut rolls)
            } else {
                self.flight(
                    muzzle,
                    target,
                    &line,
                    wide,
                    shot.stats.speed,
                    by.as_ref(),
                    &mut rolls,
                )
            };
            self.ranged_state().rolls = rolls;
            in_head |= flight.shot_to_head();
            self.charge_uncanny(&flight.contacts);
            for contact in &flight.contacts {
                hit |= contact.result == HitResult::Hit;
                strikes.count(contact);
                if !cover {
                    self.projectile_hit(contact, &shot.stats.damage, Some(&shot.stats), load);
                }
            }
            self.lay_ammo_fields(&flight.path, flight.landing, &shot.stats.fields);
            let flight_end = flight.landing;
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
                    cover: flight.cover,
                    grazed: false,
                    turrets: Vec::new(),
                });
            }
            // A monster that the round tangled keeps what it leaves.
            let taken = self.bound_monsters() > held;
            if shot.stats.flight.disabling.net {
                self.apply_net_tangle_aoe(flight_end, None);
            }
            if let Some(stats) = shot.stats.explosion {
                let fiery = self.map.catalog().shot_is_fiery(shot.ammo);
                self.fired_blast(flight_end, stats, fiery);
            } else if pellets == 1
                && !taken
                && (recovered
                    || !cover
                        && chance > 1
                        && self.ranged_state().rolls.below(u64::from(chance)) != 0)
            {
                // A recoverable projectile is lost if the tile cannot hold another item.
                self.recover_projectile(flight_end, shot.ammo);
            }
        }
        // At most one for each shell.
        if in_head {
            self.happened(crate::Happening::Headshot);
        }
        hit
    }

    /// From the cover rules on a throw breaks things on its way, and only
    /// then shows where the item lands. A landing that refuses it therefore
    /// undoes the whole throw.
    pub(super) fn throw_item(&mut self, id: u64, target: Point) -> Result<u32, Outcome> {
        if !self.in_wave(gates::COMBAT_COVER_DAMAGE) {
            return self.throw_along(id, target);
        }
        let mut next = self.clone();
        let cost = next.throw_along(id, target)?;
        *self = next;
        Ok(cost)
    }

    fn throw_along(&mut self, id: u64, target: Point) -> Result<u32, Outcome> {
        let preview = self.throw_preview(id, target)?;
        let aimed = self.aimed_resident(target)?;
        self.undress_to_throw(id);
        let item = self.instance(id).expect("throwable item");
        let (weight, _) = self.thrown_dimensions(item);
        let arms = self.arm_encumbrance(Side::Left) + self.arm_encumbrance(Side::Right);
        let shot_paths = self.in_wave(gates::COMBAT_SHOT_PATHS);
        let throw_skill = self.skill("throw");
        let stamina = if shot_paths {
            super::spread::throw_stamina_cost(weight, arms, throw_skill)
        } else {
            u32::try_from(weight / 16_000 + u64::from(arms) * 2 + 50).unwrap_or(u32::MAX)
        };
        let survivor = self.survivor.expect("ranged survivor");
        let assist = self.throw_assist();
        let strength = assist.unwrap_or(if self.railgun_throws(item.kind) {
            survivor.strength.saturating_mul(2)
        } else {
            survivor.strength
        });
        let mut damage = self
            .map
            .catalog()
            .throw_damage_with_weight(item.kind, strength, weight);
        if shot_paths {
            let bonus = super::spread::throw_bash_bonus(weight, throw_skill, strength);
            if let Some(unit) = damage.iter_mut().find(|u| u.kind == DamageType::Bash) {
                unit.amount = unit.amount.saturating_add(bonus);
            }
        }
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
        let thrown = self
            .item_definition(item.kind)
            .map_or_else(Disabling::default, |d| {
                let has = |flag: &str| d.flags.contains(flag);
                Disabling {
                    tangle: has("TANGLE"),
                    net: has("NET_TANGLE"),
                    blinds: has("BLINDS_EYES_ON_HIT"),
                    ..Disabling::default()
                }
            });
        let held = self.bound_monsters();
        let mut load = if graded {
            let definition = self.item_definition(item.kind);
            Load {
                intact: false,
                no_damage: definition.is_some_and(|d| d.flags.contains("NO_DAMAGE")),
                wide: self
                    .thrown_dimensions(self.instance(id).expect("throwable item"))
                    .1
                    > 500,
                ..Load::default()
            }
        } else {
            Load::default()
        };
        load.thrown = thrown;
        load.thrown_item = Some(item.kind);
        let mut rolls = self.ranged_state().rolls;
        let breaks = self.breaks_when_thrown(id, survivor.strength, &mut rolls);
        if breaks == Some(Breakage::Shatters) {
            let (_, volume) = self.thrown_dimensions(item);
            let cut = u16::try_from(volume / 500).unwrap_or(u16::MAX);
            match damage.iter_mut().find(|u| u.kind == DamageType::Cut) {
                Some(unit) => unit.amount = unit.amount.saturating_add(cut),
                None if cut > 0 => damage.push(DamageUnit {
                    kind: DamageType::Cut,
                    amount: cut,
                    penetration: 0,
                }),
                None => {}
            }
        }
        let speed = if shot_paths {
            super::spread::throw_speed(throw_skill, strength)
        } else {
            strength.ilog2() as u16
        };
        let cover = self.in_wave(gates::COMBAT_COVER_DAMAGE);
        let delta = dispersion.roll(&mut rolls);
        let (aim_target, line_delta) = if shot_paths && delta.abs() >= 1.0 && preview.distance > 0 {
            let missed_by_tiles = f64::from(preview.distance) * delta.abs().to_radians().tan();
            if missed_by_tiles >= 1.0 {
                // BN ballistics.cpp:428: wild miss already rotates target; trace straight.
                let deflected = super::spread::wild_miss_target(
                    self.player,
                    target,
                    delta.abs() * 60.0,
                    missed_by_tiles,
                    preview.range,
                    false,
                    &mut rolls,
                );
                (deflected, 0.0)
            } else {
                (target, delta)
            }
        } else {
            (target, delta)
        };
        let muzzle = self.hand_muzzle();
        let line = self.aim_line(muzzle.from, aim_target, line_delta);
        let flight = if cover {
            let def = self.item_definition(item.kind);
            let tags = FlightTags {
                no_damage: def.is_some_and(|d| d.flags.contains("NO_DAMAGE")),
                ..Default::default()
            };
            let flying = Flying {
                muzzle,
                wide: if graded {
                    load.wide
                } else {
                    def.is_some_and(|d| d.volume_ml > 500)
                },
                speed,
                range: None,
                aimed: false,
                carries: true,
                energy: Energy::of_throw(&damage, self.skill("throw"), tags),
                base: None,
            };
            // What the throw meets is hit on the way.
            self.anger_aimed(aimed);
            self.fly(target, &line, flying, by.as_ref(), load, &mut rolls)
        } else {
            self.flight(
                muzzle,
                target,
                &line,
                load.wide,
                speed,
                by.as_ref(),
                &mut rolls,
            )
        };
        let burning = self.fuse_burning(id);
        // BN's throw arms nothing: only what bursts on the impact goes off.
        let inert = !burning && self.in_wave(gates::COMBAT_ARMED_BOMBS);
        let explosive = self
            .charge_stats(id)
            .filter(|stats| !(inert && stats.fuse > 0));
        // A monster that the throw tangled keeps the item.
        let taken = self.bound_monsters() > held;
        let lands = explosive.is_none() && !taken;
        let split = self.loose_rounds(id).is_some_and(|n| n > 1);
        let released = if burning {
            self.release_lit(id, flight.landing)
        } else {
            self.release_thrown(id, lands.then_some(flight.landing))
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
        if !cover {
            self.anger_aimed(aimed);
        }
        // A thrown bolas tangles and does no damage (BN NO_DAMAGE).
        let harmless = self
            .item_definition(item.kind)
            .is_some_and(|def| def.flags.contains("NO_DAMAGE"));
        if flight.throw_to_head() {
            self.happened(crate::Happening::Headshot);
        }
        let mut strikes = Strikes::default();
        self.charge_uncanny(&flight.contacts);
        for contact in &flight.contacts {
            strikes.count(contact);
            if cover {
                continue;
            }
            let units: &[DamageUnit] = if harmless && matches!(contact.actor, Target::Resident(_)) {
                &[]
            } else {
                &damage
            };
            self.projectile_hit(contact, units, None, load);
        }
        self.set_down_angry(aimed);
        let flight_end = flight.landing;
        // BN adds LIGHTNING to what the railgun throws.
        if self.railgun_throws(item.kind) {
            let fields = self.map.catalog().railgun_fields();
            self.lay_ammo_fields(&flight.path, flight_end, fields);
        }
        let projectile = self.item_id(item.kind).to_owned();
        self.lua_on_throw(target, muzzle.from, &projectile);
        self.ranged_state().report = Some(RangedReport {
            target,
            impact: flight.landing,
            path: flight.path,
            projectile: projectile.clone(),
            pellets: 1,
            explosion_radius: explosive.map_or(0, |e| e.radius),
            thrown: Some(id),
            burst: None,
            cover: flight.cover,
            grazed: false,
            turrets: Vec::new(),
        });
        self.mark_grazed(strikes);
        if thrown.net {
            self.apply_net_tangle_aoe(flight_end, None);
        }
        if let Some(stats) = explosive.filter(|_| !burning) {
            self.arm_explosive(projectile, flight.landing, stats, None);
        } else if !burning && self.in_wave(gates::ROBOT_DEPLOY) {
            let _ = self.deploy_thrown_robot(id, flight.landing);
        }
        self.quench_thrown(id, flight_end);
        if let Some(how) = breaks.filter(|_| lands && !burning) {
            let landed = if split { self.items.last_id } else { id };
            self.break_thrown(landed, flight_end, how);
        }
        Ok(preview.move_cost)
    }

    /// What BN `ranged::throw_item` decides before the throw: whether glass
    /// shatters, by its volume and the strength of the arm, and whether a
    /// flexible vessel is full enough to burst. Only glass costs a roll.
    fn breaks_when_thrown(&self, id: u64, strength: u8, rolls: &mut Random) -> Option<Breakage> {
        if !self.in_wave(gates::ITEMS_FILL_BUCKETS) {
            return None;
        }
        let item = self.instance(id)?;
        let traits = self.map.catalog().blast_traits(item.kind)?;
        if traits.shatters && !self.tool_running(id) {
            let (_, volume) = self.thrown_dimensions(item);
            // BN `rng( 0, 2_liter - volume )`: nothing larger survives.
            let light = 2000_u64.saturating_sub(volume);
            if light == 0 || rolls.below(light + 1) < u64::from(strength) * 100 {
                return Some(Breakage::Shatters);
            }
        }
        let limit = u64::from(traits.bursts_at?);
        let room = self.item_definition(item.kind)?.container?.capacity_ml;
        let stack = self.contents(id)?;
        let filled = self.item_definition(stack.kind)?.volume_for(stack.charges);
        (filled * 100 >= limit * room).then_some(Breakage::Bursts)
    }

    /// BN `drop_or_embed_projectile` for a vessel that breaks: the contents
    /// stay on the square and the vessel is gone.
    fn break_thrown(&mut self, id: u64, at: Point, how: Breakage) {
        const GLASS: u8 = 75;
        let Some(item) = self.instance(id) else {
            return;
        };
        if self.can_see(at) {
            self.tell_news(crate::world::WorldNews::Broke {
                item: item.kind,
                burst: how == Breakage::Bursts,
            });
        }
        self.shatter(id, at);
        if how == Breakage::Shatters {
            let _ = self.emit_sound(at, GLASS);
        }
    }
}

#[cfg(test)]
mod tests;
