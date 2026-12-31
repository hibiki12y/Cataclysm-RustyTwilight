//! What a blast does to its surroundings, after BN `ExplosionProcess`. All
//! fragments arrive before the pressure. The pressure then walks outward one
//! square at a time: items, the creature, a falling series of blows against
//! the square, then smoke and fire. A wall that breaks opens the squares
//! behind it to pressure, not to fragments.

use std::collections::{BTreeMap, BTreeSet};

use super::{wave, Blast, BlastQueue, Source};
use crate::{
    fingerprint::Fingerprint,
    random::Random,
    world::{death::KillCredit, gates, items::has_flag, items::Load},
    AttackReport, BodyPart, Combatant, DamageReport, DamageType, Distance, FieldKind, InjuryKind,
    Item, Outcome, Point, World, MOVES_PER_TURN,
};

/// BN option MADE_OF_EXPLODIUM. Zero switches detonation off.
pub(in crate::world) const EXPLODES_AT: u16 = 30;
/// BN runs at most this many blasts in one drain and keeps as many waiting.
pub(in crate::world) const DRAIN_LIMIT: usize = 2000;

/// The driven vehicle at the instant in which one of its wheels set off a
/// blast. The parked pose is already the final one.
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Contact {
    pub(in crate::world) vehicle: u32,
    pub(in crate::world) center: Point,
    pub(in crate::world) tire: Point,
}

impl Contact {
    /// Where a square of the parked pose was at the instant of the contact.
    pub(in crate::world) fn place(&self, p: Point) -> Option<Point> {
        let shift = |n: u16, hit: u16, end: u16| {
            u16::try_from(i32::from(n) + i32::from(hit) - i32::from(end)).ok()
        };
        Some(Point {
            x: shift(p.x, self.center.x, self.tire.x)?,
            y: shift(p.y, self.center.y, self.tire.y)?,
        })
    }
}

/// Where the survivor and the driven vehicle are when a blast goes off.
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Frame {
    pub(in crate::world) rider: Option<Point>,
    pub(in crate::world) contact: Option<Contact>,
}

impl Frame {
    pub(in crate::world) fn at(survivor: Point) -> Self {
        Self {
            rider: Some(survivor),
            contact: None,
        }
    }
}

/// The share of the power that terrain and vehicles take.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Share {
    Full,
    Half,
    None,
}

fn share(radius: u16, d: u16) -> Share {
    if d > radius {
        Share::None
    } else if u32::from(d) * 2 > u32::from(radius) {
        Share::Half
    } else {
        Share::Full
    }
}

/// The forces of the passes over one square, in BN's single precision. The
/// remainder of the subtraction can leave a last pass of force zero.
fn passes(power: u16, share: Share) -> Vec<u16> {
    let scale = match share {
        Share::Full => 1.0,
        Share::Half => 0.5,
        Share::None => 0.0,
    };
    let mut force = f32::from(power) * scale;
    let decay = f32::from(power) / 5.0;
    let mut all = Vec::new();
    while force > 0.0 {
        all.push(force as u16);
        force -= decay;
    }
    all
}

/// Where a blow lands between the lowest and the highest resistance of a
/// tile. `u` is one draw between 0 and 0.3.
fn resist_factor(radius: u16, d: u16, u: f64) -> f64 {
    let near = f32::from(d.saturating_sub(1));
    f64::from((near / f32::from(radius) - u as f32).clamp(0.0, 1.0))
}

/// The force on items, again in single precision.
fn item_power(power: u16, radius: u16, d: u16) -> u16 {
    (f32::from(power) * (1.0 - f32::from(d) / f32::from(radius))) as u16
}

