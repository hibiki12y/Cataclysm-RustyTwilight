//! Trace a shot through the local map. The preview never draws random numbers
//! or discloses the location of a monster hidden behind cover.

use super::{angle, Dispersion, RangedReport, MAX_RECOIL};
use crate::{
    random::Random,
    world::combat::{stray_miss, wound, Impact, Target, WoundRules},
    AttackReport, AttackSource, Combatant, DamageUnit, HitResult, Outcome, Point, ShotStats, Side,
    World,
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
}

struct Contact {
    actor: Target,
    result: HitResult,
    size: i32,
    error: i32,
    /// The same miss distance before rounding: location and severity of a
    /// hit on a person have borders that thousandths would move.
    total: f64,
}

/// A resident is a medium creature, half a square.
fn resident_contact(id: u32, result: HitResult, miss: f64) -> Contact {
    Contact {
        actor: Target::Resident(id),
        result,
        size: 500,
        error: (500.0 * miss) as i32,
        total: miss,
    }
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

    /// Include the first solid obstacle. A transparent window can stop a shot,
    /// and an opaque, walkable square does not necessarily stop one.
    pub fn projectile_path(&self, target: Point) -> Vec<Point> {
        if target == self.player || self.map.at(target).is_none() {
            return Vec::new();
        }
        let mut path = Vec::new();
        let mut before = self.player;
        for p in self.player.line_to(target) {
            path.push(p);
            if self.obstacle(p) || self.vehicle_corner(before, p).is_some() {
                break;
            }
            before = p;
        }
        path
    }

    pub(in crate::world) fn blocked_at(&self, target: Point) -> Option<Point> {
        let mut before = self.player;
        self.player.line_to(target).find(|&p| {
            let from = std::mem::replace(&mut before, p);
            self.obstacle(p) || self.vehicle_corner(from, p).is_some()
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

    fn flight(
        &self,
        target: Point,
        delta: f64,
        wide: bool,
        speed: u16,
        rolls: &mut Random,
    ) -> Flight {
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
        let mut flight = Flight {
            path: Vec::new(),
            impact: from,
            landing: from,
            contacts: Vec::new(),
        };
        // BN aims each pellet of a shell at a square of its own (`end`).
        let aim = self.aim_miss(if wide { end } else { target }, error, wide);
        for point in self.projectile_path(end) {
            flight.path.push(point);
            flight.impact = point;
            if self.obstacle(point) || self.vehicle_corner(flight.landing, point).is_some() {
                return flight;
            }
            flight.landing = point;
            if let Some(index) = self.zombies.iter().position(|m| m.position == point) {
                let size = self.target_size(index, wide);
                let mut offset = if point == target { error } else { 0.0 };
                let mut result = HitResult::Miss;
                if offset < size {
                    let dodge =
                        self.monster_definition(self.zombies[index].kind)
                            .map_or(0., |def| {
                                let m = &self.zombies[index];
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
                flight.contacts.push(Contact {
                    actor: Target::Monster(self.zombies[index].spawn_index),
                    result,
                    size: (1000.0 * size) as i32,
                    error: (1000.0 * offset) as i32,
                    total: offset,
                });
                if result == HitResult::Hit {
                    return flight;
                }
            } else if let Some(id) = self.resident_in_line(from, point, target) {
                // The miss distance in parts of the size of a person.
                // A pellet has no error of its own, so it meets whoever
                // stands on its square squarely (ranged.cpp fire_gun).
                let own = point == if wide { end } else { target };
                let mut miss = match (own, wide) {
                    (true, true) => 0.0,
                    (true, false) => error / 0.5,
                    (false, _) => stray_miss(aim, 0.5, rolls.uniform()),
                };
                let mut result = HitResult::Miss;
                if miss < 1.0 {
                    let avoid = person_avoid(self.resident_dodge(id));
                    miss += dodge_share(avoid, speed, rolls);
                    result = if miss >= 1.0 {
                        HitResult::Dodge
                    } else {
                        HitResult::Hit
                    };
                } else if !own {
                    continue;
                }
                flight.contacts.push(resident_contact(id, result, miss));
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
                    actor: Target::Monster(self.zombies[index].spawn_index),
                    result: HitResult::Miss,
                    size: (1000.0 * self.target_size(index, wide)) as i32,
                    error: (1000.0 * error) as i32,
                    total: error,
                });
            } else if let Some(id) = self.resident_in_line(from, target, target) {
                flight
                    .contacts
                    .push(resident_contact(id, HitResult::Miss, error / 0.5));
            }
        }
        flight
    }

    fn projectile_hit(
        &mut self,
        contact: &Contact,
        damage: &[DamageUnit],
        stats: Option<&ShotStats>,
    ) {
        let slot = match contact.actor {
            Target::Monster(slot) => slot,
            Target::Resident(id) => {
                return self.resident_projectile_hit(id, contact, damage, stats)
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
            if self.damage_monster(index, &mut report, &mut blasts) == Outcome::Blocked {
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
        let mut rolls = self.combat_state().rolls;
        let rules = WoundRules {
            flat: false,
            critical: true,
            no_crits: false,
            cap_all_limbs: true,
        };
        let wound = wound(contact.total, rules, &mut units, &mut rolls);
        self.combat_state().rolls = rolls;
        report.part = Some(wound.part);
        if wound.critical {
            report.result = HitResult::Critical;
        }
        self.hit_resident(
            id,
            report,
            Impact {
                units: &units,
                scale: wound.scale,
                shot: stats,
            },
        );
        if self.npc(id).is_some_and(|n| !n.alive()) {
            self.notify_npc_killed();
        }
    }

    /// The resident on `target` whom the survivor sees and aims at. A
    /// passenger must be able to leave the car once angry.
    fn aimed_resident(&self, target: Point) -> Result<Option<u32>, Outcome> {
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
    fn anger_aimed(&mut self, aimed: Option<u32>) {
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
            if event.fired == 0 {
                self.anger_aimed(aimed);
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
        self.set_down_angry(aimed);
        Ok((Outcome::Fired, shot.preview.move_cost))
    }

    fn fire_shell(&mut self, target: Point, shot: &super::Shot, first: bool) -> bool {
        let mut hit = false;
        let catalog = self.map.catalog();
        let deviation = shot.dispersion.roll(&mut self.ranged_state().rolls);
        let pellets = shot.stats.pellets.max(1);
        for pellet in 0..pellets {
            let spread = if pellets > 1 {
                (2.0 * self.ranged_state().rolls.uniform() - 1.0)
                    * f64::from(shot.stats.half_angle).to_radians()
            } else {
                0.0
            };
            let mut rolls = self.ranged_state().rolls;
            let flight = self.flight(
                target,
                deviation + spread,
                pellets > 1,
                shot.stats.speed,
                &mut rolls,
            );
            self.ranged_state().rolls = rolls;
            for contact in &flight.contacts {
                hit |= contact.result == HitResult::Hit;
                self.projectile_hit(contact, &shot.stats.damage, Some(&shot.stats));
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
                });
            }
            if let Some(stats) = shot.stats.explosion {
                let fiery = self.map.catalog().fiery_round(shot.ammo);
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
        let mut rolls = self.ranged_state().rolls;
        let speed = strength.ilog2() as u16;
        let flight = self.flight(
            target,
            dispersion.roll(&mut rolls),
            false,
            speed,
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
        for contact in &flight.contacts {
            let units: &[DamageUnit] = if harmless && matches!(contact.actor, Target::Resident(_)) {
                &[]
            } else {
                &damage
            };
            self.projectile_hit(contact, units, None);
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
        });
        if let Some(stats) = explosive.filter(|_| !burning) {
            self.arm_explosive(projectile, flight.landing, stats, None);
        }
        Ok(preview.move_cost)
    }
}
