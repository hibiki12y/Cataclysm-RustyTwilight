//! Detonate throw-activated tools on the world clock. Blast pressure and
//! fragments use separate ranges, damage channels and armor multipliers.

mod cookoff;
mod damage;
mod fling;
mod sights;

pub(in crate::world) use damage::{Contact, Frame};
pub use sights::{BlastKind, BlastSight, BombCry, BombSound};

use super::{ActiveExplosive, RangedReport};
use crate::{
    catalog::Burst,
    character::StartingItem,
    random::Random,
    world::{death::KillCredit, mood::Culprit},
};
use crate::{
    AttackReport, AttackSource, BodyPart, Combatant, DamageReport, DamageType, DamageUnit,
    ExplosionStats, HitResult, Outcome, Point, World, MOVES_PER_TURN,
};
use std::collections::{BTreeSet, VecDeque};

/// A queue belongs to one attack or hazard. Only a committed death can
/// append a wave, and that actor is gone before the wave can hit anyone.
#[derive(Default)]
pub(in crate::world) struct BlastQueue {
    waiting: VecDeque<Blast>,
    /// Blasts of this queue that have started.
    started: usize,
    /// What a death leaves only when its blast is over.
    after: Vec<(Point, Vec<StartingItem>)>,
    /// BN holds blasts back while it processes the items on the ground, so a
    /// death there drops everything before its blast.
    pub(in crate::world) drops_first: bool,
    /// Squares whose trap this chain of blasts has already set off.
    smashed: BTreeSet<(u16, u16)>,
}

struct Blast {
    center: Point,
    stats: ExplosionStats,
    source: Source,
    /// Fire stays on the ground.
    fiery: bool,
    /// Overrides the default blast loudness (e.g. 71 for incendiary grenade).
    volume: Option<u8>,
}

enum Source {
    Survivor,
    /// A trap or a vehicle. It plays as `Survivor`, but BN gives the blast no
    /// source, so its dead are not the survivor's kills.
    Nobody,
    /// An item that a blast set off. BN credits whoever lit it.
    Item(KillCredit),
    Monster {
        id: String,
        rolls: Random,
        unseen: bool,
    },
}

impl Source {
    fn report(&self, defender: Combatant) -> AttackReport {
        let mut report = blast_report(defender);
        if let Self::Monster { id, unseen, .. } = self {
            report.attacker = Combatant::Monster(id.clone());
            report.unseen_attacker = *unseen;
        }
        report
    }
}

impl World<'_> {
    /// Whom the mood of a monster blames for a blast: BN's source of it. An
    /// item that went off counts for who set off the chain.
    fn blast_culprit(&self, source: &Source) -> Culprit {
        match source {
            Source::Survivor | Source::Item(KillCredit::Survivor) => Culprit::Character,
            Source::Nobody | Source::Item(_) => Culprit::Nobody,
            Source::Monster { id, .. } => self.culprit(&Combatant::Monster(id.clone())),
        }
    }
}

impl BlastQueue {
    pub(in crate::world) fn push(
        &mut self,
        id: &str,
        center: Point,
        stats: ExplosionStats,
        rolls: Random,
    ) {
        self.waiting.push_back(Blast {
            center,
            stats,
            fiery: false,
            volume: None,
            source: Source::Monster {
                id: id.to_owned(),
                rolls,
                unseen: false,
            },
        });
    }

    /// An item on the ground that a blast set off goes off after it.
    pub(in crate::world) fn push_item(&mut self, center: Point, burst: Burst, credit: KillCredit) {
        if self.waiting.len() < damage::DRAIN_LIMIT {
            self.waiting.push_back(Blast {
                center,
                stats: burst.stats,
                fiery: burst.fiery,
                volume: None,
                source: Source::Item(credit),
            });
        }
    }

    /// Set off the trap of a square once for the whole chain. False when this
    /// chain already did.
    pub(in crate::world) fn smash(&mut self, at: Point) -> bool {
        self.smashed.insert((at.x, at.y))
    }

    /// A mine that a blast set off goes off after it, with nobody to blame.
    pub(in crate::world) fn push_trap(&mut self, center: Point, stats: ExplosionStats) {
        self.push_fuel(center, stats, false);
    }

