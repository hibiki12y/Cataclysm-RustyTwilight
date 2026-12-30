//! A boomer bursts over its neighbors. The bile blinds, a huge boomer adds
//! glowing goo, and the pressure staggers creatures and breaks weak cover.
use crate::{
    random::Random,
    world::{items::has_flag, senses::square, CombatCondition},
    BodyPart, Cell, Direction, FieldKind, Item, Monster, MonsterDefinition, Point, World,
};

/// Strength of the pressure against windows, thin doors and furniture.
const FORCE: u16 = 10;
const VOLUME: u8 = 80;
/// Moves that every creature beside the burst loses.
pub(in crate::world) const BURST_DAZE: u32 = 250;
const GLOW_SECONDS: u16 = 240;

/// The two releases differ in the amount of bile, in how hard it is to keep
/// out of the eyes, and in the goo.
struct Burst {
    bile: u16,
    depth: u8,
    strength: u16,
    blind_seconds: u16,
    glows: bool,
}

impl Burst {
    fn read(name: &str) -> Option<Self> {
        match name {
            "BOOMER" => Some(Self {
                bile: 15,
                depth: 1,
                strength: 2,
                blind_seconds: 24,
                glows: false,
            }),
            "BOOMER_GLOW" => Some(Self {
                bile: 30,
                depth: 2,
                strength: 5,
                blind_seconds: 25,
                glows: true,
            }),
            _ => None,
        }
    }
}

impl MonsterDefinition {
    /// How many times one death of this creature staggers its neighbors.
    pub(in crate::world) fn bile_bursts(&self) -> u64 {
        let deaths = self.life.death_functions.iter();
        deaths.filter_map(|id| Burst::read(id)).count() as u64
    }
}

/// Compare one three-sided die per point. Bare skin has none and always loses.
pub(in crate::world) fn seeps_through(strength: u16, sealing: u16, rolls: &mut Random) -> bool {
    let mut dice = |n: u16| (0..n).map(|_| 1 + rolls.below(3)).sum::<u64>();
    dice(strength) > dice(sealing)
}

fn touches(a: Point, b: Point) -> bool {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) <= 1
}

