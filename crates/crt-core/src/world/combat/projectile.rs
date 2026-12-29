//! A ranged monster aims once. The intended defender keeps that error
//! even when a wild shot crosses the original square on its way elsewhere.

mod payloads;

use super::{
    line_beyond,
    marksmanship::{grade, location, severity, Build, Marksman},
    stray_miss, AttackPath, AttackReport, AttackSource, Combatant, DamageReport, Gunshot,
    HitResult, Impact, Passed, Random, Reach, Target,
};
use crate::catalog::{Energy, Firearm, FlightTags, Round};
use crate::gates::{COMBAT_FLAT_SHOTS, COMBAT_LINE_OF_FIRE};
use crate::{
    world::gates,
    world::ranged::{
        angle,
        flight::{dodge_share, normal_dispersion, partial_dodge, person_avoid},
        Dispersion,
    },
    BodyPart, CombatCondition, DamageType, DamageUnit, FieldKind, Item, Point, ShotStats,
    SpecialAttack, World, MOVES_PER_TURN,
};
use SpecialAttack::{Acid, AcidAccurate, Boomer, SpitSap};

pub(in crate::world) struct ResidentShot<'a> {
    pub id: u32,
    pub foe: Target,
    pub aim: Point,
    pub mode: &'a str,
    pub weapon: Item,
    pub ammo: Item,
    pub stats: &'a ShotStats,
    pub dispersion: Dispersion,
    pub by: Marksman,
    pub friends: &'a [Point],
}

enum Payload<'a> {
    Special {
        kind: SpecialAttack,
        damage: u16,
    },
    Bullet {
        gun: &'a Firearm,
        round: &'a Round,
        friendly: bool,
    },
    Resident {
        label: Gunshot,
        stats: &'a ShotStats,
        no_crits: bool,
        shooter: u32,
        friends: &'a [Point],
        by: Marksman,
    },
}

struct Shot<'a> {
    payload: Payload<'a>,
    origin: Point,
    aim: Point,
    range: u16,
    delta: f64,
    error: f64,
    size: f64,
    defender: Option<Target>,
    retaliation: bool,
}

impl Shot<'_> {
    fn special(&self) -> Option<SpecialAttack> {
        match self.payload {
            Payload::Special { kind, .. } => Some(kind),
            Payload::Bullet { .. } | Payload::Resident { .. } => None,
        }
    }

    fn speed(&self) -> u16 {
        match self.payload {
            Payload::Special { .. } => 10,
            Payload::Bullet { round, .. } => round.shot.speed,
            Payload::Resident { stats, .. } => stats.speed,
        }
    }

    fn is_resident(&self) -> bool {
        matches!(self.payload, Payload::Resident { .. })
    }

    fn miss(&self) -> f64 {
        (self.error / self.size).min(1.0)
    }

    /// The squares of the flight and its end point, which a wild shot moves
    /// away from the aim. An end outside the map has no square.
    fn squares(&self, w: &World<'_>, rng: &mut Random) -> (Vec<Point>, Option<Point>) {
        let distance = w.distance_to(self.origin, self.aim);
        let extend = !matches!(self.special(), Some(Acid | Boomer));
        let mut path = Vec::new();
        if self.error < 1.0 {
            let path = line_beyond(w, self.origin, self.aim, self.range, extend);
            return (path, Some(self.aim));
        }
        let sign = if self.special().is_none() {
            self.delta.signum()
        } else if rng.below(2) == 0 {
            1.0
        } else {
            -1.0
        };
        let heading =
            angle(self.origin, self.aim) + sign * self.delta.abs().min(std::f64::consts::FRAC_PI_6);
        let offset = distance.min(self.error.sqrt() as u16);
        let max = if extend {
            self.range
        } else {
            distance + offset
        };
        let min = distance.saturating_sub(offset);
        let length = (min + rng.below(u64::from(max.saturating_sub(min)) + 1) as u16).max(1);
        // Trace in local coordinates first. Clamping the endpoint would
        // change which creatures a shot crosses before leaving the map.
        let start = Point {
            x: length,
            y: length,
        };
        let mut coordinate =
            |scale: f64| (f64::from(length) * (1.0 + scale) + rng.uniform()).floor() as u16;
        let end = Point {
            x: coordinate(heading.cos()),
            y: coordinate(heading.sin()),
        };
        if end == start {
            let path: Vec<_> = self.origin.line_to(self.aim).take(1).collect();
            let end = path.first().copied();
            return (path, end);
        }
        for p in start.line_to(end) {
            let Some(x) = self.origin.x.checked_add_signed(p.x as i16 - length as i16) else {
                break;
            };
            let Some(y) = self.origin.y.checked_add_signed(p.y as i16 - length as i16) else {
                break;
            };
            let q = Point { x, y };
            if w.map.at(q).is_none() || w.distance_to(self.origin, q) > self.range {
                break;
            }
            path.push(q);
        }
        let shift = |from: u16, to: u16| from.checked_add_signed(to as i16 - length as i16);
        let end = shift(self.origin.x, end.x)
            .zip(shift(self.origin.y, end.y))
            .map(|(x, y)| Point { x, y });
        (path, end)
    }
}

/// How a ranged hit treats the severity of its location.
#[derive(Clone, Copy)]
pub(in crate::world) struct WoundRules {
    /// Accurate acid: factor 1.0, never critical.
    pub flat: bool,
    /// Cartridges and the survivor's shots can be critical, spit cannot.
    pub critical: bool,
    /// The gun caps at 1.1 and never reports a critical hit.
    pub no_crits: bool,
    /// BN keeps every hit on a limb at 1.25, also a critical one.
    pub cap_all_limbs: bool,
}

