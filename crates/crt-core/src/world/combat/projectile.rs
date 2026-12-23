//! A ranged monster aims once. The intended defender keeps that error
//! even when a wild shot crosses the original square on its way elsewhere.

mod payloads;

use super::{
    marksmanship::{location, severity},
    stray_miss, AttackPath, AttackReport, AttackSource, Combatant, Gunshot, HitResult, Impact,
    Random, Target,
};
use crate::catalog::{Firearm, Round};
use crate::gates::COMBAT_LINE_OF_FIRE;
use crate::{
    world::ranged::{
        angle,
        flight::{dodge_share, normal_dispersion, partial_dodge, person_avoid},
    },
    BodyPart, CombatCondition, DamageType, DamageUnit, FieldKind, Point, SpecialAttack, World,
    MOVES_PER_TURN,
};
use SpecialAttack::{Acid, AcidAccurate, Boomer, SpitSap};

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
}

struct Shot<'a> {
    payload: Payload<'a>,
    origin: Point,
    aim: Point,
    range: u16,
    delta: f64,
    error: f64,
    size: f64,
    defender: Target,
}

impl Shot<'_> {
    fn special(&self) -> Option<SpecialAttack> {
        match self.payload {
            Payload::Special { kind, .. } => Some(kind),
            Payload::Bullet { .. } => None,
        }
    }

    fn speed(&self) -> u16 {
        match self.payload {
            Payload::Special { .. } => 10,
            Payload::Bullet { round, .. } => round.shot.speed,
        }
    }

    fn miss(&self) -> f64 {
        (self.error / self.size).min(1.0)
    }

    fn squares(&self, w: &World<'_>, rng: &mut Random) -> Vec<Point> {
        let distance = w.distance_to(self.origin, self.aim);
        let extend = !matches!(self.special(), Some(Acid | Boomer));
        let mut path = Vec::new();
        if self.error < 1.0 {
            path.extend(self.origin.line_to(self.aim));
            if extend {
                // Continue along the same line. Computing a new endpoint
                // from a circular radius can turn a square-distance shot
                // back toward the shooter or bend it at the map edge.
                let dx = self.aim.x as i32 - self.origin.x as i32;
                let dy = self.aim.y as i32 - self.origin.y as i32;
                let mut repetition = 1;
                'ray: while path.len() < usize::from(self.range) {
                    for p in self.origin.line_to(self.aim) {
                        let x = i32::from(p.x) + dx * repetition;
                        let y = i32::from(p.y) + dy * repetition;
                        if !(0..i32::from(w.map.width())).contains(&x)
                            || !(0..i32::from(w.map.height())).contains(&y)
                        {
                            break 'ray;
                        }
                        let q = Point {
                            x: x as u16,
                            y: y as u16,
                        };
                        if w.distance_to(self.origin, q) > self.range {
                            break 'ray;
                        }
                        path.push(q);
                    }
                    repetition += 1;
                }
            }
            return path;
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
            return self.origin.line_to(self.aim).take(1).collect();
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
        path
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
            defender,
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
        let Some(aim) = self.target_square(defender) else {
            return;
        };
        let actor = &self.zombies[index];
        let origin = actor.position;
        let friendly = actor.attitude(self.player) == crate::MonsterAttitude::Friend;
        let size = self.defender_size(defender);
        let weather = self.weather().map_or(0., |w| f64::from(w.ranged_penalty));
        let delta = crate::world::ranged::flight::gun_deviation(
            gun,
            &round.shot,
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
                defender,
            },
            now,
        );
    }

    fn trace_projectile(&mut self, index: usize, shot: Shot<'_>, now: u64) {
        let kind = shot.special();
        if kind == Some(Acid) {
            self.noise(shot.origin, 60, now);
        }
        let mut rolls = self.combat_state().rolls;
        let steps = shot.squares(self, &mut rolls);
        self.combat_state().rolls = rolls;
        let mut path = AttackPath {
            gun: match shot.payload {
                Payload::Bullet { gun, round, .. } => Some(Gunshot {
                    attack: gun.id.clone(),
                    weapon: gun.weapon.clone(),
                    ammo: round.id.clone(),
                }),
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
        report.unseen_attacker = self.attacker_unseen(shot.origin);
        report.defender = self.combatant(shot.defender);
        let mounted = self
            .ridden_animal()
            .is_some_and(|m| shot.defender == Target::Monster(m.spawn_index));
        if let (true, Combatant::Monster(id)) = (mounted, &report.defender) {
            report.aimed_mount = Some(id.clone());
        }
        // Vehicles stop every shot, and in earlier campaigns residents do too,
        // but only an aimed one hits them.
        let lined = self.in_wave(COMBAT_LINE_OF_FIRE);
        let stopper = matches!(shot.defender, Target::Resident(_) | Target::Vehicle { .. })
            .then_some(shot.aim);
        let mut contact = None;
        let mut bile = false;
        for p in steps {
            path.path.push(p);
            // The corner of a turned vehicle ends the shot before its square.
            if let Some(walls) = self.vehicle_corner(path.landing, p) {
                if kind == Some(Boomer) && self.environment.is_some() {
                    let wall = walls[self.combat_state().rolls.below(2) as usize];
                    self.place_field_area(FieldKind::Bile, vec![(wall, 3)]);
                }
                break;
            }
            let solid = self.map.standing_cost(p).is_none() || self.vehicle_obstacle(p);
            if kind == Some(Boomer) && self.environment.is_some() {
                self.place_field_area(FieldKind::Bile, vec![(p, if solid { 3 } else { 1 })]);
            }
            if stopper != Some(p) && (solid || !lined && self.npc_at(p).is_some()) {
                break;
            }
            let before = std::mem::replace(&mut path.landing, p);
            // A deflected friendly shot also stops short of a protected actor.
            if matches!(shot.payload, Payload::Bullet { friendly: true, .. })
                && self.protected_square(p)
            {
                break;
            }
            if kind == Some(Boomer) && p != shot.aim {
                continue;
            }
            let (mut defender, size, miss) = if p == shot.aim {
                (shot.defender, shot.size, shot.miss())
            } else {
                let friendly = matches!(shot.payload, Payload::Bullet { friendly: true, .. });
                let other = match self.target_at(p) {
                    Some(other @ Target::Monster(_)) => other,
                    Some(other @ Target::Resident(_))
                        if lined && !(friendly && self.spared(shot.origin, p, shot.aim)) =>
                    {
                        other
                    }
                    _ => continue,
                };
                let size = self.defender_size(other);
                let random = self.combat_state().rolls.uniform();
                (other, size, stray_miss(shot.miss(), size, random))
            };
            if miss >= 1.0 {
                // A shot that misses a blocking car ends at it all the same.
                if solid {
                    path.landing = before;
                    break;
                }
                continue;
            }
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
            report.result = HitResult::Hit;
            contact = Some((defender, total));
            break;
        }
        let landing = path.landing;
        report.trajectory = Some(path);
        if let Some((defender, error)) = contact {
            self.projectile_contact(&shot, report, defender, error, now);
        } else {
            self.record_blow(report);
        }
        // BN calls on_dodge after the bile, whether it lands or not.
        if bile {
            self.dodge_bile(index, now);
        }
        if kind == Some(Acid) && self.hazard_fields_enabled() {
            self.acid_splash(landing);
        }
    }

    fn projectile_contact(
        &mut self,
        shot: &Shot<'_>,
        mut report: AttackReport,
        defender: Target,
        error: f64,
        now: u64,
    ) {
        let kind = shot.special();
        if kind == Some(Boomer) {
            if defender == Target::Player && self.combat_effects_enabled() {
                self.inflict(CombatCondition::Blinded, now, 12);
            }
            self.combat_state().record(report);
            return;
        }
        let (mut units, cartridge, no_crits) = match shot.payload {
            Payload::Bullet { gun, round, .. } => {
                (round.shot.damage.clone(), Some(&round.shot), gun.no_crits)
            }
            Payload::Special { damage, .. } => (
                vec![DamageUnit {
                    kind: DamageType::Acid,
                    amount: damage,
                    penetration: 0,
                }],
                None,
                false,
            ),
        };
        let rules = WoundRules {
            flat: kind == Some(AcidAccurate),
            critical: cartridge.is_some(),
            no_crits,
            cap_all_limbs: matches!(defender, Target::Resident(_))
                && self.in_wave(COMBAT_LINE_OF_FIRE),
        };
        let Wound {
            part,
            scale,
            critical,
        } = wound(error, rules, &mut units, &mut self.combat_state().rolls);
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
                self.hit_resident(id, report, impact);
                return;
            }
            Target::Vehicle { id, part } => return self.hit_vehicle(id, part, report, impact),
        };
        if let Some(slot) = slot {
            let i = self.monster_index(slot).expect("struck monster");
            let hp = self.zombies[i].hp;
            self.resolve_creature_damage(i, report, impact);
            if kind == Some(SpitSap) {
                if let Some(m) = self
                    .zombies
                    .get_mut(i)
                    .filter(|m| m.spawn_index == slot && m.hp < hp)
                {
                    let duration = u64::from(hp - m.hp) * u64::from(MOVES_PER_TURN);
                    m.timers.sap_until = m
                        .sap_until()
                        .max(now)
                        .saturating_add(duration)
                        .min(now.saturating_add(1800 * u64::from(MOVES_PER_TURN)));
                }
            }
            return;
        }
        let buffs = self.martial_bonuses(self.weapon(), now);
        let guard = self.incoming_guard(now, part, impact.units, &buffs, true);
        let part = guard.target(part);
        let previous = self.damage_taken;
        self.resolve_impact(report, part, impact, false, None, guard);
        let dealt = self.damage_taken.saturating_sub(previous);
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