/// What the durability of one item or body depends on.
struct Durability {
    chip: u32,
    /// Damage and its limit in thousandths. A reinforced item is below zero.
    wear: i64,
    limit: i64,
    revives: bool,
    /// BN `charges_per_volume(250 ml)` of a pack counted by charges.
    per_quarter: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Fate {
    Kept,
    Damaged,
    Destroyed,
}

/// BN `map::smash_items` for one item. `roll` is one draw from 0 to 1.
fn fate(force: u16, item: &Durability, roll: f64) -> Fate {
    // BN divides zero by zero here, and every comparison fails.
    if item.limit == 0 {
        return Fate::Kept;
    }
    let chip = f64::from(item.chip);
    let threshold = 50.0 + chip * (2.0 - item.wear as f64 / item.limit as f64);
    let pulp = if item.revives { chip } else { threshold };
    let force = f64::from(force);
    if force < pulp {
        return Fate::Kept;
    }
    let excess = (force - pulp) / 4.0;
    match item.per_quarter {
        Some(n) if roll * threshold <= excess * n as f64 => Fate::Destroyed,
        Some(_) => Fate::Kept,
        None => {
            let drawn = roll * excess;
            if drawn >= threshold {
                Fate::Destroyed
            } else if drawn >= pulp {
                Fate::Damaged
            } else {
                Fate::Kept
            }
        }
    }
}

fn smoke_stays(radius: u16, d: u16) -> bool {
    u32::from(d) * 2 <= u32::from(radius)
}

pub(super) fn fire_level(power: u16) -> u8 {
    1 + u8::from(power > 10) + u8::from(power > 30)
}

fn sets_off(force: u16, threshold: u16) -> bool {
    threshold != 0 && force >= threshold
}

/// A wave that started beyond the edge of this map. Keep both versions of
/// its cover: a breach can admit pressure but cannot let earlier fragments in.
struct Across {
    center: [i32; 2],
    fragments: BTreeSet<[i32; 2]>,
    pressure: BTreeSet<[i32; 2]>,
}

/// One square within reach.
#[derive(Clone, Copy, Debug)]
struct Square {
    at: Point,
    d: u16,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Creature {
    Monster(usize),
    Resident(u32),
}

/// The report of one target, from its first hit until it is complete.
struct Tally {
    report: AttackReport,
    seen: bool,
}

#[derive(Default)]
struct Victims {
    /// Targets that the pressure has reached.
    pressed: BTreeSet<Creature>,
    open: BTreeMap<Creature, Tally>,
}

impl World<'_> {
    /// A blast damages what surrounds it.
    pub(in crate::world) fn blast_damage_enabled(&self) -> bool {
        self.in_wave(gates::COMBAT_BLAST_BREACH) && self.settlement_enabled()
    }

    fn blast_passable(&self, p: Point, contact: Option<Contact>) -> bool {
        self.map.at(p).and_then(|c| c.move_cost()).is_some()
            && !self.blast_vehicle_obstacle(p, contact)
    }

    /// BN `ExplosionProcess::is_occluded`. The center counts and the target
    /// does not, so a wall is hit and shields what is behind it.
    fn blast_exposed(
        &self,
        [x, y]: [i32; 2],
        target: Point,
        contact: Option<Contact>,
        outside: Option<&BTreeSet<[i32; 2]>>,
    ) -> bool {
        let Some(open) = outside else {
            let center = Point {
                x: x as u16,
                y: y as u16,
            };
            return std::iter::once(center)
                .chain(center.line_to(target))
                .filter(|&p| p != target)
                .all(|p| self.blast_passable(p, contact));
        };
        // Trace the ordinary BN ray in its positive quadrant, then reflect
        // each step. The epicenter may be west or north of local zero.
        let (dx, dy) = (i32::from(target.x) - x, i32::from(target.y) - y);
        let origin = Point { x: 0, y: 0 };
        let end = Point {
            x: dx.unsigned_abs() as u16,
            y: dy.unsigned_abs() as u16,
        };
        std::iter::once(origin)
            .chain(origin.line_to(end))
            .take_while(|&p| p != end)
            .all(|p| {
                let x = x + i32::from(p.x) * dx.signum();
                let y = y + i32::from(p.y) * dy.signum();
                if (0..i32::from(self.map.width())).contains(&x)
                    && (0..i32::from(self.map.height())).contains(&y)
                {
                    self.blast_passable(
                        Point {
                            x: x as u16,
                            y: y as u16,
                        },
                        contact,
                    )
                } else {
                    open.contains(&[x, y])
                }
            })
    }

    /// The squares within `limit`, the nearest first. Clip only the search
    /// box: power and direction still use the real center across the seam.
    fn blast_reach(&self, [x, y]: [i32; 2], limit: u16) -> Vec<Square> {
        let circular = self.distance == Distance::Circular;
        let nearest = Point {
            x: x.clamp(0, i32::from(self.map.width() - 1)) as u16,
            y: y.clamp(0, i32::from(self.map.height() - 1)) as u16,
        };
        let mut all: Vec<_> = self
            .nearby_squares(nearest, limit.saturating_add(1))
            .filter_map(|at| {
                let dx = u64::from(i32::from(at.x).abs_diff(x));
                let dy = u64::from(i32::from(at.y).abs_diff(y));
                let order = if circular {
                    dx * dx + dy * dy
                } else {
                    dx.max(dy).pow(2)
                };
                let raw = (order as f64).sqrt();
                let rounded = raw.round() as u16;
                (rounded <= limit).then_some(((order, at.y, at.x), Square { at, d: raw as u16 }))
            })
            .collect();
        all.sort_unstable_by_key(|&(key, _)| key);
        all.into_iter().map(|(_, square)| square).collect()
    }