pub(in crate::world) struct Wound {
    pub part: BodyPart,
    pub scale: f64,
    pub critical: bool,
}

/// Where a hit with this miss distance strikes and how hard. A graze reduces
/// the units here, before armor; every other hit keeps the factor for after it.
pub(in crate::world) fn wound(
    error: f64,
    rules: WoundRules,
    units: &mut [DamageUnit],
    rolls: &mut Random,
) -> Wound {
    // BN's variance for a shooter that is no person.
    let part = location(error, 0.9, Some(0.1), rolls);
    let mut scale = severity(error);
    let mut critical = false;
    if rules.no_crits {
        // The 9 mm FMJ captures deal 30-31. Round 28 x 1.1 once after armor,
        // without a random rounding draw.
        scale = scale.min(1.1);
    } else if rules.critical && error <= 0.1 {
        critical = true;
    }
    if rules.flat {
        scale = 1.0;
    }
    if (!critical || rules.cap_all_limbs) && !matches!(part, BodyPart::Head | BodyPart::Torso) {
        scale = scale.min(1.25);
    }
    if error > 0.8 {
        for unit in units {
            unit.amount = (f64::from(unit.amount) * scale).round() as u16;
        }
        scale = 1.0;
    }
    Wound {
        part,
        scale,
        critical,
    }
}

