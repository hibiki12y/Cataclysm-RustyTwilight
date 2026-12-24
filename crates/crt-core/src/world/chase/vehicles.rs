//! Monsters and vehicles: they bash what blocks them, walk onto open mounts
//! and, with `PUSH_VEH`, shove a light vehicle aside (BN `monmove.cpp`,
//! `bash_at`, `group_bash_skill`, `move_to` and `shove_vehicle`).
use super::{Point, World, Zombie};
use crate::world::vehicles::ShoveRefusal;
use crate::{gates, random::Random, AttackReport, Combatant, DamageReport, DamageType, Distance};

const TAG: u64 = 0x6d6f_6e73_7665_6869;
const PERCENT: u64 = 100;

/// What a monster of one size can shove.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Push {
    factor: u64,
    least: u32,
    /// Largest share of its durability that a scratched part loses.
    percent: u64,
}

impl Push {
    /// `None` for tiny and small monsters and for vehicles that are too heavy.
    pub fn of(size_penalty: i16, mass_mg: u64) -> Option<Self> {
        let (limit, factor, least, percent) = match size_penalty {
            0 => (500_000_000, 20, 150, 1),
            -10 => (1_000_000_000, 8, 100, 3),
            -20 => (2_000_000_000, 4, 50, 5),
            _ => return None,
        };
        (mass_mg < limit).then_some(Self {
            factor,
            least,
            percent,
        })
    }

    /// `factor` moves for each 10 kg, at least `least`.
    pub fn moves(self, mass_mg: u64) -> u32 {
        let moves = self.factor.saturating_mul(mass_mg) / 10_000_000;
        u32::try_from(moves).unwrap_or(u32::MAX).max(self.least)
    }
}

/// The squares behind and beside a basher whose helpers can add force, as BN
/// `get_bashing_zone` builds them: rows of three, the first one the basher's.
/// BN truncates `5 * 0.707` toward zero on map coordinates, so a diagonal row
/// count depends on the direction. `basher` must be next to `target`.
pub(super) fn bashing_zone(target: Point, basher: Point) -> Vec<Point> {
    let sign = |a: u16, b: u16| (i32::from(b) - i32::from(a)).signum();
    let (dx, dy) = (sign(target.x, basher.x), sign(target.y, basher.y));
    let reach = |d: i32| match (dx != 0 && dy != 0, d) {
        (_, 0) => 0,
        (false, d) => d * 5,
        (true, d) if d > 0 => 3,
        (true, _) => -4,
    };
    let shift = |p: Point, x: i32, y: i32| {
        Some(Point {
            x: u16::try_from(i32::from(p.x) + x).ok()?,
            y: u16::try_from(i32::from(p.y) + y).ok()?,
        })
    };
    let mut path = vec![basher];
    if let Some(end) = shift(basher, reach(dx), reach(dy)) {
        path.extend(basher.line_to(end));
    }
    let mut zone = Vec::new();
    let mut previous = target;
    for p in path {
        zone.push(p);
        // BN `squares_in_direction`: the two squares across the direction.
        let step = |a: u16, b: u16| i32::from(b) - i32::from(a);
        let (sx, sy) = (step(previous.x, p.x), step(previous.y, p.y));
        let sides = if sx == 0 {
            [shift(previous, 1, sy), shift(previous, -1, sy)]
        } else if sy == 0 {
            [shift(previous, sx, 1), shift(previous, sx, -1)]
        } else {
            [shift(previous, 0, sy), shift(previous, sx, 0)]
        };
        zone.extend(sides.into_iter().flatten());
        previous = p;
    }
    zone
}