    /// One stream per blast, so that the walls move no other dice.
    fn blast_rolls(&self, blast: &Blast, now: u64, number: usize) -> Random {
        let seed = match &blast.source {
            Source::Monster { rolls, .. } => rolls.0,
            _ => self.ranged.as_ref().map_or_else(
                || self.settlement.as_ref().map_or(0, |s| s.rolls.0),
                |r| r.rolls.0,
            ),
        };
        let mut hash = Fingerprint::new();
        let key = (
            "blast damage",
            seed,
            now,
            blast.center.x,
            blast.center.y,
            self.active_zone(),
            number,
            self.active_explosives().len(),
        );
        hash.record(&key).expect("plain values");
        Random(hash.finish())
    }

    /// Passable squares on the emitting map, in the other map's coordinates.
    fn blast_openings(&self, center: Point, radius: u16) -> BTreeSet<[i32; 2]> {
        let edge = self.zones.edge.as_ref().expect("adjacent blast");
        self.nearby_squares(center, radius)
            .filter(|&p| self.blast_passable(p, None))
            .map(|p| edge.project(p))
            .collect()
    }

    /// Worlds without settlement still run the simple creature-only blast.
    /// It uses rounded distance, including diagonals, like World::exposed.
    pub(super) fn edge_blast_distance(&mut self, center: Point, range: u16) -> Option<u16> {
        let origin = self.zones.edge.as_ref()?.project(center);
        let open = self.blast_openings(center, range);
        self.with_survivor_area(|world| {
            let (dx, dy) = (
                origin[0].abs_diff(i32::from(world.player.x)),
                origin[1].abs_diff(i32::from(world.player.y)),
            );
            let distance = world.distance_to(
                Point { x: 0, y: 0 },
                Point {
                    x: dx as u16,
                    y: dy as u16,
                },
            );
            (distance <= range && world.blast_exposed(origin, world.player, None, Some(&open)))
                .then_some(distance)
        })
    }

    pub(super) fn blast_surroundings(
        &mut self,
        blast: Blast,
        now: u64,
        frame: Frame,
        queue: &mut BlastQueue,
    ) {
        let across = self.zones.edge.as_ref().map(|edge| Across {
            center: edge.project(blast.center),
            fragments: self.blast_openings(blast.center, blast.stats.fragment_range),
            pressure: BTreeSet::new(),
        });
        self.blast_area(&blast, now, frame, queue, None);
        if let Some(mut across) = across {
            across.pressure = self.blast_openings(blast.center, blast.stats.radius);
            self.with_survivor_area(|world| {
                // A mine or another death on this side uses local coordinates.
                // Keep its queue separate but share the limit on chain length.
                let mut local = BlastQueue {
                    started: queue.started,
                    ..BlastQueue::default()
                };
                let frame = Frame::at(world.player);
                world.blast_area(&blast, now, frame, &mut local, Some(&across));
                local.drain(world, frame, now);
                local.place_after(world, 0);
                queue.started = local.started;
            });
        }
    }