impl World<'_> {
    pub(in crate::world) fn traces_monster_projectile(&self, kind: SpecialAttack) -> bool {
        let spray = matches!(kind, Acid | Boomer);
        self.native_companion_actions_enabled()
            && (kind.companion_projectile() || self.is_riding() && spray)
            || spray && self.traces_on_foot()
    }

    /// Ordinary acid and bile fly at a survivor on foot too, past whoever
    /// stands on the way.
    pub(in crate::world) fn traces_on_foot(&self) -> bool {
        self.in_wave(COMBAT_LINE_OF_FIRE) && self.combat_enabled() && self.mounts.is_some()
    }

    fn aim_projectile(&mut self, index: usize, kind: SpecialAttack, now: u64) -> Shot<'static> {
        let origin = self.zombies[index].position;
        let aim = self.player;
        let defender = self
            .ridden_animal()
            .filter(|_| self.targets_mount(index, now))
            .map_or(Target::Player, |m| Target::Monster(m.spawn_index));
        let size = self.defender_size(defender);
        let distance = f64::from(self.distance_to(origin, aim));
        let rng = &mut self.combat_state().rolls;
        let (range, damage, dispersion) = match kind {
            Acid => (10, 5, 5400.0),
            AcidAccurate => (10, 3 + rng.below(3) as u16, 8000.0 * distance),
            SpitSap => (12, 5 + rng.below(6) as u16, 150.0),
            Boomer => (3, 0, 0.0),
            _ => unreachable!(),
        };
        let delta = if kind == Boomer {
            0.0
        } else {
            (normal_dispersion(dispersion, rng) / 60.0).to_radians()
        };
        let error = (2.0 * (1.0 - delta.cos())).sqrt() * distance;
        Shot {
            payload: Payload::Special { kind, damage },
            origin,
            aim,
            range,
            delta,
            error,
            size,
            defender: Some(defender),
            retaliation: false,
        }
    }

    pub(super) fn projectile_dodge(&mut self, defender: Target, now: u64) -> f32 {
        match defender {
            Target::Player => {
                let buffs = self.martial_bonuses(self.weapon(), now);
                self.survivor_avoidance(now, &buffs)
            }
            Target::Monster(slot) => {
                let m = &self.zombies[self.monster_index(slot).expect("live target")];
                if m.disabled_until() > now {
                    return 0.0;
                }
                m.definition
                    .map_or(0.0, |d| self.monster_dodge(m, d.combat.dodge, now).max(0.))
            }
            Target::Resident(id) if self.in_wave(COMBAT_LINE_OF_FIRE) => self.resident_dodge(id),
            // Earlier campaigns give a resident no dodge value.
            Target::Resident(_) | Target::Vehicle { .. } => 0.0,
        }
    }

    /// A boomer sprays the entire line. It neither diverts to a rider nor
    /// stops at an intervening monster like a single glob of acid or sap.
    pub(in crate::world) fn monster_projectile(
        &mut self,
        index: usize,
        kind: SpecialAttack,
        now: u64,
    ) {
        let shot = self.aim_projectile(index, kind, now);
        self.trace_projectile(index, shot, now);
    }

    /// Fire one round (all pellets) from a resident at `shot.aim`.
    /// Returns the landing square of the last pellet for recovery checks.
    pub(in crate::world) fn fire_resident(
        &mut self,
        shot: &ResidentShot<'_>,
        now: u64,
    ) -> Option<Point> {
        let origin = self.npc(shot.id)?.position;
        let pellets = shot.stats.pellets.max(1);
        let deviation = shot.dispersion.roll(&mut self.combat_state().rolls);
        let label = Gunshot {
            attack: shot.mode.to_owned(),
            weapon: self.item_id(shot.weapon).to_owned(),
            ammo: self.item_id(shot.ammo).to_owned(),
        };
        let mut last_landing = None;
        for _ in 0..pellets {
            if !self
                .npc(shot.id)
                .is_some_and(crate::world::community::Npc::alive)
            {
                break;
            }
            let spread = if pellets > 1 {
                (2.0 * self.combat_state().rolls.uniform() - 1.0)
                    * f64::from(shot.stats.half_angle).to_radians()
            } else {
                0.0
            };
            let delta = deviation + spread;
            let distance = f64::from(self.distance_to(origin, shot.aim));
            let error = (2.0 * (1.0 - delta.cos())).sqrt() * distance;
            let defender = self
                .target_square(shot.foe)
                .filter(|&p| p == shot.aim)
                .map(|_| shot.foe);
            let size = defender.map_or(0.1, |d| self.defender_size(d));
            let flight_shot = Shot {
                payload: Payload::Resident {
                    label: label.clone(),
                    stats: shot.stats,
                    no_crits: false,
                    shooter: shot.id,
                    friends: shot.friends,
                    by: shot.by,
                },
                origin,
                aim: shot.aim,
                range: shot.stats.range,
                delta,
                error,
                size,
                defender,
                retaliation: false,
            };
            let mut rolls = self.combat_state().rolls;
            let (steps, end) = flight_shot.squares(self, &mut rolls);
            self.combat_state().rolls = rolls;
            let path = AttackPath {
                gun: Some(label.clone()),
                origin,
                aim: Some(shot.aim),
                path: Vec::new(),
                landing: origin,
            };
            let mut report = AttackReport::new(
                Combatant::Resident(shot.id),
                defender.map_or(Combatant::Player, |d| self.combatant(d)),
                (size * 1000.0) as i32,
                (error * 1000.0) as i32,
            );
            report.source = AttackSource::Projectile;
            report.result = HitResult::Miss;
            report.unseen_attacker = self.attacker_unseen(origin);
            let landing =
                self.fly_monster_shot(None, &flight_shot, path, report, (steps, end), now);
            last_landing = Some(landing);
        }
        let chance = self
            .map
            .catalog()
            .ammo_stats(shot.ammo)
            .map_or(1, |a| a.dont_recover_one_in);
        if pellets == 1
            && !shot.stats.flight.no_recovery
            && shot.stats.explosion.is_none()
            && chance > 1
            && self.combat_state().rolls.below(u64::from(chance)) != 0
        {
            if let Some(landing) = last_landing {
                self.recover_projectile(landing, shot.ammo);
            }
        }
        last_landing
    }

    pub(in crate::world) fn fire_cartridge(
        &mut self,
        index: usize,
        defender: Option<usize>,
        gun: &Firearm,
        round: &Round,
        ordinal: u16,
        now: u64,
    ) {
        let target = defender.map_or(Target::Player, |i| {
            Target::Monster(self.zombies[i].spawn_index)
        });
        self.fire_at(index, target, gun, round, ordinal, now);
    }

    /// Fire one cartridge at any kind of target. Nothing leaves the barrel
    /// once the target is gone.
    pub(in crate::world) fn fire_at(
        &mut self,
        index: usize,
        defender: Target,
        gun: &Firearm,
        round: &Round,
        ordinal: u16,
        now: u64,
    ) {
        self.fire_at_inner(index, defender, gun, round, ordinal, now, false, 0);
    }

    /// Fire a `RETURN_FIRE` blind shot marked as `retaliation` so it cannot
    /// recursively trigger another monster's `RETURN_FIRE`.
    pub(in crate::world) fn fire_retaliation(
        &mut self,
        index: usize,
        defender: Target,
        gun: &Firearm,
        round: &Round,
        now: u64,
        extra_dispersion: u16,
    ) {
        self.fire_at_inner(index, defender, gun, round, 0, now, true, extra_dispersion);
    }

    #[allow(clippy::too_many_arguments)]
    fn fire_at_inner(
        &mut self,
        index: usize,
        defender: Target,
        gun: &Firearm,
        round: &Round,
        ordinal: u16,
        now: u64,
        retaliation: bool,
        extra_dispersion: u16,
    ) {
        let Some(aim) = self.target_square(defender) else {
            return;
        };
        let actor = &self.zombies[index];
        let origin = actor.position;
        let friendly = actor.attitude(self.player) == crate::MonsterAttitude::Friend;
        let size = self.defender_size(defender);
        let weather = self.weather().map_or(0., |w| f64::from(w.ranged_penalty));
        let mut shot_stats = round.shot.clone();
        shot_stats.dispersion = shot_stats.dispersion.saturating_add(extra_dispersion);
        let delta = crate::world::ranged::flight::gun_deviation(
            gun,
            &shot_stats,
            ordinal,
            weather,
            &mut self.combat_state().rolls,
        );
        let distance = f64::from(self.distance_to(origin, aim));
        let error = (2.0 * (1.0 - delta.cos())).sqrt() * distance;
        self.trace_projectile(
            index,
            Shot {
                payload: Payload::Bullet {
                    gun,
                    round,
                    friendly,
                },
                origin,
                aim,
                range: round.shot.range,
                delta,
                error,
                size,
                defender: Some(defender),
                retaliation,
            },
            now,
        );
    }

    fn trace_projectile(&mut self, index: usize, shot: Shot<'_>, now: u64) {
        let kind = shot.special();
        if kind == Some(Acid) {
            let kind = self.zombies[index].kind;
            self.monster_noise(kind, shot.origin, 60, now);
        }
        let mut rolls = self.combat_state().rolls;
        let (steps, end) = shot.squares(self, &mut rolls);
        self.combat_state().rolls = rolls;
        let path = AttackPath {
            gun: match &shot.payload {
                Payload::Bullet { gun, round, .. } => Some(Gunshot {
                    attack: gun.id.clone(),
                    weapon: gun.weapon.clone(),
                    ammo: round.id.clone(),
                }),
                Payload::Resident { label, .. } => Some(label.clone()),
                Payload::Special { .. } => None,
            },
            origin: shot.origin,
            aim: Some(shot.aim),
            path: Vec::new(),
            landing: shot.origin,
        };
        let actor = self.zombies[index].kind;
        let mut report = AttackReport::incoming(
            actor,
            (shot.size * 1000.) as i32,
            (shot.error * 1000.) as i32,
        );
        report.source = AttackSource::Projectile;
        report.result = HitResult::Miss;
        report.retaliation = shot.retaliation;
        report.unseen_attacker = self.attacker_unseen(shot.origin);
        let defender = shot.defender.expect("monster shot target");
        report.defender = self.combatant(defender);
        let mounted = self
            .ridden_animal()
            .is_some_and(|m| defender == Target::Monster(m.spawn_index));
        if let (true, Combatant::Monster(id)) = (mounted, &report.defender) {
            report.aimed_mount = Some(id.clone());
        }
        self.fly_monster_shot(Some(index), &shot, path, report, (steps, end), now);
    }

    /// Carry the projectile along its squares and resolve what it meets.
    fn fly_monster_shot(
        &mut self,
        index: Option<usize>,
        shot: &Shot<'_>,
        mut path: AttackPath,
        mut report: AttackReport,
        (steps, end): (Vec<Point>, Option<Point>),
        now: u64,
    ) -> Point {
        let kind = shot.special();
        let held = self.bound_monsters();
        let mounted = self
            .ridden_animal()
            .is_some_and(|m| shot.defender == Some(Target::Monster(m.spawn_index)));
        // The spray of a boomer is no projectile that loses anything to what
        // it crosses.
        let cover = kind != Some(Boomer) && self.in_wave(gates::COMBAT_COVER_DAMAGE);
        let lined = self.in_wave(COMBAT_LINE_OF_FIRE);
        let is_resident = shot.is_resident();
        // Read before the flight: a blast can move the shooter in the list.
        let side = index.map(|i| self.side_of(&self.zombies[i]));
        let mut energy = match shot.payload {
            Payload::Bullet { round, .. } => Energy::of_shot(&round.shot),
            Payload::Resident { stats, .. } => Energy::of_shot(stats),
            Payload::Special { damage, .. } => Energy::of_units(
                &[DamageUnit {
                    kind: DamageType::Acid,
                    amount: damage,
                    penetration: 0,
                }],
                FlightTags {
                    no_overshoot: true,
                    ..Default::default()
                },
            ),
        };
        let mut reach = Reach::new(steps.len(), energy.tire());
        let mut moving = true;
        let mut before = shot.origin;
        let mut reported = false;
        let friendly = matches!(shot.payload, Payload::Bullet { friendly: true, .. });
        let at_vehicle = matches!(shot.defender, Some(Target::Vehicle { .. }));
        // Vehicles stop every shot, and in earlier campaigns residents do too,
        // but only an aimed one hits them.
        let stopper = matches!(
            shot.defender,
            Some(Target::Resident(_) | Target::Vehicle { .. })
        )
        .then_some(shot.aim);
        let mut contact = None;
        let mut bile = false;
        for (i, p) in steps.into_iter().enumerate() {
            if cover
                && (!reach.covers(i)
                    || !(moving || energy.tags.stream)
                    || self.map.resident(p).is_none())
            {
                break;
            }
            path.path.push(p);
            // The corner of a turned vehicle ends the shot before its square.
            // From the cover rules on one of its two squares is shot first.
            if let Some(walls) = self.vehicle_corner(path.landing, p) {
                if kind == Some(Boomer) && self.environment.is_some() {
                    let wall = walls[self.combat_state().rolls.below(2) as usize];
                    self.place_field_area(FieldKind::Bile, vec![(wall, 3)]);
                }
                if !cover {
                    break;
                }
                let mut rolls = self.combat_state().rolls;
                let wall = walls[rolls.below(2) as usize];
                self.shoot_square(shot.origin, wall, &mut energy, false, &mut rolls);
                self.combat_state().rolls = rolls;
                if energy.total() <= 0.0 {
                    break;
                }
            }
            let solid = self.map.standing_cost(p).is_none() || self.vehicle_obstacle(p);
            if kind == Some(Boomer) && self.environment.is_some() {
                self.place_field_area(FieldKind::Bile, vec![(p, if solid { 3 } else { 1 })]);
            }
            if stopper != Some(p) && (!cover && solid || !lined && self.npc_at(p).is_some()) {
                break;
            }
            before = std::mem::replace(&mut path.landing, p);
            // A deflected friendly shot also stops short of a protected actor.
            if friendly && self.protected_square(p) {
                break;
            }
            if kind == Some(Boomer) && p != shot.aim {
                continue;
            }
            // From the cover rules on a death earlier on the line can leave
            // the aimed square to nobody, or to somebody else.
            let intended = p == shot.aim
                && shot.defender.is_some_and(|defender| {
                    !cover || at_vehicle || self.target_square(defender) == Some(p)
                });
            let creature = if intended {
                let defender = shot.defender.expect("intended target");
                (!(cover && at_vehicle)).then(|| (defender, shot.size, shot.miss()))
            } else {
                let other = match self.target_at(p) {
                    Some(other @ Target::Monster(_)) => Some(other),
                    Some(other @ Target::Player) if is_resident => Some(other),
                    Some(other @ Target::Resident(rid))
                        if is_resident
                            && !matches!(shot.payload, Payload::Resident { shooter, .. } if shooter == rid) =>
                    {
                        Some(other)
                    }
                    Some(other @ Target::Resident(_))
                        if !is_resident
                            && lined
                            && !(friendly && self.spared(shot.origin, p, shot.aim)) =>
                    {
                        Some(other)
                    }
                    _ => None,
                };
                other.map(|other| {
                    let size = self.defender_size(other);
                    let miss = if p == shot.aim {
                        shot.miss()
                    } else {
                        let random = self.combat_state().rolls.uniform();
                        stray_miss(shot.miss(), size, random)
                    };
                    (other, size, miss)
                })
            };
            // BN passes an ally that stands next to the shooter and shoots
            // its square instead.
            let ally = if let Payload::Resident { friends, .. } = shot.payload {
                self.distance_to(shot.origin, p) <= 1 && !intended && friends.contains(&p)
            } else {
                cover
                    && self.distance_to(shot.origin, p) <= 1
                    && matches!(creature, Some((Target::Monster(slot), ..))
                        if self.monster_index(slot)
                            .is_some_and(|i| Some(self.side_of(&self.zombies[i])) == side))
            };
            match creature.filter(|&(_, _, miss)| miss < 1.0 && !ally) {
                Some((mut defender, size, miss)) => {
                    if p == shot.aim
                        && mounted
                        && kind != Some(Boomer)
                        && self
                            .rider_hit_denominator()
                            .is_some_and(|n| self.combat_state().rolls.below(n) == 0)
                    {
                        defender = Target::Player;
                    }
                    // BN's uncanny dodge comes before the ordinary one.
                    if let Target::Monster(slot) = defender {
                        let dodger = self.monster_index(slot);
                        if dodger.is_some_and(|i| self.uncanny_dodge(i, now)) {
                            if p == shot.aim {
                                report.defender = self.combatant(defender);
                                report.attack_roll = (1000. * size) as i32;
                                report.dodge_roll = (1000. * miss * size) as i32;
                                report.result = HitResult::Dodge;
                            }
                            continue;
                        }
                    }
                    let dodge = self.projectile_dodge(defender, now);
                    let person = lined && matches!(defender, Target::Resident(_));
                    let rng = &mut self.combat_state().rolls;
                    let total = if kind == Some(Boomer) {
                        if rng.below(11) > dodge as u64 || rng.below((dodge as u64).max(1)) == 0 {
                            0.0
                        } else {
                            1.0
                        }
                    } else if person {
                        miss + dodge_share(person_avoid(dodge), shot.speed(), rng)
                    } else {
                        miss + partial_dodge(dodge, shot.speed(), rng)
                    };
                    if total >= 1.0 && p != shot.aim {
                        continue;
                    }
                    bile |= kind == Some(Boomer) && defender == Target::Player;
                    report.defender = self.combatant(defender);
                    report.attack_roll = (1000. * size) as i32;
                    report.dodge_roll = (1000. * total * size) as i32;
                    if total >= 1.0 {
                        report.result = HitResult::Dodge;
                        continue;
                    }
                    if !cover {
                        report.result = HitResult::Hit;
                        contact = Some((defender, total));
                        break;
                    }
                    let mut hit = report.clone();
                    hit.result = HitResult::Hit;
                    hit.trajectory = Some(path.clone());
                    let base = match shot.payload {
                        Payload::Bullet { round, .. } => Some(energy.shot(&round.shot)),
                        Payload::Resident { stats, .. } => Some(energy.shot(stats)),
                        Payload::Special { .. } => None,
                    };
                    let left = Some((base, energy.units()));
                    let passed = self.projectile_contact(shot, hit, defender, total, now, left);
                    reported = true;
                    let Some(passed) = passed else {
                        break;
                    };
                    energy.through_body(passed.before, passed.passed);
                    moving = energy.total() > 0.0 && !energy.tags.stops;
                    reach.tired(&mut energy);
                    continue;
                }
                None if !cover => {
                    // A shot that misses a blocking car ends at it all the same.
                    if solid && creature.is_some() {
                        path.landing = before;
                        break;
                    }
                    continue;
                }
                None => {}
            }
            let total = energy.total();
            let mut rolls = self.combat_state().rolls;
            let aimed = Some(p) == end;
            let met = self.shoot_square(shot.origin, p, &mut energy, aimed, &mut rolls);
            self.combat_state().rolls = rolls;
            if let (true, true, Some(part)) = (at_vehicle, p == shot.aim, met.part) {
                // The one blow at the mount is the report of the hit.
                let mut hit = report.clone();
                hit.result = HitResult::Hit;
                hit.damage.push(DamageReport {
                    kind: part.kind,
                    raw: part.amount,
                    blocked: part.amount - part.lost,
                    dealt: part.lost,
                    flared: crate::world::Flared::None,
                });
                hit.trajectory = Some(path.clone());
                let seen_vehicle = !self.faction_fights()
                    || (!self.asleep()
                        && (!self.attacker_unseen(shot.origin) || !self.attacker_unseen(p)));
                if seen_vehicle {
                    self.record_blow(hit);
                }
                reported = true;
            }
            let left = energy.total();
            moving = left > 0.0 || energy.tags.no_damage && !self.shot_solid(p);
            if left < total {
                reach.tired(&mut energy);
            }
            if !moving && self.shot_solid(p) && !self.shot_thin(p) {
                break;
            }
        }
        if cover && path.landing != shot.origin && self.shot_solid(path.landing) {
            path.landing = before;
        }
        let landing = path.landing;
        if !reported {
            report.trajectory = Some(path);
            let other_target = !mounted && shot.defender != Some(Target::Player);
            let witnessed = if is_resident {
                !self.asleep() && !self.attacker_unseen(shot.origin)
            } else if self.faction_fights() && other_target {
                !self.asleep()
                    && (!self.attacker_unseen(shot.origin) || !self.attacker_unseen(landing))
            } else {
                true
            };
            if let Some((defender, error)) = contact {
                self.projectile_contact(shot, report, defender, error, now, None);
            } else if witnessed && (!is_resident || shot.defender.is_some()) {
                self.record_blow(report);
            }
        }
        // BN calls on_dodge after the bile, whether it lands or not.
        if let (true, Some(index)) = (bile, index) {
            self.dodge_bile(index, now);
        }
        if kind == Some(Acid) && self.hazard_fields_enabled() {
            self.acid_splash(landing);
        }
        self.finish_gun_payload(shot, landing, held);
        landing
    }

    /// Deliver a hit. From the cover rules on `now_left` is what the
    /// projectile still carries after what it crossed: its cartridge and
    /// damage. Returns what the body let through.
    fn projectile_contact(
        &mut self,
        shot: &Shot<'_>,
        mut report: AttackReport,
        defender: Target,
        error: f64,
        now: u64,
        now_left: Option<(Option<crate::ShotStats>, Vec<DamageUnit>)>,
    ) -> Option<Passed> {
        let kind = shot.special();
        if defender == Target::Player && self.uncanny_evade(now) {
            report.result = HitResult::Dodge;
            self.combat_state().record(report);
            return None;
        }
        if kind == Some(Boomer) {
            if defender == Target::Player && self.combat_effects_enabled() {
                self.inflict(CombatCondition::Blinded, now, 12);
            }
            let witnessed = !self.faction_fights()
                || !matches!(report.attacker, Combatant::Monster(_))
                || matches!(defender, Target::Player)
                || report.aimed_mount.is_some()
                || (!self.asleep()
                    && (!report.unseen_attacker
                        || self
                            .target_square(defender)
                            .is_some_and(|p| !self.attacker_unseen(p))));
            if witnessed {
                self.combat_state().record(report);
            }
            return None;
        }
        let (left_shot, left_units) = match &now_left {
            Some((shot, units)) => (shot.as_ref(), Some(units)),
            None => (None, None),
        };
        let (mut units, cartridge, no_crits, resident_by) = match shot.payload {
            Payload::Bullet { gun, round, .. } => {
                let cartridge = left_shot.unwrap_or(&round.shot);
                (
                    cartridge.damage.clone(),
                    Some(cartridge),
                    gun.no_crits,
                    None,
                )
            }
            Payload::Resident {
                stats,
                no_crits,
                shooter,
                by,
                ..
            } => {
                let cartridge = left_shot.unwrap_or(stats);
                (
                    cartridge.damage.clone(),
                    Some(cartridge),
                    no_crits,
                    Some((shooter, by)),
                )
            }
            Payload::Special { damage, .. } => {
                let amount = left_units.map_or(damage, |u| u.first().map_or(0, |u| u.amount));
                (
                    vec![DamageUnit {
                        kind: DamageType::Acid,
                        amount,
                        penetration: 0,
                    }],
                    None,
                    false,
                    None,
                )
            }
        };
        // BN keeps the part and the critical hit, and changes the factor only.
        let flat = cartridge.is_some_and(|c| c.flight.flat) && self.in_wave(COMBAT_FLAT_SHOTS);
        let (part, scale, critical) = if let Some((_, by)) = resident_by {
            let build = match defender {
                Target::Monster(slot) => self.monster_index(slot).map_or_else(Build::person, |i| {
                    let m = &self.zombies[i];
                    Build::from_flags(|f| m.has_monster_flag(f))
                }),
                _ => Build::person(),
            };
            let g = grade(error, &by, &build, &mut self.combat_state().rolls);
            let mut scale = if flat { 1.0 } else { g.severity };
            if g.graze {
                for unit in &mut units {
                    unit.amount = (f64::from(unit.amount) * scale).round() as u16;
                }
                scale = 1.0;
            }
            (g.part, scale, g.critical)
        } else {
            let rules = WoundRules {
                flat: kind == Some(AcidAccurate) || flat,
                critical: cartridge.is_some(),
                no_crits,
                cap_all_limbs: matches!(defender, Target::Resident(_))
                    && self.in_wave(COMBAT_LINE_OF_FIRE),
            };
            let w = wound(error, rules, &mut units, &mut self.combat_state().rolls);
            (w.part, w.scale, w.critical)
        };
        if critical {
            report.result = HitResult::Critical;
        }
        let impact = Impact {
            units: &units,
            scale,
            shot: cartridge,
        };
        let slot = match defender {
            Target::Player => None,
            Target::Monster(slot) => Some(slot),
            Target::Resident(id) => {
                report.part = Some(part);
                let tags = cartridge.map(|c| c.flight.disabling).unwrap_or_default();
                let lost = self.hit_resident(id, report, impact);
                let passed = self.last_passed();
                self.disable_resident(id, tags, part, lost, critical);
                return passed;
            }
            Target::Vehicle { id, part } => {
                self.hit_vehicle(id, part, report, impact);
                return None;
            }
        };
        if let Some(slot) = slot {
            let i = self.monster_index(slot).expect("struck monster");
            if let Some((shooter, _)) = resident_by {
                self.monster_hit_units(i, &mut report, impact);
                let passed = Passed::of(&report.damage);
                let damage = report.impact_damage();
                report.cap_damage(self.zombies[i].hp);
                let witnessed = !self.asleep() && !self.attacker_unseen(shot.origin);
                self.resident_hits_monster(shooter, i, report, damage, witnessed);
                return Some(passed);
            }
            let hp = self.zombies[i].hp;
            let origin = (!report.retaliation)
                .then(|| {
                    super::reactions::HitOrigin::from_attacker(
                        self,
                        &report.attacker,
                        report.trajectory.as_ref().map(|t| t.origin),
                    )
                })
                .flatten();
            let passed = self.resolve_creature_damage(i, report, impact);
            let dealt = if let Some(m) = self.zombies.get_mut(i).filter(|m| m.spawn_index == slot) {
                let dealt = u32::from(hp.saturating_sub(m.hp));
                if kind == Some(SpitSap) && dealt > 0 {
                    let duration = u64::from(dealt) * u64::from(MOVES_PER_TURN);
                    m.timers.sap_until = m
                        .sap_until()
                        .max(now)
                        .saturating_add(duration)
                        .min(now.saturating_add(1800 * u64::from(MOVES_PER_TURN)));
                }
                dealt
            } else {
                0
            };
            if let Some(origin) = origin {
                self.monster_hit_reaction(slot, origin, dealt, true, now);
            }
            if let Payload::Bullet { round, .. } = shot.payload {
                if self.in_wave(gates::COMBAT_GUN_PAYLOADS)
                    && self.in_wave(gates::COMBAT_DISABLING_AMMO)
                    && self.in_wave(gates::COMBAT_CONDITIONS)
                    && round.shot.flight.disabling.any()
                    && self.monster_index(slot).is_some()
                {
                    let drop = self.round_drop(round);
                    let mut effects = round.shot.flight.disabling.ids();
                    if drop.is_none() {
                        effects.remove("TANGLE");
                    }
                    let applied = self.apply_disabling_ammo_effects(
                        slot,
                        crate::DisablingAmmoHit {
                            effects: &effects,
                            damage_dealt: dealt,
                            critical,
                            head_shot: part == BodyPart::Head,
                            drop_item: drop.as_deref(),
                        },
                    );
                    debug_assert!(applied.is_ok(), "{applied:?}");
                }
            }
            return Some(passed);
        }
        let buffs = self.martial_bonuses(self.weapon(), now);
        let guard = self.incoming_guard(now, part, impact.units, &buffs, true);
        let part = guard.target(part);
        let previous = self.damage_taken;
        let tags = cartridge.map(|c| c.flight.disabling).unwrap_or_default();
        self.resolve_impact(report, part, impact, false, None, guard);
        let dealt = self.damage_taken.saturating_sub(previous);
        self.disable_survivor(tags, part, dealt, critical);
        if kind == Some(SpitSap) {
            let protection = self
                .worn_armor_ids()
                .filter_map(|id| {
                    let item = self.instance(id)?.kind;
                    self.armor_stats(item)?.covers(part).then_some(())?;
                    Some(
                        self.armor_profile(item)?
                            .environmental_protection(self.armor_damage(id).unwrap_or(0)),
                    )
                })
                .fold(0u16, u16::saturating_add);
            if dealt > protection {
                self.inflict(CombatCondition::Sapped, now, dealt - protection);
            }
        } else if kind == Some(AcidAccurate) && part == BodyPart::Head {
            let eyes = self.environmental_protection().map_or(0, |p| p.eyes);
            let duration = if dealt > eyes {
                3 + self.combat_state().rolls.below(8)
            } else {
                1 + self.combat_state().rolls.below(3)
            };
            self.inflict(CombatCondition::Blinded, now, duration as u16);
        }
        self.last_passed()
    }

    /// What armor let through of the blow that was recorded last. Only for a
    /// survivor or a resident, whose hit records nothing after itself.
    pub(in crate::world) fn last_passed(&mut self) -> Option<Passed> {
        let report = self.combat_state().report.as_ref()?;
        Some(Passed::of(&report.attacks.last()?.damage))
    }

    /// Whose side a monster is on, BN `monster::attitude_to`: the friends of
    /// the survivor together, else one faction. None for no known faction,
    /// which only matches the same kind.
    fn side_of(&self, m: &crate::Monster<'_>) -> (bool, String) {
        if m.attitude(self.player) == crate::MonsterAttitude::Friend {
            return (true, String::new());
        }
        let faction = m
            .definition
            .map(|d| d.default_faction.clone())
            .filter(|f| !f.is_empty());
        (false, faction.unwrap_or_else(|| m.kind.id().to_owned()))
    }

    fn acid_splash(&mut self, center: Point) {
        let mut fields = vec![];
        let mut rng = self.combat_state().rolls;
        for p in crate::world::senses::square(&self.map, center, 3) {
            if self.map.standing_cost(p).is_none()
                || !p
                    .line_to(center)
                    .all(|q| self.map.standing_cost(q).is_some() && !self.vehicle_obstacle(q))
            {
                continue;
            }
            let mut one_in = |n: u16| n < 2 || rng.below(u64::from(n)) == 0;
            if one_in(p.y.abs_diff(center.y)) && one_in(p.x.abs_diff(center.x)) {
                fields.push((p, 2));
            }
        }
        self.combat_state().rolls = rng;
        self.place_field_area(FieldKind::Acid, fields);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, Cell, Map, Wave};

    /// Checks which square of a monster round counts as aimed: the end of the
    /// flight, which a wild shot moves away from the aim. The flight is given
    /// by hand with its end past the aim. A table stands on the aim square and
    /// the round penetrates nothing, so it stops there only if it meets the
    /// table. An unaimed round flies over a table in three of four shots.
    #[test]
    fn a_wild_shot_is_not_aimed_at_its_first_aim() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load_with_maps(&root).unwrap().0;
        let [origin, aim, end] = [2, 5, 7].map(|x| Point { x, y: 2 });
        let mut cells = vec![
            Cell {
                terrain: data.terrain("t_dirt").unwrap(),
                furniture: None,
            };
            12 * 5
        ];
        cells[2 * 12 + 5].furniture = data.furniture("f_table");
        let gun = &data.monster_guns().unwrap().for_kind("mon_turret_light")[0];
        let loaded = &gun.rounds[0];
        let mut round = Round {
            id: loaded.id.clone(),
            volume: loaded.volume,
            shot: loaded.shot.clone(),
            payload: loaded.payload,
        };
        round.shot.flight.stops = true;
        let mut over = 0;
        for seed in 0..40 {
            let map = Map::from_cells(&data, 12, 5, cells.clone());
            let mut w = World::new(map, Point { x: 11, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(crate::Survivor::new(&data)).unwrap();
            w.seed_combat(seed);
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w.spawn_monster(origin, "mon_turret_light").unwrap();
            let shot = Shot {
                payload: Payload::Bullet {
                    gun,
                    round: &round,
                    friendly: false,
                },
                origin,
                aim,
                range: 10,
                delta: 0.5,
                error: 10.0,
                size: 1.0,
                defender: Some(Target::Player),
                retaliation: false,
            };
            let path = AttackPath {
                gun: None,
                origin,
                aim: Some(aim),
                path: Vec::new(),
                landing: origin,
            };
            let missed = AttackReport::incoming(w.zombies[0].kind, 1000, 10_000);
            let steps = origin.line_to(end).collect();
            w.enable_monster_tactics().unwrap();
            w.fly_monster_shot(Some(0), &shot, path, missed, (steps, Some(end)), 0);
            let report = w.combat_report().unwrap().attacks.last().unwrap();
            over += u32::from(report.trajectory.as_ref().unwrap().landing.x > aim.x);
        }
        assert!(over > 10, "{over}");
    }

    /// What: an unseen boomer spraying bile onto an unseen monster in
    /// `projectile_contact` records no combat report, while a visible hit does.
    /// Why: fixes `#312` #2 (`projectile.rs:860` bypassed `resolve_creature_damage`).
    /// How: call `projectile_contact` with `Payload::Special { kind: Boomer, damage: 0 }`
    /// and `Target::Monster(prey_slot)` behind an opaque wall vs in open sight.
    #[test]
    fn unseen_boomer_contact_records_no_report() {
        let cat = crate::Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".",
                    "flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#",
                    "flags":["NOITEM"]},
                {"type":"MONSTER","id":"boomer","hp":80,"speed":100,"aggression":100,"morale":100,
                    "vision_day":20,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES"],
                    "special_attacks":[["BOOMER",1]]},
                {"type":"MONSTER","id":"prey","hp":80,"speed":100,"aggression":-5,"morale":100,
                    "vision_day":20,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES"]}
            ])
            .to_string(),
        )
        .unwrap();
        let build = |wall: bool| {
            let mut rows = vec![".".repeat(12); 5];
            if wall {
                for row in &mut rows {
                    row.replace_range(4..5, "#");
                }
            }
            let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
                "rows": rows,
                "fill_ter": "t_dirt",
                "terrain": { ".": "t_dirt", "#": "t_wall" }
            }))
            .unwrap();
            let mut w = World::new(spec.build(&cat).unwrap(), Point { x: 1, y: 2 }).unwrap();
            w.enable_wave(crate::Wave::CURRENT).unwrap();
            w.set_survivor(crate::Survivor::new(&cat)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_ranged().unwrap();
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
            w.enable_combat_effects().unwrap();
            w.enable_lifecycle(42).unwrap();
            w.seed_combat(42);
            w.spawn_monster(Point { x: 6, y: 2 }, "boomer").unwrap();
            w.spawn_monster(Point { x: 7, y: 2 }, "prey").unwrap();
            let shot = Shot {
                payload: Payload::Special {
                    kind: Boomer,
                    damage: 0,
                },
                origin: Point { x: 6, y: 2 },
                aim: Point { x: 7, y: 2 },
                range: 3,
                delta: 0.0,
                error: 0.0,
                size: 1.0,
                defender: Some(Target::Monster(1)),
                retaliation: false,
            };
            let mut report = AttackReport::incoming(w.zombies[0].kind, 1000, 0);
            report.source = AttackSource::Projectile;
            report.result = HitResult::Hit;
            report.defender = Combatant::Monster("prey".into());
            report.unseen_attacker = w.attacker_unseen(shot.origin);
            (w, shot, report)
        };
        let (mut hidden, shot, report) = build(true);
        assert!(!hidden.can_see(Point { x: 6, y: 2 }) && !hidden.can_see(Point { x: 7, y: 2 }));
        hidden.projectile_contact(&shot, report, Target::Monster(1), 0.0, 0, None);
        assert!(hidden.combat_report().is_none(), "boomer hit leaked");

        let (mut visible, shot, report) = build(false);
        assert!(visible.can_see(Point { x: 6, y: 2 }) && visible.can_see(Point { x: 7, y: 2 }));
        visible.projectile_contact(&shot, report, Target::Monster(1), 0.0, 0, None);
        assert!(visible
            .combat_report()
            .is_some_and(|log| !log.attacks.is_empty()));
    }
}