impl World<'_> {
    pub(super) fn burst_bile(&mut self, actor: &Monster<'_>, def: &MonsterDefinition) {
        let bursts = def.life.death_functions.iter();
        for burst in bursts.filter_map(|id| Burst::read(id)) {
            let center = actor.position;
            let mut rolls = self.lifecycle_rolls(actor.spawn_index, self.elapsed_moves, b"bile");
            self.noise(center, VOLUME, self.elapsed_moves);
            // The young of this creature already have their squares.
            let young = def.death_spawn().is_some();
            if self.settlement_enabled() {
                for p in square(&self.map, center, 1).collect::<Vec<_>>() {
                    self.rattle_cover(p, young, &mut rolls);
                }
            }
            self.stagger_neighbors(center, !young, &mut rolls);
            self.splash_survivor(center, &burst, &mut rolls);
            if burst.glows {
                self.splash_residents(center, &burst, &mut rolls);
            }
            self.spread_release(actor, FieldKind::Bile, burst.bile, burst.depth);
        }
    }

    /// Lend the dice of this death to the ordinary bash, so the survivor's
    /// own bashing rolls stay where they were. A bridge holds as long as
    /// somebody on it would have no footing below.
    fn rattle_cover(&mut self, p: Point, young: bool, rolls: &mut Random) {
        let Ok((rest, bash)) = self.bash_result(p, false) else {
            return;
        };
        if bash.min > FORCE || self.vehicle_at(p).is_some() || !self.keeps_footing(p, rest, young) {
            return;
        }
        let state = self.settlement.as_mut().expect("settlement");
        let kept = std::mem::replace(&mut state.rolls, *rolls);
        // Debris that does not fit leaves the cover standing.
        let _ = self.bash_with_force(p, FORCE);
        let state = self.settlement.as_mut().expect("settlement");
        *rolls = std::mem::replace(&mut state.rolls, kept);
    }

    /// Whether everybody on this square, or about to be born there, could
    /// stay if it turned into the given cell. People need a floor or shallow
    /// water, and so does the center of a camp.
    fn keeps_footing(&self, p: Point, cell: Cell<'_>, young: bool) -> bool {
        let people = young
            || p == self.player
            || self.npc_at(p).is_some()
            || self.camp().is_some_and(|camp| camp.position == p);
        let mut monsters = self.zombies.iter().filter(|m| m.position == p).peekable();
        if !people && monsters.peek().is_none() {
            return true;
        }
        self.map.supported(cell)
            && cell.move_cost().is_some()
            && !(people && has_flag(cell, "DEEP_WATER"))
            && monsters.all(|m| m.definition.map_or(true, |d| d.allows_water_depth(cell)))
    }

    /// A ridden animal acts on the rider's time and stays under the rider.
    fn stagger_neighbors(&mut self, center: Point, room: bool, rolls: &mut Random) {
        for slot in self.affected_monsters(|m| touches(m.position, center)) {
            if self.ridden_slot() == Some(slot) {
                continue;
            }
            let index = self.monster_index(slot).expect("living neighbor");
            if rolls.below(10) == 0 && room && self.airborne != Some(slot) {
                self.stumble(index, rolls);
            }
            self.zombies[index].charge_moves(BURST_DAZE);
        }
    }

    fn stumble(&mut self, index: usize, rolls: &mut Random) {
        let from = self.zombies[index].position;
        let free: Vec<_> = Direction::ALL
            .into_iter()
            .filter_map(|dir| from.neighbor(dir))
            .filter(|&p| self.has_footing(index, p))
            .collect();
        if free.is_empty() {
            return;
        }
        let actor = &mut self.zombies[index];
        actor.position = free[rolls.below(free.len() as u64) as usize];
        actor.timers.release_grip();
        self.enter_monster_web(index);
        self.check_leash_range(index);
    }

    /// Creatures stagger only over ground that cannot hurt them. Those that
    /// would sink stay ashore.
    fn has_footing(&self, index: usize, to: Point) -> bool {
        let actor = &self.zombies[index];
        let from = actor.position;
        let wet = |p| {
            self.map
                .at(p)
                .is_some_and(|c| c.terrain.flags.contains("SWIMMABLE"))
        };
        let able = actor
            .definition
            .or_else(|| self.monster_definition(actor.kind))
            .map_or(true, |def| {
                let has = |flags: &[&str]| flags.iter().any(|&f| def.flags.contains(f));
                let sinks = has(&["NO_BREATHE"]) && !has(&["SWIMS", "AQUATIC"]);
                !has(&["STATIONARY", "IMMOBILE"])
                    && (!sinks || !wet(to) || wet(from))
                    && self.map.at(to).is_some_and(|c| def.allows_water_depth(c))
            });
        able && to != self.player
            && self.map.step_cost(from, to, self.distance).is_some()
            && self.npc_at(to).is_none()
            && self.vehicle_at(to).is_none()
            && !self.zombies.iter().any(|m| m.position == to)
            && !self.hostile_trap(to)
    }

    /// Closed goggles or a working mask keep the bile out of the eyes. The
    /// goo needs only one uncovered part of the body.
    fn splash_survivor(&mut self, center: Point, burst: &Burst, rolls: &mut Random) {
        if self.hp == 0
            || !self.combat_effects_enabled()
            || !touches(self.player, center)
            || self.sealed_seat()
        {
            return;
        }
        let now = self.elapsed_moves;
        if seeps_through(burst.strength, self.sealing(BodyPart::Eyes), rolls) {
            self.inflict(CombatCondition::Blinded, now, burst.blind_seconds);
        }
        if burst.glows && self.goo_sticks(|part| self.sealing(part), rolls) {
            self.inflict(CombatCondition::Glowing, now, GLOW_SECONDS);
        }
    }

    /// Two to four splashes, until the first one sticks.
    pub(in crate::world) fn goo_sticks(
        &self,
        sealing: impl Fn(BodyPart) -> u16,
        rolls: &mut Random,
    ) -> bool {
        let mut splashes = 0;
        while splashes < 2 + rolls.below(3) {
            splashes += 1;
            let part = self.splashed_part(rolls);
            if seeps_through(4, sealing(part), rolls) {
                return true;
            }
        }
        false
    }

    /// In BN the bile of a huge boomer hits everybody in reach, but that of
    /// an ordinary one only the survivor.
    fn splash_residents(&mut self, center: Point, burst: &Burst, rolls: &mut Random) {
        let splashed: Vec<_> = self
            .npcs()
            .filter(|n| n.alive() && n.zone == self.active_zone() && touches(n.position, center))
            .filter(|n| {
                !(self.npc_in_vehicle(n.id) && self.vehicle_mount_flag(n.position, "NOFIELDS"))
            })
            .map(|n| n.id)
            .collect();
        for id in splashed {
            if seeps_through(
                burst.strength,
                self.resident_sealing(id, BodyPart::Eyes),
                rolls,
            ) {
                self.soil_resident(id, CombatCondition::Blinded);
            }
            if self.goo_sticks(|part| self.resident_sealing(id, part), rolls) {
                self.soil_resident(id, CombatCondition::Glowing);
            }
        }
    }

    /// Only a sealed cabin keeps fields and bile out. A roof does not.
    fn sealed_seat(&self) -> bool {
        self.in_vehicle() && self.vehicle_mount_flag(self.player, "NOFIELDS")
    }

    fn splashed_part(&self, rolls: &mut Random) -> BodyPart {
        let weights = self.map.catalog().hit_weights().map(u64::from);
        let mut ticket = rolls.below(weights.iter().sum());
        BodyPart::ALL
            .into_iter()
            .zip(weights)
            .find_map(|(part, weight)| {
                let hit = ticket < weight;
                ticket = ticket.saturating_sub(weight);
                hit.then_some(part)
            })
            .expect("a positive weight contains the ticket")
    }

    /// Environmental protection of one part. Headgear also shields the eyes.
    pub(in crate::world) fn sealing(&self, part: BodyPart) -> u16 {
        let eyes = part == BodyPart::Eyes;
        let implants = self.implant_sealing(part);
        if let Some(gear) = self.environmental_protection().filter(|_| eyes) {
            return gear.eyes.saturating_add(implants);
        }
        let lids = if eyes && self.has_mutation("SEESLEEP") {
            8
        } else {
            0
        };
        self.worn_armor_ids()
            .filter_map(|id| {
                let damage = self.armor_damage(id).unwrap_or(0);
                self.garment_sealing(self.instance(id)?.kind, damage, part)
            })
            .fold(implants + lids, u16::saturating_add)
    }

    pub(in crate::world) fn resident_sealing(&self, id: u32, part: BodyPart) -> u16 {
        let gear = self.npc(id).and_then(|n| n.gear.as_ref());
        gear.into_iter()
            .flat_map(|gear| &gear.worn)
            .filter_map(|&id| {
                let damage = self.cargo_damage(id).unwrap_or(0);
                self.garment_sealing(self.cargo_item(id)?.kind, damage, part)
            })
            .fold(0, u16::saturating_add)
    }

    fn garment_sealing(&self, kind: Item, damage: u32, part: BodyPart) -> Option<u16> {
        let stats = self.armor_stats(kind)?;
        let covers = stats.covers(part) || part == BodyPart::Eyes && stats.covers(BodyPart::Head);
        covers.then_some(())?;
        Some(self.armor_profile(kind)?.environmental_protection(damage))
    }
}