    fn blast_area(
        &mut self,
        blast: &Blast,
        now: u64,
        frame: Frame,
        queue: &mut BlastQueue,
        across: Option<&Across>,
    ) {
        let mut rng = self.blast_rolls(blast, now, queue.started);
        let mut fling_rng = Random(rng.0 ^ 0x666c_696e_675f_626c);
        let center = across.map_or(
            [i32::from(blast.center.x), i32::from(blast.center.y)],
            |other| other.center,
        );
        let source = &blast.source;
        let stats = blast.stats;
        let fiery = blast.fiery;
        let fragments_open = across.map(|other| &other.fragments);
        let pressure_open = across.map(|other| &other.pressure);
        let contact = frame.contact;
        let fragments: Vec<_> = if stats.fragment_damage == 0 || stats.fragment_range == 0 {
            Vec::new()
        } else {
            self.blast_reach(center, stats.fragment_range)
                .into_iter()
                .filter(|s| self.blast_exposed(center, s.at, contact, fragments_open))
                .collect()
        };
        let pressure = if stats.radius == 0 {
            Vec::new()
        } else {
            self.blast_reach(center, stats.radius)
        };
        let mut victims = Victims::default();
        let mut hurts = Vec::new();
        for square in fragments {
            let p = square.at;
            // A creature that died may have opened or closed the line.
            if !self.blast_exposed(center, p, contact, fragments_open) {
                continue;
            }
            for creature in self.blast_creatures(p, contact) {
                let mark = queue.after.len();
                self.blast_creature(creature, p, source, queue, &mut victims, |armor| {
                    let dealt = armor.map_or(stats.fragment_damage, |(a, immune)| {
                        if immune {
                            0
                        } else {
                            stats.fragment_after_armor(a)
                        }
                    });
                    (stats.fragment_type, stats.fragment_damage, dealt)
                });
                queue.settle(self, frame, now, mark);
            }
            if frame.rider == Some(p) && self.hp > 0 && self.combat_enabled() {
                for part in BodyPart::MAIN {
                    self.blast_part(
                        source,
                        part,
                        stats.fragment_type,
                        stats.fragment_damage,
                        stats.fragment_armor_percent,
                    );
                }
            }
            if !self.blast_passable(p, contact) {
                let force = stats.fragment_damage / 4;
                if self.blast_vehicle_at(p, contact) {
                    self.blast_mount(p, force, contact, &mut rng);
                } else {
                    hurts.extend(self.fragment_bash(p, force, &mut rng));
                }
            }
        }
        let full_armor = self.death_blasts_enabled();
        let fling = self.blast_fling_enabled();
        let mut flung_items = BTreeSet::new();
        let mut fling_item_tiles = Vec::new();
        let mut fling_candidates = Vec::new();
        let mut smoke = Vec::new();
        let mut fire = Vec::new();
        for square in pressure {
            let (p, d) = (square.at, square.d);
            if !self.blast_exposed(center, p, contact, pressure_open) {
                continue;
            }
            let force = item_power(stats.damage, stats.radius, d);
            self.smash_trap(p, sets_off(force, EXPLODES_AT), queue);
            self.blast_items(p, force, now, &mut rng, queue);
            if fling {
                fling_item_tiles.push((p, d));
            }
            for creature in self.blast_creatures(p, contact) {
                if !victims.pressed.insert(creature) {
                    continue;
                }
                let size = self.blast_size(creature);
                let raw = wave(stats, d, size);
                let mark = queue.after.len();
                self.blast_creature(creature, p, source, queue, &mut victims, |armor| {
                    let dealt = armor.map_or(raw, |(a, immune)| {
                        let stopped = if full_armor {
                            u64::from(a)
                        } else {
                            (u64::from(a) * 4).div_ceil(10)
                        };
                        if immune {
                            0
                        } else {
                            u64::from(raw).saturating_sub(stopped) as u16
                        }
                    });
                    (DamageType::Bash, raw, dealt)
                });
                self.record_victim(creature, &mut victims);
                queue.settle(self, frame, now, mark);
                if fling {
                    let target = match creature {
                        Creature::Monster(slot) => crate::world::combat::Target::Monster(slot),
                        Creature::Resident(id) => crate::world::combat::Target::Resident(id),
                    };
                    if self.target_square(target) == Some(p) {
                        fling_candidates.push((target, p, d));
                    }
                }
            }
            if frame.rider == Some(p) && self.hp > 0 {
                self.blast_survivor(source, wave(stats, d, 0), &mut rng);
                if fling && self.hp > 0 {
                    fling_candidates.push((crate::world::combat::Target::Player, p, d));
                }
            }
            let factor = resist_factor(stats.radius, d, rng.uniform() * 0.3);
            for blow in passes(stats.damage, share(stats.radius, d)) {
                self.shatter_items(p, &mut rng);
                self.tear_web(p);
                self.blast_mount(p, blow, contact, &mut rng);
                hurts.extend(self.batter(p, blow, factor, &mut rng));
            }
            if self.environment.is_some() && self.blast_passable(p, contact) {
                if smoke_stays(stats.radius, d) && self.field_at(p, FieldKind::Smoke) == 0 {
                    smoke.push((p, 3));
                }
                if fiery && self.field_at(p, FieldKind::Fire) == 0 {
                    fire.push((p, fire_level(stats.damage)));
                }
            }
        }
        for creature in victims.open.keys().copied().collect::<Vec<_>>() {
            self.record_victim(creature, &mut victims);
        }
        let mark = queue.after.len();
        self.deal_in(hurts, queue);
        queue.settle(self, frame, now, mark);
        if fling {
            for (p, d) in fling_item_tiles {
                self.fling_blast_items(
                    super::fling::BlastWave {
                        center,
                        radius: stats.radius,
                        power: stats.damage,
                    },
                    p,
                    d,
                    &mut fling_rng,
                    &mut flung_items,
                );
            }
        }
        if fling && !fling_candidates.is_empty() {
            self.fling_blast_creatures(
                super::fling::BlastWave {
                    center,
                    radius: stats.radius,
                    power: stats.damage,
                },
                source,
                fling_candidates,
                now,
                &mut fling_rng,
                queue,
            );
        }
        let burnt = self.zones.edge.is_none() && fire.iter().any(|&(p, _)| p == self.player);
        self.place_field_area(FieldKind::Smoke, smoke);
        self.place_field_area(FieldKind::Fire, fire);
        if burnt && self.hp > 0 {
            self.touch_fields(&mut rng);
        }
        self.invalidate_visibility();
        self.observe();
    }