    /// A fuel tank explosion with nobody to blame and explicit `fiery` fire spawning.
    pub(in crate::world) fn push_fuel(
        &mut self,
        center: Point,
        stats: ExplosionStats,
        fiery: bool,
    ) {
        if self.waiting.len() < damage::DRAIN_LIMIT {
            self.waiting.push_back(Blast {
                center,
                stats,
                fiery,
                volume: None,
                source: Source::Nobody,
            });
        }
    }

    /// BN runs the EXPLODE blast, and all that it sets off, before the next
    /// death function drops its items.
    pub(in crate::world) fn drop_after(&mut self, at: Point, items: Vec<StartingItem>) {
        self.after.push((at, items));
    }

    pub(in crate::world) fn resolve(self, world: &mut World<'_>) {
        let frame = Frame::at(world.player);
        self.resolve_at(world, frame, world.elapsed_moves);
    }

    fn resolve_at(mut self, world: &mut World<'_>, frame: Frame, now: u64) {
        self.drain(world, frame, now);
        self.place_after(world, 0);
    }

    fn drain(&mut self, world: &mut World<'_>, frame: Frame, now: u64) {
        while let Some(wave) = self.waiting.pop_front() {
            if world.blast_damage_enabled() && self.started >= damage::DRAIN_LIMIT {
                break;
            }
            world.apply_blast(wave, now, frame, self);
        }
    }

    /// A death inside a blast, after `mark` drops were waiting. BN runs the
    /// whole queue inside that death, drops, and goes on with the outer blast.
    fn settle(&mut self, world: &mut World<'_>, frame: Frame, now: u64, mark: usize) {
        if self.after.len() > mark {
            // These drops must not be placed by a death that follows.
            let own = self.after.split_off(mark);
            self.drain(world, frame, now);
            self.after.extend(own);
            self.place_after(world, mark);
        }
    }

    fn place_after(&mut self, world: &mut World<'_>, mark: usize) {
        for (at, items) in self.after.split_off(mark) {
            // The death made sure that they can be placed.
            let _ = world.drop_monster_items(at, &[], &[], &[], &items);
        }
    }
}

fn wave(stats: ExplosionStats, distance: u16, size_penalty: i16) -> u16 {
    if stats.radius == 0 || distance > stats.radius {
        return 0;
    }
    let size = match size_penalty {
        30 => 0.5,
        15 => 0.8,
        -10 => 1.5,
        -20 => 2.0,
        _ => 1.0,
    };
    let scale = if distance > stats.radius / 2 {
        0.5
    } else {
        1.0
    };
    (f32::from(stats.damage) * size * scale) as u16
}

pub(super) fn blast_report(defender: Combatant) -> AttackReport {
    AttackReport {
        effects: Vec::new(),
        attacker: Combatant::Player,
        unseen_attacker: false,
        defender,
        technique: None,
        trajectory: None,
        aimed_mount: None,
        weapon_attack: None,
        spell: None,
        block: None,
        source: AttackSource::Blast,
        result: HitResult::Hit,
        attack_roll: 0,
        dodge_roll: 0,
        retaliation: false,
        mutation: None,
        part: None,
        damage: Vec::new(),
    }
}

