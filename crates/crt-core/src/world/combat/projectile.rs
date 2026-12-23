//! A ranged monster aims once. The intended defender keeps that error
//! even when a wild shot crosses the original square on its way elsewhere.

mod payloads;

use super::{
    line_beyond, AttackPath, AttackReport, AttackSource, Combatant, DamageReport, Gunshot,
    HitResult, Impact, Passed, Random, Reach, Target,
};
use crate::catalog::{Energy, Firearm, FlightTags, Round};
use crate::{
    world::gates,
    world::ranged::{
        angle,
        flight::{normal_dispersion, partial_dodge},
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

/// Creature::deal_projectile_attack uses a wide hit-location variance
/// for non-character shooters. Accuracy also limits grazing damage.
fn hit_location(error: f64, rng: &mut Random) -> BodyPart {
    let hit = (error + rng.uniform() * 1.8 - 0.9).abs();
    if hit <= 0.1 {
        return BodyPart::Head;
    }
    if hit <= 0.2
        || (if hit <= 0.5 {
            rng.below(5) != 0
        } else if hit <= 0.8 {
            rng.below(2) == 0
        } else {
            rng.below(5) == 0
        })
    {
        return BodyPart::Torso;
    }
    [
        BodyPart::LegL,
        BodyPart::LegR,
        BodyPart::ArmL,
        BodyPart::ArmR,
    ][rng.below(4) as usize]
}

fn severity(error: f64) -> f64 {
    if error > 0.8 {
        (4.0 * (1.0 - error)).max(0.01)
    } else if error > 0.5 {
        1.6 - error
    } else if error > 0.2 {
        1.766 - error * 4.0 / 3.0
    } else {
        1.5
    }
}

impl World<'_> {
    pub(in crate::world) fn traces_monster_projectile(&self, kind: SpecialAttack) -> bool {
        self.native_companion_actions_enabled()
            && (kind.companion_projectile() || self.is_riding() && matches!(kind, Acid | Boomer))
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

    fn projectile_dodge(&mut self, defender: Target, now: u64) -> f32 {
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
                    .map_or(0.0, |d| m.trained_dodge(d.combat.dodge))
            }
            // Residents have no dodge value yet, in melee as well.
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
        let (steps, end) = shot.squares(self, &mut rolls);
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
        // The spray of a boomer goes on as before: it is no projectile that
        // loses anything to what it crosses.
        if kind != Some(Boomer) && self.in_wave(gates::COMBAT_COVER_DAMAGE) {
            self.fly_monster_shot(index, &shot, path, report, (steps, end), now);
            return;
        }
        // Residents and vehicles stop every shot, but only an aimed one hits them.
        let stopper = matches!(shot.defender, Target::Resident(_) | Target::Vehicle { .. })
            .then_some(shot.aim);
        let mut contact = None;
        for p in steps {
            path.path.push(p);
            let solid = self.map.standing_cost(p).is_none() || self.vehicle_obstacle(p);
            if kind == Some(Boomer) && self.environment.is_some() {
                self.place_field_area(FieldKind::Bile, vec![(p, if solid { 3 } else { 1 })]);
            }
            if stopper != Some(p) && (solid || self.npc_at(p).is_some()) {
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
            } else if let Some(other @ Target::Monster(_)) = self.target_at(p) {
                let size = self.defender_size(other);
                let random = self.combat_state().rolls.uniform();
                let miss = ((0.1 + random * (1.4 - shot.miss())) / size).max(0.4);
                (other, size, miss)
            } else {
                continue;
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
            let dodge = self.projectile_dodge(defender, now);
            let rng = &mut self.combat_state().rolls;
            let total = if kind == Some(Boomer) {
                if rng.below(11) > dodge as u64 || rng.below((dodge as u64).max(1)) == 0 {
                    0.0
                } else {
                    1.0
                }
            } else {
                miss + partial_dodge(dodge, shot.speed(), rng)
            };
            if total >= 1.0 && p != shot.aim {
                continue;
            }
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
            let left = (None, Vec::new());
            self.projectile_contact(&shot, report, defender, error, now, left);
        } else {
            self.record_blow(report);
        }
        if kind == Some(Acid) && self.hazard_fields_enabled() {
            self.acid_splash(landing);
        }
    }

    /// The flight of a monster's projectile from the cover rules on: each
    /// square takes what it takes, and every body on the way is reported.
    fn fly_monster_shot(
        &mut self,
        index: usize,
        shot: &Shot<'_>,
        mut path: AttackPath,
        missed: AttackReport,
        (steps, end): (Vec<Point>, Option<Point>),
        now: u64,
    ) {
        let kind = shot.special();
        // Read before the flight: a blast can move the shooter in the list.
        let side = self.side_of(&self.zombies[index]);
        let mut energy = match shot.payload {
            Payload::Bullet { round, .. } => Energy::of_shot(&round.shot),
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
        let mut report = missed.clone();
        let mut reported = false;
        let mut before = shot.origin;
        let mut reach = Reach::new(steps.len(), energy.tire());
        let mut moving = true;
        let at_vehicle = matches!(shot.defender, Target::Vehicle { .. });
        for (i, p) in steps.into_iter().enumerate() {
            if !reach.covers(i) || !(moving || energy.tags.stream) || self.map.resident(p).is_none()
            {
                break;
            }
            path.path.push(p);
            // Residents stop every shot, but only an aimed one hits them.
            let resident = self.npc_at(p).is_some();
            if resident && !(matches!(shot.defender, Target::Resident(_)) && p == shot.aim) {
                break;
            }
            before = std::mem::replace(&mut path.landing, p);
            // A deflected friendly shot also stops short of a protected actor.
            if matches!(shot.payload, Payload::Bullet { friendly: true, .. })
                && self.protected_square(p)
            {
                break;
            }
            // A death earlier on the line can leave the aimed square to
            // nobody, or to another monster.
            let intended = p == shot.aim && self.target_square(shot.defender) == Some(p);
            let creature = if p == shot.aim && (at_vehicle || intended) {
                (!at_vehicle).then(|| (shot.defender, shot.size, shot.miss()))
            } else if p == shot.aim {
                match self.target_at(p) {
                    Some(other @ Target::Monster(_)) => {
                        Some((other, self.defender_size(other), shot.miss()))
                    }
                    _ => None,
                }
            } else if let Some(other @ Target::Monster(_)) = self.target_at(p) {
                let size = self.defender_size(other);
                let random = self.combat_state().rolls.uniform();
                let miss = ((0.1 + random * (1.4 - shot.miss())) / size).max(0.4);
                Some((other, size, miss))
            } else {
                None
            };
            // BN passes an ally that stands next to the shooter and shoots
            // its square instead.
            let beside = self.distance_to(shot.origin, p) <= 1;
            let creature = creature.filter(|&(who, _, miss)| {
                let ally = matches!(who, Target::Monster(slot)
                    if beside && self.monster_index(slot)
                        .is_some_and(|i| self.side_of(&self.zombies[i]) == side));
                miss < 1.0 && !ally
            });
            if let Some((mut defender, size, miss)) = creature {
                if p == shot.aim
                    && report.aimed_mount.is_some()
                    && self
                        .rider_hit_denominator()
                        .is_some_and(|n| self.combat_state().rolls.below(n) == 0)
                {
                    defender = Target::Player;
                }
                let dodge = self.projectile_dodge(defender, now);
                let total =
                    miss + partial_dodge(dodge, shot.speed(), &mut self.combat_state().rolls);
                let dodged = total >= 1.0;
                if !dodged || p == shot.aim {
                    report.defender = self.combatant(defender);
                    report.attack_roll = (1000. * size) as i32;
                    report.dodge_roll = (1000. * total * size) as i32;
                }
                if dodged {
                    if p == shot.aim {
                        report.result = HitResult::Dodge;
                    }
                } else {
                    let mut hit = report.clone();
                    hit.result = HitResult::Hit;
                    hit.trajectory = Some(path.clone());
                    let base = match shot.payload {
                        Payload::Bullet { round, .. } => Some(energy.shot(&round.shot)),
                        Payload::Special { .. } => None,
                    };
                    let units = energy.units();
                    let passed =
                        self.projectile_contact(shot, hit, defender, total, now, (base, units));
                    reported = true;
                    let Some(passed) = passed else {
                        break;
                    };
                    energy.through_body(passed.scale, passed.passed);
                    moving = energy.total() > 0.0 && !energy.tags.stops;
                    reach.tired(&mut energy);
                }
                continue;
            }
            let total = energy.total();
            let mut rolls = self.combat_state().rolls;
            let aimed = Some(p) == end;
            let met = self.shoot_square(shot.origin, p, &mut energy, aimed, &mut rolls);
            self.combat_state().rolls = rolls;
            if let (Target::Vehicle { .. }, true, Some(part)) =
                (shot.defender, p == shot.aim, met.part)
            {
                // The one blow at the mount is the report of the hit.
                let mut hit = report.clone();
                hit.result = HitResult::Hit;
                hit.damage.push(DamageReport {
                    kind: part.kind,
                    raw: part.amount,
                    blocked: part.amount - part.lost,
                    dealt: part.lost,
                });
                hit.trajectory = Some(path.clone());
                self.record_blow(hit);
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
        if path.landing != shot.origin && self.shot_solid(path.landing) {
            path.landing = before;
        }
        let landing = path.landing;
        if !reported {
            report.trajectory = Some(path);
            self.record_blow(report);
        }
        if kind == Some(Acid) && self.hazard_fields_enabled() {
            self.acid_splash(landing);
        }
    }

    /// Deliver a hit. `now_left` is what a projectile still carries after what
    /// it crossed: its cartridge and damage. Returns what the body let through.
    fn projectile_contact(
        &mut self,
        shot: &Shot<'_>,
        mut report: AttackReport,
        defender: Target,
        error: f64,
        now: u64,
        now_left: (Option<crate::ShotStats>, Vec<DamageUnit>),
    ) -> Option<Passed> {
        let kind = shot.special();
        if kind == Some(Boomer) {
            if defender == Target::Player && self.combat_effects_enabled() {
                self.inflict(CombatCondition::Blinded, now, 12);
            }
            self.combat_state().record(report);
            return None;
        }
        let part = hit_location(error, &mut self.combat_state().rolls);
        let mut scale = severity(error);
        let cover = self.in_wave(gates::COMBAT_COVER_DAMAGE);
        let (left_shot, left_units) = now_left;
        let (mut units, cartridge) = match shot.payload {
            Payload::Bullet { gun, round, .. } => {
                if gun.no_crits {
                    // The 9 mm FMJ captures deal 30–31. Round 28 × 1.1
                    // once after armor, without a random rounding draw.
                    scale = scale.min(1.1);
                } else if error <= 0.1 {
                    report.result = HitResult::Critical;
                }
                let cartridge = left_shot.as_ref().unwrap_or(&round.shot);
                (cartridge.damage.clone(), Some(cartridge))
            }
            Payload::Special { damage, .. } => {
                if kind == Some(AcidAccurate) {
                    scale = 1.0;
                }
                let amount = if cover {
                    left_units.first().map_or(0, |u| u.amount)
                } else {
                    damage
                };
                (
                    vec![DamageUnit {
                        kind: DamageType::Acid,
                        amount,
                        penetration: 0,
                    }],
                    None,
                )
            }
        };
        if report.result != HitResult::Critical && !matches!(part, BodyPart::Head | BodyPart::Torso)
        {
            scale = scale.min(1.25);
        }
        let grade = scale as f32;
        if error > 0.8 {
            for unit in &mut units {
                unit.amount = (f64::from(unit.amount) * scale).round() as u16;
            }
            scale = 1.0;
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
                return self.last_passed(grade);
            }
            Target::Vehicle { id, part } => {
                self.hit_vehicle(id, part, report, impact);
                return None;
            }
        };
        if let Some(slot) = slot {
            let i = self.monster_index(slot).expect("struck monster");
            let hp = self.zombies[i].hp;
            let passed = self.resolve_creature_damage(i, report, impact);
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
            return Some(Passed {
                scale: grade,
                passed,
            });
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
        self.last_passed(grade)
    }

    /// What armor let through of the blow that was recorded last. Only for a
    /// survivor or a resident, whose hit records nothing after itself.
    fn last_passed(&mut self, scale: f32) -> Option<Passed> {
        let report = self.combat_state().report.as_ref()?;
        let rows = &report.attacks.last()?.damage;
        Some(Passed {
            scale,
            passed: rows
                .iter()
                .map(|row| u32::from(row.raw.saturating_sub(row.blocked)))
                .sum(),
        })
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
                defender: Target::Player,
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
            w.fly_monster_shot(0, &shot, path, missed, (steps, Some(end)), 0);
            let report = w.combat_report().unwrap().attacks.last().unwrap();
            over += u32::from(report.trajectory.as_ref().unwrap().landing.x > aim.x);
        }
        assert!(over > 10, "{over}");
    }
}