    /// The living creatures on a square.
    fn blast_creatures(&self, p: Point, contact: Option<Contact>) -> Vec<Creature> {
        let monsters = self
            .zombies
            .iter()
            .filter(|m| m.position == p)
            .map(|m| Creature::Monster(m.spawn_index));
        let residents = self
            .npcs()
            .filter(|n| n.alive() && n.zone == self.active_zone())
            .filter(|n| {
                let at = match contact {
                    Some(c) if self.is_vehicle_passenger(n.id) => c.place(n.position),
                    _ => Some(n.position),
                };
                at == Some(p)
            })
            .map(|n| Creature::Resident(n.id));
        monsters.chain(residents).collect()
    }

    fn blast_size(&self, creature: Creature) -> i16 {
        let Creature::Monster(slot) = creature else {
            return 0;
        };
        self.monster_index(slot)
            .and_then(|i| self.monster_defenses(&self.zombies[i]))
            .map_or(0, |d| d.size_penalty)
    }

    /// One hit on a monster or a resident. `row` gets the armor of the
    /// target against its kind and whether it is immune, and returns the
    /// kind, the raw and the dealt damage.
    fn blast_creature(
        &mut self,
        creature: Creature,
        p: Point,
        source: &Source,
        queue: &mut BlastQueue,
        victims: &mut Victims,
        row: impl Fn(Option<(u32, bool)>) -> (DamageType, u16, u16),
    ) {
        let (defender, index) = match creature {
            Creature::Monster(slot) => {
                let Some(index) = self.monster_index(slot) else {
                    return;
                };
                let id = self.zombies[index].kind.id().to_owned();
                (Combatant::Monster(id), Some(index))
            }
            Creature::Resident(id) => (Combatant::Resident(id), None),
        };
        let armor = index.and_then(|i| {
            let defenses = self.monster_defenses(&self.zombies[i])?;
            let (kind, ..) = row(None);
            Some((defenses.resistance(kind), defenses.immune(kind)))
        });
        let (kind, raw, dealt) = row(armor);
        if raw == 0 {
            return;
        }
        let seen = self.can_see(p);
        let mut hit = source.report(defender);
        hit.damage.push(DamageReport {
            kind,
            raw,
            dealt,
            blocked: raw - dealt,
            flared: crate::world::Flared::None,
        });
        let dead = match creature {
            Creature::Monster(slot) => {
                let index = index.expect("found above");
                let by = self.blast_culprit(source);
                let outcome = self.land_harm(index, by, |world| {
                    if matches!(
                        source,
                        Source::Survivor | Source::Nobody | Source::Item(KillCredit::Survivor)
                    ) {
                        let credit = match source {
                            Source::Nobody => KillCredit::Shared,
                            _ => KillCredit::Survivor,
                        };
                        world.damage_monster_as(index, &mut hit, credit, queue)
                    } else {
                        let damage = hit.impact_damage();
                        hit.cap_damage(world.zombies[index].hp);
                        world.hit_in(index, damage, KillCredit::Other, queue)
                    }
                });
                if outcome == Outcome::Blocked {
                    return;
                }
                self.monster_index(slot).is_none()
            }
            Creature::Resident(id) => {
                // `hurt_npc` takes the health of the torso.
                let health = self.npc(id).map_or(0, |n| n.part_hp(BodyPart::Torso));
                let lost = hit.cap_damage(health);
                let name = self.npc(id).filter(|n| n.alive()).map(|n| n.name.clone());
                self.hurt_npc(id, lost);
                self.release_dead_riders();
                let dead = !self.npc(id).is_some_and(|n| n.alive());
                // BN gives the blast of the survivor's charge its emitter.
                let by_survivor = matches!(
                    source,
                    Source::Survivor | Source::Item(KillCredit::Survivor)
                );
                if let Some(name) =
                    name.filter(|_| dead && by_survivor && !self.is_hallu_npc_id(id))
                {
                    self.happened(crate::Happening::KillPerson { name });
                    self.notify_npc_killed();
                }
                dead
            }
        };
        match victims.open.entry(creature) {
            std::collections::btree_map::Entry::Occupied(mut tally) => {
                tally.get_mut().report.damage.append(&mut hit.damage);
            }
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(Tally { report: hit, seen });
            }
        }
        if dead {
            self.record_victim(creature, victims);
        }
    }

