//! Trace a shot through the local map. The preview never draws random numbers
//! or discloses the location of a monster hidden behind cover.

use super::{angle, Dispersion, RangedReport, MAX_RECOIL};
use crate::{
    catalog::{Energy, FlightTags},
    random::Random,
    world::{
        combat::{line_beyond, CoverHit, Impact, Passed, Reach},
        gates,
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

struct Flight {
    path: Vec<Point>,
    impact: Point,
    landing: Point,
    /// A projectile can pass several dodging creatures before the first hit.
    contacts: Vec<Contact>,
    cover: Option<CoverHit>,
}

/// One projectile under way.
struct Flying<'a> {
    /// The end point that this projectile is shot at.
    target: Point,
    /// The square that the shooter aimed at. A pellet has its own target.
    intended: Point,
    delta: f64,
    wide: bool,
    speed: u16,
    /// The range of a gun. A throw ends at its target.
    range: Option<u16>,
    /// Whether the end point is aimed at, which a thrown item never is.
    aimed: bool,
    /// It carries an item that can stick in a body.
    carries: bool,
    energy: Energy,
    base: Option<&'a ShotStats>,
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

struct Contact {
    actor: usize,
    result: HitResult,
    size: i32,
    error: i32,
}

/// Creature::deal_projectile_attack adds a partial dodge to the normalized
/// miss distance. Fast projectiles ignore adjustments below one percent.
pub(in crate::world) fn partial_dodge(dodge: f32, speed: u16, rolls: &mut Random) -> f64 {
    if dodge == 0. {
        return 0.0;
    }
    let difficulty: u64 = (0..10)
        .map(|_| 1 + rolls.below(u64::from(speed.max(1))))
        .sum();
    let adjustment = f64::from(dodge) * 5.0 / difficulty as f64;
    if adjustment < 0.01 {
        0.0
    } else {
        adjustment.min(1.0)
    }
}

impl World<'_> {
    pub(super) fn obstacle(&self, p: Point) -> bool {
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

    /// Include the first solid obstacle. A transparent window can stop a shot,
    /// and an opaque, walkable square does not necessarily stop one.
    pub fn projectile_path(&self, target: Point) -> Vec<Point> {
        if target == self.player || self.map.at(target).is_none() {
            return Vec::new();
        }
        let mut path = Vec::new();
        for p in self.player.line_to(target) {
            path.push(p);
            if self.obstacle(p) {
                break;
            }
        }
        path
    }

    pub(super) fn blocked_at(&self, target: Point) -> Option<Point> {
        let cover = self.in_wave(gates::COMBAT_COVER_DAMAGE);
        self.player.line_to(target).find(|&p| {
            if cover {
                self.shot_wall_for_sure(p)
            } else {
                self.obstacle(p)
            }
        })
    }

    pub(in crate::world) fn target_size(&self, index: usize, wide: bool) -> f64 {
        let Some(def) = self.monster_definition(self.zombies[index].kind) else {
            return 0.5;
        };
        let rank: usize = match def.combat.size_penalty {
            30 => 1,
            15 => 2,
            0 => 3,
            -10 => 4,
            _ => 5,
        };
        let harder = usize::from(!wide && def.flags.contains("HARDTOSHOOT"));
        [0.05, 0.1, 0.25, 0.5, 0.75, 1.0][rank - harder]
    }

    /// How far off the shot is at the target, and where it goes.
    fn aimed_square(&self, target: Point, delta: f64) -> (f64, Point) {
        let from = self.player;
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
        (error, end)
    }

    /// BN `get_pellet_target`: a point at the distance of the shell target,
    /// somewhere inside the cone.
    fn pellet_square(&self, aim: Point, half: f64, rolls: &mut Random) -> Point {
        let from = self.player;
        if half <= 0.0 {
            return aim;
        }
        let dx = f64::from(aim.x) - f64::from(from.x);
        let dy = f64::from(aim.y) - f64::from(from.y);
        let heading = angle(from, aim) + (2.0 * rolls.uniform() - 1.0) * half;
        let length = dx.hypot(dy).max(1.0);
        let mut whole = |v: f64| v.floor() + f64::from(u8::from(rolls.uniform() < v - v.floor()));
        let x = f64::from(from.x) + whole(length * heading.cos());
        let y = f64::from(from.y) + whole(length * heading.sin());
        let mut point = Point {
            x: (x.max(0.0) as u16).min(self.map.width() - 1),
            y: (y.max(0.0) as u16).min(self.map.height() - 1),
        };
        if point == from {
            point.x = from
                .x
                .saturating_add_signed(dx.signum() as i16 * i16::from(dx != 0.0));
            point.y = from
                .y
                .saturating_add_signed(dy.signum() as i16 * i16::from(dy != 0.0));
        }
        point
    }

    fn flight(
        &self,
        target: Point,
        delta: f64,
        wide: bool,
        speed: u16,
        rolls: &mut Random,
    ) -> Flight {
        let from = self.player;
        let (error, end) = self.aimed_square(target, delta);
        let mut flight = Flight {
            path: Vec::new(),
            impact: from,
            landing: from,
            contacts: Vec::new(),
            cover: None,
        };
        for point in self.projectile_path(end) {
            flight.path.push(point);
            flight.impact = point;
            if self.obstacle(point) {
                return flight;
            }
            flight.landing = point;
            if let Some(index) = self.zombies.iter().position(|m| m.position == point) {
                let size = self.target_size(index, wide);
                let mut offset = if point == target { error } else { 0.0 };
                let mut result = HitResult::Miss;
                if offset < size {
                    let dodge = self
                        .monster_definition(self.zombies[index].kind)
                        .map_or(0., |def| {
                            self.zombies[index].trained_dodge(def.combat.dodge)
                        });
                    offset += size * partial_dodge(dodge, speed, rolls);
                    result = if offset >= size {
                        HitResult::Dodge
                    } else {
                        HitResult::Hit
                    };
                }
                flight.contacts.push(Contact {
                    actor: index,
                    result,
                    size: (1000.0 * size) as i32,
                    error: (1000.0 * offset) as i32,
                });
                if result == HitResult::Hit {
                    return flight;
                }
            }
        }
        if !flight.path.contains(&target)
            && self.sees(from, target)
            && self.blocked_at(target).is_none()
        {
            if let Some(index) = self.zombies.iter().position(|m| m.position == target) {
                flight.contacts.push(Contact {
                    actor: index,
                    result: HitResult::Miss,
                    size: (1000.0 * self.target_size(index, wide)) as i32,
                    error: (1000.0 * error) as i32,
                });
            }
        }
        flight
    }

    /// The flight of one projectile from the cover rules on: every square
    /// takes what it takes, and creatures are hit on the way.
    fn fly(&mut self, shell: &mut Flying<'_>, rolls: &mut Random) -> Flight {
        let from = self.player;
        let target = shell.target;
        let (error, end) = self.aimed_square(target, shell.delta);
        let tags = shell.energy.tags;
        let open = self.zombies.iter().all(|m| m.position != target) && !self.shot_solid(target);
        let extend = shell
            .range
            .filter(|_| error < 1.0 && !tags.no_overshoot && !open);
        let squares = match extend {
            Some(range) => line_beyond(self, from, end, range, true),
            None => from.line_to(end).collect(),
        };
        let range = shell
            .range
            .unwrap_or_else(|| self.distance_to(from, target));
        let squares: Vec<_> = squares
            .into_iter()
            .take_while(|&p| self.distance_to(from, p) <= range)
            .collect();
        let target_size = self
            .zombies
            .iter()
            .position(|m| m.position == target)
            .map(|i| self.target_size(i, shell.wide));
        let miss_by = (error / target_size.unwrap_or(1.0)).min(1.0);
        let mut flight = Flight {
            path: Vec::new(),
            impact: from,
            landing: from,
            contacts: Vec::new(),
            cover: None,
        };
        let mut before = from;
        let mut reach = Reach::new(squares.len(), shell.energy.tire());
        let mut moving = true;
        for (i, &p) in squares.iter().enumerate() {
            if !reach.covers(i) || !(moving || tags.stream) || self.map.resident(p).is_none() {
                break;
            }
            before = flight.landing;
            flight.path.push(p);
            flight.impact = p;
            flight.landing = p;
            // The corner of a turned vehicle is shot at here.
            let creature = self
                .zombies
                .iter()
                .position(|m| m.position == p)
                .filter(|&i| {
                    self.zombies[i].attitude(from) != MonsterAttitude::Friend
                        || self.distance_to(from, p) > 1
                });
            if let Some(index) = creature {
                let size = self.target_size(index, shell.wide);
                let mut offset = if p == target {
                    error
                } else {
                    ((0.1 + rolls.uniform() * (1.4 - miss_by)) / size).max(0.4) * size
                };
                let mut result = HitResult::Miss;
                if offset < size {
                    let dodge = self
                        .monster_definition(self.zombies[index].kind)
                        .map_or(0., |def| {
                            self.zombies[index].trained_dodge(def.combat.dodge)
                        });
                    offset += size * partial_dodge(dodge, shell.speed, rolls);
                    result = if offset >= size {
                        HitResult::Dodge
                    } else {
                        HitResult::Hit
                    };
                }
                if result != HitResult::Miss || p == target {
                    let contact = Contact {
                        actor: index,
                        result,
                        size: (1000.0 * size) as i32,
                        error: (1000.0 * offset) as i32,
                    };
                    let (mut damage, mut stats) = shell.round();
                    // BN: such a projectile does no damage to a body.
                    if tags.no_damage {
                        for unit in damage
                            .iter_mut()
                            .chain(stats.iter_mut().flat_map(|s| &mut s.damage))
                        {
                            unit.amount = 0;
                        }
                    }
                    // The hit can draw from the same dice.
                    self.ranged_state().rolls = *rolls;
                    let passed = self.projectile_hit(&contact, &damage, stats.as_ref());
                    *rolls = self.ranged_state().rolls;
                    flight.contacts.push(contact);
                    if let Some(passed) = passed {
                        shell.energy.through_body(passed.scale, passed.passed);
                        moving = shell.energy.total() > 0.0 && !tags.stops;
                        reach.tired(&mut shell.energy);
                        if shell.carries
                            && rolls.below(100) + 1 > shell.energy.total().max(0.0) as u64
                        {
                            break;
                        }
                    }
                }
                // A dodge keeps the square behind the creature safe.
                if result != HitResult::Miss {
                    continue;
                }
            }
            let total = shell.energy.total();
            let met = self.shoot_square(from, p, &mut shell.energy, shell.aimed && p == end, rolls);
            CoverHit::keep(&mut flight.cover, met.cover);
            let left = shell.energy.total();
            moving = left > 0.0 || tags.no_damage && !self.shot_solid(p);
            if left < total {
                reach.tired(&mut shell.energy);
            }
            if !moving && self.shot_solid(p) && !self.shot_thin(p) {
                break;
            }
        }
        if flight.landing != from && self.shot_solid(flight.landing) {
            flight.landing = before;
        }
        // A wild shot never reached the square that was aimed at.
        let intended = shell.intended;
        if !flight.path.contains(&intended) && end != intended && self.sees(from, intended) {
            if let Some(index) = self.zombies.iter().position(|m| m.position == intended) {
                let contact = Contact {
                    actor: index,
                    result: HitResult::Miss,
                    size: (1000.0 * self.target_size(index, shell.wide)) as i32,
                    error: (1000.0 * error) as i32,
                };
                self.ranged_state().rolls = *rolls;
                self.projectile_hit(&contact, &[], None);
                *rolls = self.ranged_state().rolls;
                flight.contacts.push(contact);
            }
        }
        flight
    }

    /// Report one creature on the line. A hit says what armor let through.
    fn projectile_hit(
        &mut self,
        contact: &Contact,
        damage: &[DamageUnit],
        stats: Option<&ShotStats>,
    ) -> Option<Passed> {
        let index = contact.actor;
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
        let mut passed = None;
        if contact.result == HitResult::Hit {
            self.monster_hit_units(
                index,
                &mut report,
                Impact {
                    units: damage,
                    scale: 1.0,
                    shot: stats,
                },
            );
            // What armor let through, not cut to the health.
            passed = Some(Passed {
                scale: 1.0,
                passed: report
                    .damage
                    .iter()
                    .map(|row| u32::from(row.raw.saturating_sub(row.blocked)))
                    .sum(),
            });
            if self.damage_monster(index, &mut report, &mut blasts) == Outcome::Blocked {
                for row in &mut report.damage {
                    row.dealt = 0;
                }
            }
        }
        self.combat_state().record(report);
        blasts.resolve(self);
        passed
    }

    pub(super) fn fire(&mut self, target: Point) -> Result<(Outcome, u32), Outcome> {
        let mut shot = self.shot(target)?;
        let mut event = crate::GunEvent {
            weapon: self.firing_weapon_id().expect("previewed gun"),
            ..Default::default()
        };
        let mut hits = 0;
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
                hits += u16::from(self.fire_shell(target, &shot, event.fired == 0));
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
            hits += u16::from(self.fire_shell(target, &shot, event.fired == 0));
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
        Ok((Outcome::Fired, shot.preview.move_cost))
    }

    fn fire_shell(&mut self, target: Point, shot: &super::Shot, first: bool) -> bool {
        let mut hit = false;
        let catalog = self.map.catalog();
        let cover = self.in_wave(gates::COMBAT_COVER_DAMAGE);
        let deviation = shot.dispersion.roll(&mut self.ranged_state().rolls);
        let pellets = shot.stats.pellets.max(1);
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
        // From the cover rules on the shell is aimed once, and each pellet
        // flies without error at a point of its own, as BN fires them.
        let shell_target = (cover && pellets > 1).then(|| self.aimed_square(target, deviation).1);
        for pellet in 0..pellets {
            let spread = if pellets > 1 && !cover {
                (2.0 * self.ranged_state().rolls.uniform() - 1.0)
                    * f64::from(shot.stats.half_angle).to_radians()
            } else {
                0.0
            };
            let mut rolls = self.ranged_state().rolls;
            let flight = if cover {
                let (end, delta) = match shell_target {
                    Some(aim) => {
                        let half = f64::from(shot.stats.half_angle).to_radians();
                        (self.pellet_square(aim, half, &mut rolls), 0.0)
                    }
                    None => (target, deviation),
                };
                let mut shell = Flying {
                    target: end,
                    intended: target,
                    delta,
                    wide: pellets > 1,
                    speed: shot.stats.speed,
                    range: Some(shot.stats.range),
                    aimed: true,
                    carries: recovered || tags.leaves_item,
                    energy: Energy::of_shot(&shot.stats),
                    base: Some(&shot.stats),
                };
                self.fly(&mut shell, &mut rolls)
            } else {
                self.flight(
                    target,
                    deviation + spread,
                    pellets > 1,
                    shot.stats.speed,
                    &mut rolls,
                )
            };
            self.ranged_state().rolls = rolls;
            for contact in &flight.contacts {
                hit |= contact.result == HitResult::Hit;
                if !cover {
                    self.projectile_hit(contact, &shot.stats.damage, Some(&shot.stats));
                }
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
                    cover: flight.cover,
                });
            }
            if let Some(stats) = shot.stats.explosion {
                self.blast(flight.landing, stats);
            } else if pellets == 1
                && (recovered
                    || !cover
                        && chance > 1
                        && self.ranged_state().rolls.below(u64::from(chance)) != 0)
            {
                // A recoverable projectile is lost if the tile cannot hold another item.
                self.recover_projectile(flight.landing, shot.ammo);
            }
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
        let mut rolls = self.ranged_state().rolls;
        let speed = strength.ilog2() as u16;
        let cover = self.in_wave(gates::COMBAT_COVER_DAMAGE);
        let delta = dispersion.roll(&mut rolls);
        let flight = if cover {
            let def = self.item_definition(item.kind);
            let tags = FlightTags {
                no_damage: def.is_some_and(|d| d.flags.contains("NO_DAMAGE")),
                ..Default::default()
            };
            let mut shell = Flying {
                target,
                intended: target,
                delta,
                wide: def.is_some_and(|d| d.volume_ml > 500),
                speed,
                range: None,
                aimed: false,
                carries: true,
                energy: Energy::of_throw(&damage, self.skill("throw"), tags),
                base: None,
            };
            self.fly(&mut shell, &mut rolls)
        } else {
            self.flight(target, delta, false, speed, &mut rolls)
        };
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
        if !cover {
            for contact in &flight.contacts {
                self.projectile_hit(contact, &damage, None);
            }
        }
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
            cover: flight.cover,
        });
        if let Some(stats) = explosive.filter(|_| !burning) {
            self.arm_explosive(projectile, flight.landing, stats, None);
        }
        Ok(preview.move_cost)
    }
}