impl World<'_> {
    pub(in crate::world) fn arm_explosive(
        &mut self,
        item_id: String,
        position: Point,
        stats: ExplosionStats,
        item: Option<u64>,
    ) {
        self.arm_explosive_with_rounds(item_id, position, stats, item, None);
    }

    pub(super) fn arm_explosive_with_rounds(
        &mut self,
        item_id: String,
        position: Point,
        stats: ExplosionStats,
        item: Option<u64>,
        rounds: Option<u8>,
    ) {
        if stats.fuse == 0 {
            self.detonate_tool(&item_id, position, stats, self.elapsed_moves, false);
            return;
        }
        let detonate_at = self
            .elapsed_moves
            .saturating_add(u64::from(stats.fuse) * u64::from(MOVES_PER_TURN));
        self.insert_explosive(ActiveExplosive {
            item_id,
            position,
            detonate_at,
            stats,
            item,
            rounds,
            ticks: None,
        });
    }

    fn insert_explosive(&mut self, bomb: ActiveExplosive) {
        let pending = &mut self.ranged_state().explosives;
        let index = pending.partition_point(|existing| existing.detonate_at <= bomb.detonate_at);
        pending.insert(index, bomb);
    }

    /// Stop the simulation at a fuse deadline or burning hiss even if it falls
    /// between whole seconds or in the middle of a long action.
    pub(in crate::world) fn until_detonation(&self, now: u64, slice: u32) -> u32 {
        let Some(next) = self.active_explosives().first() else {
            return slice;
        };
        let end = now.saturating_add(u64::from(slice));
        let stop = self.next_hiss(now, next.detonate_at.min(end));
        stop.saturating_sub(now).clamp(1, u64::from(slice)) as u32
    }

    pub(in crate::world) fn advance_explosives(&mut self, now: u64) {
        self.hiss(now);
        while self
            .active_explosives()
            .first()
            .is_some_and(|bomb| bomb.detonate_at <= now)
        {
            let bomb = self.ranged_state().explosives.remove(0);
            let tool = self.incendiaries_enabled().then(|| {
                let data = self.map.catalog();
                data.item_kind(&bomb.item_id)
                    .and_then(|kind| data.thrown_tool(kind))
            });
            if tool == Some(Some(crate::catalog::ThrownTool::FirecrackerPack)) {
                if let Some(next) = self.crackle(bomb.clone(), now) {
                    self.insert_explosive(next);
                } else {
                    let _ = self.spend_lit_item(bomb);
                }
                if self.hp == 0 {
                    return;
                }
                continue;
            }
            // A thrown charge lies where it fell. The survivor may hold an item.
            let carried = bomb
                .item
                .and_then(|id| self.instance(id))
                .is_some_and(|i| i.position.is_none());
            let Some(bomb) = self.spend_lit_item(bomb) else {
                continue;
            };
            self.detonate_tool(&bomb.item_id, bomb.position, bomb.stats, now, !carried);
            if tool == Some(Some(crate::catalog::ThrownTool::Incendiary)) {
                self.drop_incendiary_canister(&bomb.item_id, bomb.position, carried);
            }
            self.ranged_state().report = Some(RangedReport {
                projectile: bomb.item_id,
                target: bomb.position,
                impact: bomb.position,
                path: Vec::new(),
                explosion_radius: bomb.stats.radius,
                pellets: 0,
                thrown: None,
                burst: None,
                cover: None,
                grazed: false,
                turrets: Vec::new(),
            });
            if self.hp == 0 {
                return;
            }
        }
    }

    pub(in crate::world) fn detonate_tool(
        &mut self,
        id: &str,
        at: Point,
        stats: ExplosionStats,
        now: u64,
        on_ground: bool,
    ) {
        if self.incendiaries_enabled() {
            let tool = {
                let catalog = self.map.catalog();
                catalog
                    .item_kind(id)
                    .and_then(|kind| catalog.thrown_tool(kind))
            };
            if let Some(tool) = tool {
                self.set_off(tool, at, now);
                return;
            }
        }
        // Two bombs of one kind on one square draw their own cloud.
        let bomb = super::flash::Bomb {
            source: super::flash::BombSource::Survivor,
            salt: self.active_explosives().len() as u64,
            on_ground,
        };
        if self.detonate_payload(id, at, bomb, now) {
            return;
        }
        let catalog = self.map.catalog();
        let pulse = catalog
            .item_kind(id)
            .filter(|_| self.robot_pulses_enabled())
            .and_then(|kind| catalog.pulse_tool(kind));
        if let Some(tool) = pulse {
            self.apply_pulses(at, tool.radii, now, on_ground);
            if let Some(pressure) = tool.pressure {
                self.blast_at(at, pressure, now);
            }
        } else {
            self.blast_at(at, stats, now);
        }
    }

    /// ExplosionProcess::is_occluded uses impassability, independent of sight.
    pub(in crate::world) fn exposed(
        &self,
        center: Point,
        target: Point,
        radius: u16,
    ) -> Option<u16> {
        let distance = self.distance_to(center, target);
        if distance > radius
            || center
                .line_to(target)
                .any(|p| p != target && self.obstacle(p))
        {
            return None;
        }
        Some(distance)
    }

    /// A round that explodes where it lands.
    pub(in crate::world) fn fired_blast(
        &mut self,
        center: Point,
        stats: ExplosionStats,
        fiery: bool,
    ) {
        let frame = Frame::at(self.player);
        let source = Source::Survivor;
        self.blast_framed_fiery(center, stats, self.elapsed_moves, frame, fiery, source);
    }

    /// A blast of a charge that the survivor set off.
    pub(in crate::world) fn blast_at(&mut self, center: Point, stats: ExplosionStats, now: u64) {
        let frame = Frame::at(self.player);
        self.blast_framed_fiery(center, stats, now, frame, false, Source::Survivor);
    }
    /// An explosion that also sets things on fire.
    pub(in crate::world) fn fire_blast(
        &mut self,
        center: Point,
        power: f64,
        factor: f64,
        now: u64,
    ) {
        let stats = ExplosionStats::from_power(power, factor, false);
        let frame = Frame::at(self.player);
        self.blast_framed_fiery(center, stats, now, frame, true, Source::Survivor);
    }
    /// While a vehicle spans a gate the driver can still be on the other
    /// side. Use the actual seat relative to the wheel at detonation.
    pub(in crate::world) fn trap_blast(
        &mut self,
        center: Point,
        stats: ExplosionStats,
        now: u64,
        rider: Option<Point>,
    ) {
        let frame = Frame {
            rider,
            contact: None,
        };
        if !self.in_wave(crate::world::gates::COMBAT_STRANGE_TRAPS) {
            self.blast_framed(center, stats, now, frame);
            return;
        }
        // The trap that fired is spent: its own blast must not set it off again.
        let mut queue = BlastQueue::default();
        queue.smash(center);
        let blast = Blast {
            center,
            stats,
            source: Source::Nobody,
            fiery: false,
            volume: None,
        };
        self.apply_blast(blast, now, frame, &mut queue);
        queue.resolve_at(self, frame, now);
    }

    /// A blast at the instant that `frame` describes.
    pub(in crate::world) fn blast_framed(
        &mut self,
        center: Point,
        stats: ExplosionStats,
        now: u64,
        frame: Frame,
    ) {
        self.blast_framed_fiery(center, stats, now, frame, false, Source::Nobody);
    }

    /// A fiery blast with a custom loudness, used by the incendiary grenade.
    pub(super) fn incendiary_blast(
        &mut self,
        center: Point,
        stats: ExplosionStats,
        now: u64,
        volume: u8,
    ) {
        let mut queue = BlastQueue::default();
        let blast = Blast {
            center,
            stats,
            source: Source::Survivor,
            fiery: true,
            volume: Some(volume),
        };
        let frame = Frame::at(self.player);
        self.apply_blast(blast, now, frame, &mut queue);
        queue.resolve_at(self, frame, now);
    }

    fn blast_framed_fiery(
        &mut self,
        center: Point,
        stats: ExplosionStats,
        now: u64,
        frame: Frame,
        fiery: bool,
        source: Source,
    ) {
        let mut queue = BlastQueue::default();
        let blast = Blast {
            center,
            stats,
            source,
            fiery,
            volume: None,
        };
        self.apply_blast(blast, now, frame, &mut queue);
        queue.resolve_at(self, frame, now);
    }

    fn apply_blast(&mut self, blast: Blast, now: u64, frame: Frame, queue: &mut BlastQueue) {
        queue.started += 1;
        self.see_blast(&blast);
        // The reserved return square on a map hosting an edge attack is empty.
        // Its survivor is reached by the part of this wave on the next map.
        let frame = if self.zones.edge.is_some() {
            self.capture_edge_sight();
            Frame {
                rider: None,
                ..frame
            }
        } else {
            frame
        };
        let damaging = self.blast_damage_enabled();
        let Blast {
            center,
            stats,
            mut source,
            fiery,
            volume,
        } = blast;
        // The loudness of a death follows its own pressure. Tools and shells
        // keep the volume earlier campaigns were played with.
        let volume = volume.unwrap_or(match source {
            // BN counts the strongest part, and fire is less loud.
            Source::Survivor | Source::Nobody | Source::Item(_)
                if self.in_wave(crate::world::gates::COMBAT_ARMED_BOMBS) =>
            {
                let base = stats.damage.max(stats.fragment_damage);
                let extra = if fiery { 70 } else { 90 };
                base.saturating_add(extra).min(191) as u8
            }
            Source::Survivor | Source::Nobody | Source::Item(_) => 150,
            Source::Monster { .. } => stats.damage.saturating_add(90).min(191) as u8,
        });
        self.bomb_noise(center, volume, now, BombSound::Blast(volume));
        #[cfg(feature = "lua")]
        self.lua_explosion_start(center, stats.damage as i32, stats.radius as i32, fiery);
        if damaging {
            if let Source::Monster { unseen, .. } = &mut source {
                *unseen = self.attacker_unseen(center);
            }
            let blast = Blast {
                center,
                stats,
                source,
                fiery,
                volume: None,
            };
            self.blast_surroundings(blast, now, frame, queue);
            queue.waiting.truncate(damage::DRAIN_LIMIT);
            self.apply_nuclear_tear(center, stats.damage, stats.radius);
            return;
        }
        if let Source::Monster { rolls, unseen, .. } = &mut source {
            // The pressure below may open the view or fill it with smoke.
            *unseen = self.attacker_unseen(center);
            self.pressure_front(center, stats, *rolls);
        } else if self.environment.is_some() && stats.damage > 0 && self.hp > 0 {
            let _ = self.add_field(
                center,
                crate::FieldKind::Smoke,
                if stats.radius >= 3 { 2 } else { 1 },
            );
        }
        let extent = stats.radius.max(stats.fragment_range);
        // BN lets pressure penetrate 0.4 points of a monster's armor and
        // truncates the result, so whole points stop in full. Earlier rules
        // applied the 40% armor of the survivor's limbs instead.
        let full_armor = self.death_blasts_enabled();
        // Everybody is hit at once, as they stood when the blast went off. The
        // loop below follows the order of the creatures. A boomer that dies in
        // it may push others or break their cover, but that comes too late.
        let caught: Vec<_> = self
            .zombies
            .iter()
            .filter_map(|m| {
                let distance = self.exposed(center, m.position, extent)?;
                Some((m.spawn_index, distance))
            })
            .collect();
        let rider = if self.zones.edge.is_some() {
            self.edge_blast_distance(center, extent)
        } else {
            frame.rider.and_then(|p| self.exposed(center, p, extent))
        };
        for (slot, distance) in caught {
            let Some(index) = self.monster_index(slot) else {
                continue;
            };
            let actor = &self.zombies[index];
            let seen = self.zones.edge.is_none() || self.can_see(actor.position);
            let defenses = self.monster_defenses(actor);
            let profile = defenses.as_deref();
            let mut report = source.report(Combatant::Monster(actor.kind.id().to_owned()));
            let mut hit = |kind, raw: u16, fragment: bool| {
                if raw == 0 {
                    return;
                }
                let armor = profile.map_or(0, |m| m.resistance(kind));
                let dealt = if profile.is_some_and(|m| m.immune(kind)) {
                    0
                } else if fragment {
                    stats.fragment_after_armor(armor)
                } else {
                    let stopped = if full_armor {
                        u64::from(armor)
                    } else {
                        (u64::from(armor) * 4).div_ceil(10)
                    };
                    u64::from(raw).saturating_sub(stopped) as u16
                };
                report.damage.push(DamageReport {
                    kind,
                    raw,
                    dealt,
                    blocked: raw - dealt,
                    flared: crate::world::Flared::None,
                });
            };
            if distance <= stats.fragment_range {
                hit(stats.fragment_type, stats.fragment_damage, true);
            }
            hit(
                DamageType::Bash,
                wave(stats, distance, profile.map_or(0, |m| m.size_penalty)),
                false,
            );
            if !report.damage.is_empty() {
                let by = self.blast_culprit(&source);
                let health = actor.hp;
                let outcome = self.land_harm(index, by, |world| match source {
                    Source::Survivor => world.damage_monster(index, &mut report, queue),
                    Source::Nobody => {
                        let credit = KillCredit::Shared;
                        world.damage_monster_as(index, &mut report, credit, queue)
                    }
                    // Only the rules that damage surroundings set off items.
                    Source::Item(_) | Source::Monster { .. } => {
                        let damage = report.impact_damage();
                        report.cap_damage(health);
                        world.hit_in(index, damage, KillCredit::Other, queue)
                    }
                });
                if seen && self.combat_enabled() && outcome != Outcome::Blocked {
                    self.combat_state().record(report);
                }
            }
        }
        if let Some(distance) = rider {
            if !self.combat_enabled() {
                // A simple world has a single health pool and no worn armor.
                self.with_survivor_area(|world| {
                    world.receive_damage(
                        BodyPart::Torso,
                        wave(stats, distance, 0),
                        crate::InjuryKind::Bash,
                    );
                });
                return;
            }
            self.with_survivor_area(|world| {
                // BN applies fragments before pressure and rolls the latter separately
                // for vital parts (50–100%) and limbs (75–125%).
                if distance <= stats.fragment_range && stats.fragment_damage > 0 {
                    for part in BodyPart::MAIN {
                        world.blast_part(
                            &source,
                            part,
                            stats.fragment_type,
                            stats.fragment_damage,
                            stats.fragment_armor_percent,
                        );
                    }
                }
                let base = u32::from(wave(stats, distance, 0));
                if base > 0 {
                    for part in BodyPart::MAIN {
                        let (low, high, armor) = if part.is_vital() {
                            (base / 2, base, 50)
                        } else {
                            (base * 3 / 4, base * 5 / 4, 40)
                        };
                        let rolls = match &mut source {
                            Source::Survivor | Source::Nobody | Source::Item(_) => {
                                &mut world.ranged_state().rolls
                            }
                            Source::Monster { rolls, .. } => rolls,
                        };
                        let damage = low + rolls.below(u64::from(high - low) + 1) as u32;
                        world.blast_part(
                            &source,
                            part,
                            DamageType::Bash,
                            damage.min(u32::from(u16::MAX)) as u16,
                            armor,
                        );
                    }
                }
            });
        }
        self.apply_nuclear_tear(center, stats.damage, stats.radius);
    }

    /// A breach opens the line to the next ring before exposure is
    /// evaluated. A wall that holds still shields actors directly behind it.
    fn pressure_front(&mut self, center: Point, stats: ExplosionStats, mut pattern: Random) {
        let mut squares: Vec<_> = self
            .nearby_squares(center, stats.radius)
            .filter_map(|p| {
                let d = self.distance_to(center, p);
                (d <= stats.radius).then_some((d, p.y, p.x))
            })
            .collect();
        squares.sort_unstable();
        let mut smoke = Vec::new();
        // Vary the fringe and the debris without consuming any of the
        // victim's damage rolls.
        let mut debris = Random(pattern.0 ^ 0x6465_6272_6973_0000);
        pattern.0 ^= 0x736d_6f6b_6500_0000;
        for (d, y, x) in squares {
            let p = Point { x, y };
            if self.exposed(center, p, stats.radius).is_none() || self.vehicle_obstacle(p) {
                continue;
            }
            if self.settlement_enabled() {
                self.breach_cover(p, wave(stats, d, 0), &mut debris);
            }
            if self.environment.is_some()
                && self
                    .map
                    .resident(p)
                    .is_some_and(|c| c.move_cost().is_some())
                && (d <= 1 || pattern.below(8) == 0)
            {
                smoke.push((p, 3));
            }
        }
        self.place_field_area(crate::FieldKind::Smoke, smoke);
    }

    fn blast_part(
        &mut self,
        source: &Source,
        part: BodyPart,
        kind: DamageType,
        amount: u16,
        armor: u16,
    ) {
        if amount == 0 {
            return;
        }
        self.resolve_incoming(
            source.report(Combatant::Player),
            part,
            vec![DamageUnit {
                kind,
                amount,
                penetration: 0,
            }],
            false,
            Some(armor),
            Default::default(),
        );
    }
}