    /// A report of a target that the survivor saw when the first hit fell.
    fn record_victim(&mut self, creature: Creature, victims: &mut Victims) {
        let Some(tally) = victims.open.remove(&creature) else {
            return;
        };
        if tally.seen && self.combat_enabled() {
            self.combat_state().record(tally.report);
        }
    }

    /// The pressure on the survivor, part by part.
    fn blast_survivor(&mut self, source: &Source, base: u16, rng: &mut Random) {
        if !self.combat_enabled() {
            // A simple world has a single health pool and no worn armor.
            self.receive_damage(BodyPart::Torso, base, InjuryKind::Bash);
            return;
        }
        if base == 0 {
            return;
        }
        let base = u32::from(base);
        for part in BodyPart::MAIN {
            let (low, high, armor) = if part.is_vital() {
                (base / 2, base, 50)
            } else {
                (base * 3 / 4, base * 5 / 4, 40)
            };
            let damage = low + rng.below(u64::from(high - low) + 1) as u32;
            let damage = damage.min(u32::from(u16::MAX)) as u16;
            self.blast_part(source, part, DamageType::Bash, damage, armor);
        }
    }

    /// BN `map::bash` for a fragment that hits something solid. A web counts
    /// as solid and a sealed tile protects what is in it.
    fn fragment_bash(
        &mut self,
        p: Point,
        force: u16,
        rng: &mut Random,
    ) -> Vec<crate::world::settlement::Hurt> {
        let factor = rng.uniform();
        let sealed = self.map.at(p).is_some_and(|c| has_flag(c, "SEALED"));
        let mut hurts = Vec::new();
        if sealed {
            hurts = self.batter(p, force, factor, rng);
        }
        let web = self.tear_web(p) > 0;
        if !sealed {
            self.shatter_items(p, rng);
            if !web {
                hurts = self.batter(p, force, factor, rng);
            }
        }
        hurts
    }

    fn lit_charge(&self, id: u64) -> Option<u64> {
        self.active_explosives()
            .iter()
            .find(|b| b.item == Some(id))
            .map(|b| b.detonate_at)
    }

    fn drop_lit_charge(&mut self, id: u64) {
        if let Some(state) = &mut self.ranged {
            state.explosives.retain(|b| b.item != Some(id));
        }
    }

    fn note_destroyed(&mut self, kind: Item, at: Point) {
        if self.ranged.is_none() || !self.can_see(at) {
            return;
        }
        let first = self.item_id(kind).to_owned();
        let Some(state) = &mut self.ranged else {
            return;
        };
        match &mut state.toll {
            Some(toll) => toll.destroyed = toll.destroyed.saturating_add(1),
            None => {
                state.toll = Some(crate::BlastToll {
                    destroyed: 1,
                    first,
                })
            }
        }
    }

    /// Remove an item that a blast destroyed. Its contents are down already.
    fn destroy_item(&mut self, id: u64, kind: Item, at: Point) {
        self.note_destroyed(kind, at);
        self.drop_lit_charge(id);
        self.dismiss_item(id);
        self.forget_destroyed_file(id);
    }

    fn durability(&self, id: u64, kind: Item) -> Durability {
        let catalog = self.map.catalog();
        let traits = catalog.blast_traits(kind);
        let (wear, limit) = self.blast_wear(id);
        let per_quarter = self
            .item_definition(kind)
            .filter(|d| d.count_by_charges)
            .map(|d| {
                let volume = u64::try_from(d.volume_ml).unwrap_or(0).max(1);
                250 * u64::from(d.stack_size) / volume
            });
        Durability {
            chip: traits.map_or(2, |t| t.chip),
            wear,
            limit: if traits.is_some_and(|t| !t.breakable) {
                0
            } else {
                limit
            },
            revives: false,
            per_quarter,
        }
    }