impl World<'_> {
    pub(in crate::world) fn monsters_meet_vehicles(&self) -> bool {
        self.in_wave(gates::COMBAT_MONSTER_VEHICLES)
    }

    /// The cost of a step from or onto a vehicle, `None` if it is closed. A
    /// monster can leave a blocked mount, which then costs nothing.
    pub(super) fn boarding_cost(&self, actor: &Zombie, from: Point, to: Point) -> Option<u32> {
        let dest = match self.vehicle_at(to) {
            Some(v) => {
                if actor.has_monster_flag("AQUATIC") && self.mount_has(to, "BOARDABLE") {
                    return None;
                }
                self.vehicle_foothold(&self.map, v, to)?
            }
            None => {
                let dest = self.map.standing_cost(to)?;
                if let Some(def) = actor.definition {
                    if !def.allows_water_depth(self.map.at(to)?) {
                        return None;
                    }
                }
                dest
            }
        };
        if self.hazard_fields_enabled() && self.avoids_field(actor, to) {
            return None;
        }
        let source = match self.vehicle_at(from) {
            Some(v) => self.vehicle_foothold(&self.map, v, from).unwrap_or(0),
            None => self.map.standing_cost(from)?,
        };
        let diagonal = from.x != to.x && from.y != to.y;
        Some(self.distance.cost(source, dest, diagonal).max(1))
    }

    /// BN `rl_dist`, rounded with circular distances.
    fn monster_distance(&self, a: Point, b: Point) -> u32 {
        let (dx, dy) = (u32::from(a.x.abs_diff(b.x)), u32::from(a.y.abs_diff(b.y)));
        match self.distance {
            Distance::Circular => f64::from(dx * dx + dy * dy).sqrt().round() as u32,
            Distance::Square => dx.max(dy),
        }
    }

    /// BN `group_bash_skill`: a `GROUP_BASH` monster adds the strength of every
    /// such monster in the zone behind it, divided by its distance, as long as
    /// the line from the target to that helper holds only `GROUP_BASH` ones.
    pub(in crate::world) fn bashing_force(&self, index: usize, target: Point) -> u16 {
        let actor = &self.zombies[index];
        let Some(def) = self.monster_definition(actor.kind) else {
            return 0;
        };
        if !def.flags.contains("GROUP_BASH") {
            return def.bashing_strength();
        }
        let helper = |at: Point| {
            self.zombies
                .iter()
                .find(|m| m.position == at)
                .and_then(|m| self.monster_definition(m.kind))
                .filter(|d| d.flags.contains("GROUP_BASH"))
        };
        let force = bashing_zone(target, actor.position)
            .into_iter()
            .filter_map(|candidate| {
                let mut last = None;
                for at in target.line_to(candidate) {
                    last = Some(helper(at)?);
                }
                let distance = self.monster_distance(candidate, target).max(1);
                Some(u32::from(last?.bashing_strength()) / distance)
            })
            .fold(0_u32, u32::saturating_add);
        u16::try_from(force).unwrap_or(u16::MAX)
    }

    /// A monster that is not aquatic bashes with half the force in deep water.
    pub(in crate::world) fn wading_force(&self, index: usize, force: u16) -> u16 {
        let actor = &self.zombies[index];
        let deep = self
            .map
            .at(actor.position)
            .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"));
        if deep && !actor.has_monster_flag("AQUATIC") {
            force / 2
        } else {
            force
        }
    }

    /// Random numbers of one action which move no saved stream.
    fn vehicle_rolls(&self, index: usize, now: u64, salt: u64) -> Random {
        let actor = &self.zombies[index];
        let spent = actor.credit.wrapping_add(actor.move_debt_hundredths());
        let mut rolls = Random(self.combat.0 ^ TAG);
        for value in [now, actor.spawn_index as u64, spent, salt] {
            rolls = Random(rolls.next() ^ value);
        }
        rolls
    }

    /// The blow of `bash_at` on a mount that blocks: it lands on a random
    /// working part of the mount, armor and resistance included. True if the
    /// action is used or waits for moves.
    pub(in crate::world) fn bash_vehicle(&mut self, index: usize, at: Point, now: u64) -> bool {
        let Some(id) = self.blocking_vehicle(at) else {
            return false;
        };
        let force = self.wading_force(index, self.bashing_force(index, at));
        let slot = self.zombies[index].spawn_index;
        let mut rolls = self.vehicle_rolls(index, now, 0);
        if !self.zombies[index].spend(100) {
            return true;
        }
        let parts = self.working_parts(id, at);
        if !parts.is_empty() {
            let part = parts[rolls.below(parts.len() as u64) as usize];
            let before = self.mount_health(id, at);
            if self
                .damage_vehicle_part(id, part, DamageType::Bash, force)
                .is_ok()
            {
                let loss = before.saturating_sub(self.mount_health(id, at));
                let loss = u16::try_from(loss).unwrap_or(u16::MAX);
                if loss > 0 {
                    self.record_vehicle_blow(slot, id, force, loss);
                }
            }
        }
        self.noise(at, 70, now);
        true
    }

    /// Only blows that do damage are on record, or a zombie at a car door
    /// would fill the save during a night.
    fn record_vehicle_blow(&mut self, slot: usize, vehicle: u32, force: u16, loss: u16) {
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let actor = &self.zombies[index];
        let mut report = AttackReport::landed(
            Combatant::Monster(actor.kind.id().to_owned()),
            Combatant::Vehicle(vehicle),
        );
        report.unseen_attacker = self.attacker_unseen(actor.position);
        report.damage.push(DamageReport {
            kind: DamageType::Bash,
            // Armor that is hit twice can lose more than the force.
            raw: force.max(loss),
            blocked: force.saturating_sub(loss),
            dealt: loss,
            flared: crate::world::combat::Flared::None,
        });
        self.record_blow(report);
    }

    /// A friendly monster on a `BOARDABLE` mount of a moving vehicle does
    /// nothing in its turn.
    pub(super) fn rides_idly(&self, index: usize) -> bool {
        let actor = &self.zombies[index];
        self.monsters_meet_vehicles()
            && actor.timers.friendly_until.is_some()
            && self
                .vehicle_at(actor.position)
                .is_some_and(|v| v.speed != 0)
            && self.mount_has(actor.position, "BOARDABLE")
    }

    /// BN `walk_move` makes a mech shove the vehicle in its way, by the
    /// limits of a monster of its size.
    pub(in crate::world) fn mech_push(
        &mut self,
        id: u32,
        by: (i8, i8),
    ) -> Result<(), ShoveRefusal> {
        let index = self.ridden_index().ok_or(ShoveRefusal::Disabled)?;
        let actor = &self.zombies[index];
        if !actor.has_monster_flag("PUSH_VEH") {
            return Err(ShoveRefusal::Disabled);
        }
        let mass = self.shoved_mass(id).ok_or(ShoveRefusal::Blocked)?;
        let push = self
            .monster_definition(actor.kind)
            .and_then(|d| Push::of(d.combat.size_penalty, mass))
            .ok_or(ShoveRefusal::MechTooWeak)?;
        let mut rolls = self.vehicle_rolls(index, self.elapsed_moves, 1);
        if !self.nudge_vehicle(id, by) {
            return Err(ShoveRefusal::Blocked);
        }
        self.zombies[index].charge_moves(push.moves(mass));
        self.scratch_vehicle(id, push.percent.min(PERCENT), &mut rolls);
        Ok(())
    }

    /// BN `execute_action` shoves before it moves. As in BN the monster acts
    /// with any moves left and owes the rest. True if this did the move of the
    /// action.
    pub(super) fn shove_and_step(
        &mut self,
        index: usize,
        goal: (i32, i32),
        next: Point,
        now: u64,
    ) -> bool {
        let actor = &self.zombies[index];
        let (from, slot) = (actor.position, actor.spawn_index);
        if !self.monsters_meet_vehicles()
            || goal == (i32::from(next.x), i32::from(next.y))
            || !actor.has_monster_flag("PUSH_VEH")
        {
            return false;
        }
        let Some(id) = self.vehicle_at(next).map(|v| v.id) else {
            return false;
        };
        // It does not shove what it stands on.
        if self.vehicle_at(from).is_some_and(|v| v.id == id) {
            return false;
        }
        let Some(mass) = self.shoved_mass(id) else {
            return false;
        };
        let Some(push) = self
            .monster_definition(actor.kind)
            .and_then(|d| Push::of(d.combat.size_penalty, mass))
        else {
            return false;
        };
        let mut rolls = self.vehicle_rolls(index, now, 1);
        let seen = self.can_see(from).then(|| actor.kind.id().to_owned());
        if let Some(monster) = seen {
            self.tell_shove(monster, id);
        }
        self.zombies[index].charge_moves(push.moves(mass));
        let toward = |a: u16, b: i32| (b - i32::from(a)).signum() as i8;
        self.nudge_vehicle(id, (toward(next.x, goal.0), toward(next.y, goal.1)));
        self.scratch_vehicle(id, push.percent.min(PERCENT), &mut rolls);
        let Some(index) = self.monster_index(slot).filter(|_| self.hp > 0) else {
            return true;
        };
        // Another mount can lie on the square now.
        let step = self
            .monster_step_cost(&self.zombies[index], from, next)
            .filter(|_| next != self.player && !self.zombies.iter().any(|z| z.position == next));
        let actor = &mut self.zombies[index];
        match step {
            Some(cost) => {
                actor.charge_moves(cost);
                actor.position = next;
                actor.finish_rally(now);
                self.on_monster_trap(index, now);
            }
            None => actor.charge_moves(100),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    /// The limits and move costs of BN `shove_vehicle` for each size, with
    /// masses in milligrams: the limit is exclusive and the least cost holds
    /// for light vehicles. The brute and motorcycle numbers are measured in BN.
    #[test]
    fn a_shove_costs_moves_by_size_and_mass() {
        let cost =
            |size, kg: u64| Push::of(size, kg * 1_000_000).map(|push| push.moves(kg * 1_000_000));
        assert_eq!(cost(0, 12), Some(150));
        assert_eq!(cost(0, 499), Some(998));
        assert_eq!(cost(0, 500), None);
        assert_eq!(cost(-10, 125), Some(100));
        assert_eq!(cost(-10, 999), Some(799));
        assert_eq!(cost(-10, 1000), None);
        assert_eq!(cost(-20, 1999), Some(799));
        assert_eq!(cost(-20, 2000), None);
        assert_eq!(cost(15, 1), None);
        assert_eq!(cost(30, 1), None);
        let brute = Push::of(-10, 163_085_000).expect("light enough");
        assert_eq!(brute.moves(163_085_000), 130);
    }

    /// The zone of `get_bashing_zone`: six rows of three in a straight line,
    /// and on a diagonal four or five by the direction. The test counts the
    /// squares and checks the first row around the basher.
    #[test]
    fn the_bashing_zone_is_three_wide() {
        let straight = bashing_zone(p(20, 20), p(20, 21));
        assert_eq!(straight.len(), 18);
        assert_eq!(&straight[..3], [p(20, 21), p(21, 21), p(19, 21)]);
        assert!(straight.contains(&p(19, 26)) && !straight.contains(&p(20, 27)));
        assert_eq!(bashing_zone(p(20, 20), p(21, 21)).len(), 12);
        assert_eq!(bashing_zone(p(20, 20), p(19, 19)).len(), 15);
        assert_eq!(
            &bashing_zone(p(20, 20), p(21, 21))[..3],
            [p(21, 21), p(20, 21), p(21, 20)]
        );
    }
}