    /// BN `item::will_explode_in_fire`, contents of every level included.
    fn explodes_in_fire(&self, id: u64, kind: Item) -> bool {
        self.goes_off(id, kind) || self.nested(id).any(|it| self.goes_off(it.id, it.kind))
    }

    /// The item itself, its magazine, its rounds or its liquid.
    fn goes_off(&self, id: u64, kind: Item) -> bool {
        let catalog = self.map.catalog();
        let triggers = |kind| {
            catalog
                .blast_traits(kind)
                .is_some_and(|t| t.cookoff.triggers())
        };
        let held = self.blast_held(id);
        triggers(kind)
            || held
                .magazine
                .is_some_and(|(mag, load)| triggers(mag) || load.is_some_and(|l| triggers(l.kind)))
            || held.rounds.is_some_and(|l| triggers(l.kind))
            || held.liquid.is_some_and(|l| triggers(l.kind))
    }

    /// BN `map::smash_items` on one square.
    pub(in crate::world) fn blast_items(
        &mut self,
        p: Point,
        force: u16,
        now: u64,
        rng: &mut Random,
        queue: &mut BlastQueue,
    ) {
        for id in self.blast_item_ids(p) {
            let Some(item) = self.instance(id).filter(|i| i.position == Some(p)) else {
                continue;
            };
            // An occupied carrier and a folded vehicle have records of their own.
            if self.holds_animal(id) || self.holds_folded_vehicle(id) {
                continue;
            }
            let lit = self.lit_charge(id);
            // A charge that is due goes off on its own.
            if lit.is_some_and(|at| at.saturating_sub(now) <= u64::from(MOVES_PER_TURN)) {
                continue;
            }
            if sets_off(force, EXPLODES_AT) && self.explodes_in_fire(id, item.kind) {
                let credit = if lit.is_some() {
                    KillCredit::Survivor
                } else {
                    KillCredit::Other
                };
                self.detonate_ground(id, p, credit, rng, queue);
                continue;
            }
            let durability = self.durability(id, item.kind);
            if fate(force, &durability, rng.uniform()) == Fate::Destroyed {
                self.drop_blast_contents(id, p, false);
                self.destroy_item(id, item.kind, p);
            }
        }
        self.blast_thrown_charges(p, force, now, rng, queue);
        self.blast_bodies(p, force, rng);
    }

    /// Lit charges that were thrown have no item. Each counts as one.
    fn blast_thrown_charges(
        &mut self,
        p: Point,
        force: u16,
        now: u64,
        rng: &mut Random,
        queue: &mut BlastQueue,
    ) {
        let mut index = 0;
        while let Some(bomb) = self.active_explosives().get(index) {
            let due = bomb.detonate_at.saturating_sub(now) <= u64::from(MOVES_PER_TURN);
            if bomb.item.is_some() || bomb.position != p || due {
                index += 1;
                continue;
            }
            let catalog = self.map.catalog();
            let Some(kind) = catalog.item_kind(&bomb.item_id) else {
                index += 1;
                continue;
            };
            let traits = catalog.blast_traits(kind);
            let cookoff = traits.map(|t| &t.cookoff);
            let burst = cookoff
                .filter(|c| c.triggers() && sets_off(force, EXPLODES_AT))
                .and_then(|c| c.slot);
            let limit = self
                .item_definition(kind)
                .map_or(0, |d| i64::from(d.max_damage) * 1000);
            let durability = Durability {
                chip: traits.map_or(2, |t| t.chip),
                wear: 0,
                limit: if traits.is_some_and(|t| !t.breakable) {
                    0
                } else {
                    limit
                },
                revives: false,
                per_quarter: None,
            };
            let gone =
                burst.is_some() || fate(force, &durability, rng.uniform()) == Fate::Destroyed;
            if !gone {
                index += 1;
                continue;
            }
            if let Some(state) = &mut self.ranged {
                state.explosives.remove(index);
            }
            self.note_destroyed(kind, p);
            if let Some(burst) = burst {
                queue.push_item(p, burst, KillCredit::Survivor);
            }
        }
    }

    /// A body that could rise again is pulped. BN can also destroy a body
    /// for good, but here it stays on record.
    fn blast_bodies(&mut self, p: Point, force: u16, rng: &mut Random) {
        let bodies: Vec<_> = self
            .corpses()
            .filter(|c| c.position == p && !c.pulped && c.revive_at.is_some())
            .map(|c| (c.slot, c.monster.clone(), i64::from(c.damage)))
            .collect();
        for (slot, monster, wear) in bodies {
            let durability = Durability {
                chip: self.map.catalog().body_chip(&monster),
                wear,
                limit: 4000,
                revives: true,
                per_quarter: None,
            };
            if fate(force, &durability, rng.uniform()) == Fate::Kept {
                continue;
            }
            let yields = self.yields_enabled();
            if let Ok(Some(body)) = self.body_mut(slot) {
                body.smash(yields);
            }
        }
    }

    /// BN `map::bash_items`: glass breaks with even odds, whatever the force,
    /// and what it held stays.
    pub(in crate::world) fn shatter_items(&mut self, p: Point, rng: &mut Random) {
        for id in self.blast_item_ids(p) {
            let Some(item) = self.instance(id).filter(|i| i.position == Some(p)) else {
                continue;
            };
            let shatters = self
                .map
                .catalog()
                .blast_traits(item.kind)
                .is_some_and(|t| t.shatters);
            if !shatters
                || self.lit_charge(id).is_some()
                || self.holds_animal(id)
                || self.holds_folded_vehicle(id)
                || rng.below(2) != 0
            {
                continue;
            }
            self.drop_blast_contents(id, p, true);
            self.destroy_item(id, item.kind, p);
        }
    }

    /// The rounds of one load that go off, and how many are left. `None` if
    /// nothing of this kind goes off.
    fn set_off_load(
        &mut self,
        load: Load,
        at: Point,
        credit: KillCredit,
        rng: &mut Random,
        queue: &mut BlastQueue,
    ) -> Option<Load> {
        let cookoff = &self.map.catalog().blast_traits(load.kind)?.cookoff;
        if let Some(burst) = cookoff.slot.filter(|_| cookoff.triggers()) {
            queue.push_item(at, burst, credit);
            return Some(Load { count: 0, ..load });
        }
        if !cookoff.rounds || load.count == 0 {
            return None;
        }
        for &burst in &cookoff.bursts {
            queue.push_item(at, burst, credit);
        }
        self.cookoff_effects(load.kind, at);
        let gone = 1 + rng.below(u64::from(load.count)) as u16;
        Some(Load {
            count: load.count - gone,
            ..load
        })
    }

    /// BN `item::detonate` for what lies on the ground. It is the only place
    /// that sets off ground items, and it does not ask for the force: the
    /// caller did. Fire never calls it. True if something went off.
    pub(in crate::world) fn detonate_ground(
        &mut self,
        id: u64,
        at: Point,
        credit: KillCredit,
        rng: &mut Random,
        queue: &mut BlastQueue,
    ) -> bool {
        let Some(item) = self.instance(id) else {
            return false;
        };
        let Some(traits) = self.map.catalog().blast_traits(item.kind) else {
            return false;
        };
        let cookoff = &traits.cookoff;
        if let Some(burst) = cookoff.slot {
            queue.push_item(at, burst, credit);
            self.destroy_item(id, item.kind, at);
            return true;
        }
        if cookoff.rounds {
            let Some(count) = self.pack_charges(id) else {
                return false;
            };
            for &burst in &cookoff.bursts {
                queue.push_item(at, burst, credit);
            }
            let gone = 1 + rng.below(u64::from(count.max(1))) as u16;
            self.note_destroyed(item.kind, at);
            for _ in 0..gone {
                self.spend_portion(id);
            }
            self.cookoff_effects(item.kind, at);
            return true;
        }
        let held = self.blast_held(id);
        let mut left = Vec::new();
        let mut any = false;
        let magazine = held.magazine.and_then(|(_, load)| load);
        for load in [magazine, held.rounds, held.liquid].into_iter().flatten() {
            if let Some(rest) = self.set_off_load(load, at, credit, rng, queue) {
                any = true;
                left.push(rest);
            }
        }
        let inside: Vec<_> = self
            .nested(id)
            .filter(|it| it.depth == 1)
            .map(|it| (it.id, it.kind))
            .collect();
        for (child, kind) in inside {
            if self.explodes_in_fire(child, kind) {
                self.unwrap_item(child, at);
                any |= self.detonate_ground(child, at, credit, rng, queue);
                // Rounds that did not go off stay on the square.
                if self.instance(child).is_some() {
                    self.settle_unwrapped(child, at);
                }
            }
        }
        if any {
            // The holder goes, with whatever else was in it.
            self.destroy_item(id, item.kind, at);
            for load in left {
                self.lay_load(at, load);
            }
        }
        any
    }
}

#[cfg(test)]
mod tests;
