//! A long weapon strikes any square in its reach, BN
//! `Character::reach_attack`. Whoever and whatever is on the way can take the
//! blow instead.
use std::{collections::HashMap, sync::Arc};

use crt_kernel::BitGrid256;

use super::{line_of_fire::corners, Meeting, ShotLine, ShotStop, Target};
use crate::{
    random::Random,
    world::{
        gates::{COMBAT_LINE_OF_FIRE, COMBAT_REACH_SQUARES, COMBAT_WHIP_DISARM},
        senses::EdgeSubject,
    },
    Distance, MonsterAttitude, Outcome, Point, RangedPreview, World,
};

/// The size of an empty square in the contest of a blow past somebody.
const NOBODY: u64 = 2;

/// Signed Bresenham ray matching `Point::line_to` and BN `src/math/line.cpp`.
pub(in crate::world) fn signed_line(
    from: [i32; 2],
    to: [i32; 2],
) -> impl Iterator<Item = [i32; 2]> {
    let (mut x, mut y) = (from[0], from[1]);
    let (dx, dy) = (to[0] - x, to[1] - y);
    let (sx, sy) = (dx.signum(), dy.signum());
    let (dx, dy) = (dx.abs(), dy.abs());
    let mut error = 0;
    (0..dx.max(dy).max(1)).map(move |_| {
        // Minor axis advances only on a strictly positive error.
        let advance_both = dx == dy || error > 0;
        if dx > dy || advance_both {
            x += sx;
        }
        if dy > dx || advance_both {
            y += sy;
        }
        if advance_both {
            error -= dx.max(dy);
        }
        error += dx.min(dy);
        [x, y]
    })
}

impl<'a> World<'a> {
    /// Whether a long weapon can strike off the eight straight lines. The
    /// cursor for it is the one of the guns.
    pub fn reaches_squares(&self) -> bool {
        self.in_wave(COMBAT_REACH_SQUARES)
            && self.ranged_enabled()
            && self.combat_enabled()
            && self.reach() > 1
    }

    /// Distance of a signed offset using the world's active distance metric.
    pub fn edge_reach_distance(&self, offset: [i16; 2]) -> u16 {
        let dx = offset[0].unsigned_abs();
        let dy = offset[1].unsigned_abs();
        match self.distance {
            Distance::Square => dx.max(dy),
            Distance::Circular => f64::from(dx).hypot(f64::from(dy)).round() as u16,
        }
    }

    /// Whether the weapon in the hands reaches a parked neighbor square at `offset`.
    pub fn weapon_reaches_offset(&self, offset: [i16; 2]) -> bool {
        offset != [0, 0]
            && self.reach_neighbor_at(offset).is_some()
            && self.edge_reach_distance(offset) <= u16::from(self.reach())
    }

    /// Whether a square on a parked neighbor zone is currently visible to the survivor.
    pub fn parked_square_seen(&self, zone: &str, at: Point) -> bool {
        if self.senses.is_none() || self.debug_clairvoyance() {
            return self
                .zones
                .parked
                .get(zone)
                .is_some_and(|area| area.map.at(at).is_some());
        }
        self.combat_edge_sight(zone)
            .is_some_and(|grid| grid.get(at.x, at.y))
    }

    fn parked_square_seen_cached(
        &self,
        zone: &str,
        at: Point,
        cache: &mut HashMap<String, Option<Arc<BitGrid256>>>,
    ) -> bool {
        if self.senses.is_none() || self.debug_clairvoyance() {
            return self
                .zones
                .parked
                .get(zone)
                .is_some_and(|area| area.map.at(at).is_some());
        }
        let grid = cache
            .entry(zone.to_owned())
            .or_insert_with(|| self.combat_edge_sight(zone));
        grid.as_ref().is_some_and(|g| g.get(at.x, at.y))
    }

    /// Visible monster or resident at a parked neighbor square reached by `offset`.
    pub fn reach_target_offset(&self, offset: [i16; 2]) -> Option<EdgeSubject<'_, 'a>> {
        let (id, at) = self.reach_neighbor_at(offset)?;
        if !self.parked_square_seen(&id, at) {
            return None;
        }
        let area = self.zones.parked.get(&id)?;
        if self
            .vehicle_in_zone(&id, at)
            .is_some_and(|v| self.roofed_at(v, at))
        {
            return None;
        }
        if let Some(monster) = area.monsters.iter().find(|m| m.position == at && m.hp > 0) {
            let attitude = monster
                .attitude_at_distance(self.edge_reach_distance(offset), self.has_attention());
            let zone = self
                .zones
                .parked
                .get_key_value(&id)
                .map(|(k, _)| k.as_str())?;
            return Some(EdgeSubject::Monster {
                zone,
                monster,
                attitude,
            });
        }
        self.npc_in_zone(&id, at).map(EdgeSubject::Resident)
    }

    /// Peaceful visible resident at a parked neighbor square reached by `offset`.
    pub fn non_enemy_target_offset(&self, offset: [i16; 2]) -> Option<u32> {
        match self.reach_target_offset(offset) {
            Some(EdgeSubject::Resident(npc)) if !npc.hostile => Some(npc.id),
            _ => None,
        }
    }

    /// Offsets of visible unblocked enemies on parked neighbors within reach.
    pub fn edge_reach_targets(&self) -> Vec<([i16; 2], bool)> {
        if !self.edge_reach_enabled() {
            return Vec::new();
        }
        let Some([sx, sy, z]) = self.map.absolute_position(self.player) else {
            return Vec::new();
        };
        let max_reach = i32::from(self.reach());
        let mut sight_cache = HashMap::new();
        let mut out = Vec::new();
        for (id, area) in &self.zones.parked {
            let Some([ox, oy, oz]) = area.map.native.as_ref().map(|n| n.origin) else {
                continue;
            };
            if oz != z {
                continue;
            }
            for m in area.monsters.iter().filter(|m| m.hp > 0) {
                let dx = ox + i32::from(m.position.x) - sx;
                let dy = oy + i32::from(m.position.y) - sy;
                if dx.abs() > max_reach || dy.abs() > max_reach {
                    continue;
                }
                let off = [dx as i16, dy as i16];
                if !self.weapon_reaches_offset(off)
                    || !self.parked_square_seen_cached(id, m.position, &mut sight_cache)
                    || self
                        .vehicle_in_zone(id, m.position)
                        .is_some_and(|v| self.roofed_at(v, m.position))
                    || m.bn_friendly()
                {
                    continue;
                }
                let attitude = m.attitude_at_distance(self.edge_reach_distance(off), false);
                if attitude == MonsterAttitude::Friend {
                    continue;
                }
                if self.reach_line_offset(off).stop.is_none() {
                    out.push((off, attitude == MonsterAttitude::Attack));
                }
            }
            if self.in_wave(COMBAT_LINE_OF_FIRE) {
                for npc in self
                    .npcs()
                    .filter(|n| n.hostile && n.alive() && n.zone == *id)
                {
                    if self.is_hallu_npc(npc.id)
                        || area.monsters.iter().any(|m| m.position == npc.position)
                    {
                        continue;
                    }
                    let dx = ox + i32::from(npc.position.x) - sx;
                    let dy = oy + i32::from(npc.position.y) - sy;
                    if dx.abs() > max_reach || dy.abs() > max_reach {
                        continue;
                    }
                    let off = [dx as i16, dy as i16];
                    if !self.weapon_reaches_offset(off)
                        || !self.parked_square_seen_cached(id, npc.position, &mut sight_cache)
                        || self
                            .vehicle_in_zone(id, npc.position)
                            .is_some_and(|v| self.roofed_at(v, npc.position))
                    {
                        continue;
                    }
                    if self.reach_line_offset(off).stop.is_none() {
                        out.push((off, true));
                    }
                }
            }
        }
        out
    }

    /// Preview of a cross-border reach line. `reach` holds active-zone squares;
    /// `meets` and `stop` hold local coordinates of the zone containing them.
    pub fn reach_line_offset(&self, offset: [i16; 2]) -> ShotLine {
        let mut line = ShotLine::default();
        if offset == [0, 0] || self.reach_neighbor_at(offset).is_none() {
            return line;
        }
        let from = [i32::from(self.player.x), i32::from(self.player.y)];
        let to = [
            from[0] + i32::from(offset[0]),
            from[1] + i32::from(offset[1]),
        ];
        let mut cache = HashMap::new();
        let mut last_rel = from;
        let mut last_zone: Option<String> = None;
        let mut last_pt = self.player;
        for rel in signed_line(from, to) {
            let Some((zone, p)) = self.zone_at_signed(rel) else {
                line.stop = Some(ShotStop::Hidden);
                break;
            };
            if let Some(walls) = self.vehicle_corner_between(
                last_rel,
                rel,
                last_zone.as_deref(),
                last_pt,
                zone.as_deref(),
                p,
            ) {
                let all_seen = walls.iter().all(|&(z, w)| match z {
                    None => self.can_see(w),
                    Some(id) => self.parked_square_seen_cached(id, w, &mut cache),
                });
                if all_seen {
                    line.stop = Some(ShotStop::Corner {
                        walls: [walls[0].1, walls[1].1],
                        behind: p,
                    });
                    break;
                }
            }
            if zone.is_none() {
                line.reach.push(p);
            }
            let seen = match zone.as_deref() {
                None => self.can_see(p),
                Some(id) => self.parked_square_seen_cached(id, p, &mut cache),
            };
            if rel != to && seen {
                let monster = match zone.as_deref() {
                    None => self
                        .zombies
                        .iter()
                        .any(|m| m.position == p && self.can_see_monster(m)),
                    Some(id) => self.zones.parked.get(id).is_some_and(|area| {
                        area.monsters.iter().any(|m| m.position == p && m.hp > 0)
                            && !self
                                .vehicle_in_zone(id, p)
                                .is_some_and(|v| self.roofed_at(v, p))
                    }),
                };
                let resident = !monster
                    && match zone.as_deref() {
                        None => self.npc_at(p).is_some(),
                        Some(id) => self.npc_in_zone(id, p).is_some(),
                    };
                if line.meets.is_none() && (monster || resident) {
                    line.meets = Some(Meeting { at: p, resident });
                }
                let spear = self.weapon_flag("SPEAR") && self.shot_thin_in(zone.as_deref(), p);
                if self.bars_reach_in(zone.as_deref(), p) && !(spear && self.skill("stabbing") > 0)
                {
                    line.stop = Some(ShotStop::Obstacle(p));
                    break;
                }
            }
            last_rel = rel;
            last_zone = zone;
            last_pt = p;
        }
        line
    }

    /// Preview metrics for a cross-border reach attack at `offset`.
    pub fn reach_preview_offset(
        &self,
        offset: [i16; 2],
        line: &ShotLine,
    ) -> Result<RangedPreview, Outcome> {
        if !self.weapon_reaches_offset(offset) {
            return Err(Outcome::OutOfRange);
        }
        Ok(RangedPreview {
            range: u16::from(self.reach()),
            distance: self.edge_reach_distance(offset),
            dispersion: 0,
            move_cost: self.attack_cost(),
            aim_cost: 0,
            blocked_at: match line.stop {
                Some(ShotStop::Obstacle(at)) => Some(at),
                _ => None,
            },
            cover_at: None,
            shots: 1,
            burst_penalty: 0,
        })
    }

    /// Strike across a scenario border at signed offset `[dx, dy]`.
    pub(in crate::world) fn reach_attack_offset(
        &mut self,
        offset: [i16; 2],
        agreed: Option<u32>,
        cost: &mut u32,
    ) -> Outcome {
        if !self.reaches_squares() {
            return Outcome::NoTarget;
        }
        if !self.weapon_reaches_offset(offset) {
            return Outcome::OutOfRange;
        }
        let Some((target_zone, target_pt)) = self.reach_neighbor_at(offset) else {
            return Outcome::OutOfRange;
        };
        let peaceful = self
            .npc_in_zone(&target_zone, target_pt)
            .filter(|n| !n.hostile && self.parked_square_seen(&target_zone, target_pt))
            .map(|n| n.id);
        if peaceful != agreed {
            return Outcome::Blocked;
        }
        *cost = self.attack_cost();
        let mut rolls = self.combat_state().rolls;
        let whip_disarm = self.in_wave(COMBAT_WHIP_DISARM)
            && self.advanced_tactics_enabled()
            && self.combat_enabled()
            && !self.piloting_mech()
            && self.weapon_flag("WHIP")
            && self.skill("melee") > 5
            && rolls.below(3) == 0;
        let (struck, barrier) = self.follow_reach_offset(offset, &mut rolls);
        self.combat_state().rolls = rolls;
        if let Some((zone, at)) = barrier {
            match zone {
                None => self.strike_barrier(at),
                Some(id) => {
                    self.with_edge_reach(&id, |w| {
                        w.capture_edge_sight();
                        w.strike_barrier(at);
                    });
                    self.touch_parked_area(&id);
                }
            }
            return Outcome::StruckBarrier;
        }
        match struck {
            Some((None, Target::Monster(slot))) => {
                let index = self.monster_index(slot).expect("a monster in reach");
                if whip_disarm {
                    self.whip_disarm_strike(index, cost)
                } else {
                    self.strike(index, cost, true)
                }
            }
            Some((None, Target::Resident(id))) => {
                let at = self.npc(id).expect("a resident in reach").position;
                let outcome = self.strike_person(at, cost, true);
                if outcome != Outcome::Blocked {
                    self.anger(id);
                }
                outcome
            }
            Some((Some(id), target)) => {
                let outcome = self
                    .with_edge_reach(&id, |w| {
                        w.capture_edge_sight();
                        match target {
                            Target::Monster(slot) => {
                                let index = w.monster_index(slot).expect("a monster in reach");
                                if whip_disarm {
                                    w.whip_disarm_strike(index, cost)
                                } else {
                                    w.strike(index, cost, true)
                                }
                            }
                            Target::Resident(npc_id) => {
                                let at = w.npc(npc_id).expect("a resident in reach").position;
                                let outcome = w.strike_person(at, cost, true);
                                if outcome != Outcome::Blocked {
                                    w.anger(npc_id);
                                }
                                outcome
                            }
                            Target::Player | Target::Vehicle { .. } => Outcome::Blocked,
                        }
                    })
                    .unwrap_or(Outcome::OutOfRange);
                if outcome != Outcome::Blocked {
                    self.touch_parked_area(&id);
                }
                outcome
            }
            _ => {
                if self.miss_recovery().is_some() {
                    *cost = (*cost / 3).max(1);
                }
                Outcome::SwungAtAir
            }
        }
    }

    #[allow(clippy::type_complexity)]
    fn follow_reach_offset(
        &self,
        offset: [i16; 2],
        rolls: &mut Random,
    ) -> (
        Option<(Option<String>, Target)>,
        Option<(Option<String>, Point)>,
    ) {
        let skill = u64::from(self.skill("stabbing").min(10));
        let from = [i32::from(self.player.x), i32::from(self.player.y)];
        let to = [
            from[0] + i32::from(offset[0]),
            from[1] + i32::from(offset[1]),
        ];
        let aimed = self
            .zone_at_signed(to)
            .and_then(|(zone, pt)| self.creature_at_in(zone.as_deref(), pt).map(|t| (zone, t)));
        let size = aimed
            .as_ref()
            .map_or(NOBODY, |(z, t)| self.size_step_in(z.as_deref(), *t));
        let mut last_rel = from;
        let mut last_zone: Option<String> = None;
        let mut last_pt = self.player;
        for rel in signed_line(from, to) {
            let Some((zone, p)) = self.zone_at_signed(rel) else {
                return (None, None);
            };
            if rel != to {
                if let Some(between) = self.creature_at_in(zone.as_deref(), p) {
                    let width = self.size_step_in(zone.as_deref(), between);
                    let odds = (size * size + 1) * skill;
                    if rolls.below((width * width + 1) * 10) >= odds {
                        return (Some((zone, between)), None);
                    }
                }
            }
            if let Some(walls) = self.vehicle_corner_between(
                last_rel,
                rel,
                last_zone.as_deref(),
                last_pt,
                zone.as_deref(),
                p,
            ) {
                let (wz, wp) = walls[rolls.below(2) as usize];
                return (None, Some((wz.map(str::to_owned), wp)));
            }
            if rel != to
                && self.bars_reach_in(zone.as_deref(), p)
                && !(self.weapon_flag("SPEAR")
                    && self.shot_thin_in(zone.as_deref(), p)
                    && rolls.below(10) < skill)
            {
                return (None, Some((zone, p)));
            }
            last_rel = rel;
            last_zone = zone;
            last_pt = p;
        }
        (aimed, None)
    }

    fn creature_at_in(&self, zone: Option<&str>, p: Point) -> Option<Target> {
        match zone {
            None => self.creature_at(p),
            Some(id) => {
                let area = self.zones.parked.get(id)?;
                if let Some(m) = area.monsters.iter().find(|m| m.position == p && m.hp > 0) {
                    return Some(Target::Monster(m.spawn_index()));
                }
                self.npc_in_zone(id, p).map(|n| Target::Resident(n.id))
            }
        }
    }

    fn size_step_in(&self, zone: Option<&str>, target: Target) -> u64 {
        let Target::Monster(slot) = target else {
            return 3;
        };
        let kind = match zone {
            None => self.zombies[self.monster_index(slot).expect("a live target")].kind,
            Some(id) => {
                self.zones.parked[id]
                    .monsters
                    .iter()
                    .find(|m| m.spawn_index() == slot)
                    .expect("a live parked target")
                    .kind
            }
        };
        self.monster_definition(kind)
            .map_or(3, |def| 1 + u64::from(def.size_rank()))
    }

    fn shot_thin_in(&self, zone: Option<&str>, p: Point) -> bool {
        match zone {
            None => self.shot_thin(p),
            Some(id) => self
                .zones
                .parked
                .get(id)
                .and_then(|area| area.map.resident(p))
                .is_some_and(|c| {
                    c.terrain.flags.contains("THIN_OBSTACLE")
                        || c.furniture
                            .is_some_and(|f| f.flags.contains("THIN_OBSTACLE"))
                }),
        }
    }

    fn bars_reach_in(&self, zone: Option<&str>, p: Point) -> bool {
        match zone {
            None => self.bars_reach(p),
            Some(id) => {
                self.vehicle_obstacle_in(id, p)
                    || self.vehicle_in_zone(id, p).is_none()
                        && self
                            .zones
                            .parked
                            .get(id)
                            .and_then(|area| area.map.at(p))
                            .and_then(|cell| cell.move_cost())
                            .is_none()
            }
        }
    }

    fn vehicle_corner_between<'z>(
        &self,
        last_rel: [i32; 2],
        rel: [i32; 2],
        last_zone: Option<&'z str>,
        last_pt: Point,
        zone: Option<&'z str>,
        pt: Point,
    ) -> Option<[(Option<&'z str>, Point); 2]> {
        if !self.in_wave(COMBAT_LINE_OF_FIRE)
            || last_rel[0].abs_diff(rel[0]) != 1
            || last_rel[1].abs_diff(rel[1]) != 1
        {
            return None;
        }
        if last_zone == zone {
            let walls = corners(last_pt, pt)?;
            let closes = match zone {
                None => self.vehicle_closes(walls, [last_pt, pt]),
                Some(id) => self.vehicle_closes_in(id, walls, [last_pt, pt]),
            };
            return closes.then_some([(zone, walls[0]), (zone, walls[1])]);
        }
        None
    }

    /// Whether the weapon in the hands gets as far as this square.
    pub fn weapon_reaches(&self, target: Point) -> bool {
        self.reaches_squares()
            && target != self.player
            && self.map.at(target).is_some()
            && self.distance_to(self.player, target) <= u16::from(self.reach())
    }

    /// What the survivor sees on the way to this square: who can take the blow
    /// instead, and what stops the weapon.
    pub fn reach_line(&self, target: Point) -> ShotLine {
        let mut line = ShotLine::default();
        let mut last = self.player;
        for p in self.player.line_to(target) {
            if let Some(walls) = self.vehicle_corner(last, p) {
                if walls.iter().all(|&wall| self.can_see(wall)) {
                    line.stop = Some(ShotStop::Corner { walls, behind: p });
                    break;
                }
            }
            line.reach.push(p);
            if p != target && self.can_see(p) {
                let monster = self
                    .zombies
                    .iter()
                    .any(|m| m.position == p && self.can_see_monster(m));
                let resident = !monster && self.npc_at(p).is_some();
                if line.meets.is_none() && (monster || resident) {
                    line.meets = Some(Meeting { at: p, resident });
                }
                let spear = self.weapon_flag("SPEAR") && self.shot_thin(p);
                if self.bars_reach(p) && !(spear && self.skill("stabbing") > 0) {
                    line.stop = Some(ShotStop::Obstacle(p));
                    break;
                }
            }
            last = p;
        }
        line
    }

    /// `agreed` is the peaceful resident whom the player said to strike.
    pub(in crate::world) fn reach_attack(
        &mut self,
        target: Point,
        agreed: Option<u32>,
        cost: &mut u32,
    ) -> Outcome {
        if !self.reaches_squares() {
            return Outcome::NoTarget;
        }
        if !self.weapon_reaches(target) {
            return Outcome::OutOfRange;
        }
        let peaceful = self
            .npc_at(target)
            .filter(|n| !n.hostile && self.can_see(target))
            .map(|n| n.id);
        if peaceful != agreed {
            return Outcome::Blocked;
        }
        *cost = self.attack_cost();
        let mut rolls = self.combat_state().rolls;
        let whip_disarm = self.in_wave(COMBAT_WHIP_DISARM)
            && self.advanced_tactics_enabled()
            && self.combat_enabled()
            && !self.piloting_mech()
            && self.weapon_flag("WHIP")
            && self.skill("melee") > 5
            && rolls.below(3) == 0;
        let (struck, barrier) = self.follow_reach(target, &mut rolls);
        self.combat_state().rolls = rolls;
        if let Some(at) = barrier {
            self.strike_barrier(at);
            return Outcome::StruckBarrier;
        }
        match struck {
            Some(Target::Monster(slot)) => {
                let index = self.monster_index(slot).expect("a monster in reach");
                if whip_disarm {
                    self.whip_disarm_strike(index, cost)
                } else {
                    self.strike(index, cost, true)
                }
            }
            Some(Target::Resident(id)) => {
                let at = self.npc(id).expect("a resident in reach").position;
                let outcome = self.strike_person(at, cost, true);
                if outcome != Outcome::Blocked {
                    self.anger(id);
                }
                outcome
            }
            _ => {
                // "Probing" is faster than a regular miss.
                if self.miss_recovery().is_some() {
                    *cost = (*cost / 3).max(1);
                }
                Outcome::SwungAtAir
            }
        }
    }

    /// Who takes the blow, or else the square that stops the weapon.
    fn follow_reach(&self, target: Point, rolls: &mut Random) -> (Option<Target>, Option<Point>) {
        let skill = u64::from(self.skill("stabbing").min(10));
        let aimed = self.creature_at(target);
        let size = aimed.map_or(NOBODY, |t| self.size_step(t));
        let mut last = self.player;
        for p in self.player.line_to(target) {
            if p != target {
                if let Some(between) = self.creature_at(p) {
                    let width = self.size_step(between);
                    let odds = (size * size + 1) * skill;
                    if rolls.below((width * width + 1) * 10) >= odds {
                        return (Some(between), None);
                    }
                }
            }
            if let Some(walls) = self.vehicle_corner(last, p) {
                return (None, Some(walls[rolls.below(2) as usize]));
            }
            // Spears go through fences.
            if p != target
                && self.bars_reach(p)
                && !(self.weapon_flag("SPEAR") && self.shot_thin(p) && rolls.below(10) < skill)
            {
                return (None, Some(p));
            }
            last = p;
        }
        (aimed, None)
    }

    fn creature_at(&self, p: Point) -> Option<Target> {
        self.target_at(p)
            .filter(|t| matches!(t, Target::Monster(_) | Target::Resident(_)))
    }

    /// 1 for tiny to 5 for huge.
    fn size_step(&self, target: Target) -> u64 {
        let Target::Monster(slot) = target else {
            return 3;
        };
        let kind = self.zombies[self.monster_index(slot).expect("a live target")].kind;
        self.monster_definition(kind)
            .map_or(3, |def| 1 + u64::from(def.size_rank()))
    }

    fn weapon_flag(&self, flag: &str) -> bool {
        self.weapon()
            .and_then(|kind| self.item_definition(kind))
            .is_some_and(|def| def.flags.contains(flag))
    }

    fn bars_reach(&self, p: Point) -> bool {
        self.vehicle_obstacle(p)
            || self.vehicle_at(p).is_none()
                && self.map.at(p).and_then(|cell| cell.move_cost()).is_none()
    }

    /// BN `map::bash` with the weapon that did not get past this square.
    fn strike_barrier(&mut self, p: Point) {
        if self.vehicle_at(p).is_some() {
            let force = self.smash_force();
            let mut rolls = self.combat_state().rolls;
            self.batter_vehicle(p, force, &mut rolls);
            self.combat_state().rolls = rolls;
        } else {
            // What cannot break simply stands.
            let _ = self.smash_blow(p);
            self.noise(p, 95, self.elapsed_moves);
        }
        self.wear_after_strike();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        world::combat::line_of_fire::tests::{at, car_field, field, load, save},
        Action, Combatant, Direction, Item, Wave,
    };

    const HOME: Point = Point { x: 13, y: 10 };
    const BROKER: &str = "NPC_homeless_broker";

    /// The survivor at `HOME` with this weapon in the hands.
    fn armed(seed: u64, weapon: &str) -> World<'static> {
        wield(field(Some(Wave::CURRENT), HOME, seed), weapon)
    }

    fn wield(mut w: World<'static>, weapon: &str) -> World<'static> {
        let kind = w.map.catalog().item_kind(weapon).unwrap();
        let id = w.give_starting_item(kind).unwrap();
        w.wield_starting_item(id).unwrap();
        w
    }

    fn strike(w: &mut World<'_>, target: Point) -> Outcome<Item> {
        w.apply(Action::ReachAt {
            target,
            resident: None,
        })
    }

    fn struck(w: &World<'_>) -> Vec<Combatant> {
        let log = w.combat_report().into_iter();
        log.flat_map(|log| &log.attacks)
            .filter(|a| a.attacker == Combatant::Player)
            .map(|a| a.defender.clone())
            .collect()
    }

    /// What: a pike gets at a square that is on none of the eight straight
    /// lines, and not at one beyond its reach.
    /// Why: BN aims a long weapon with a free cursor, and CRT only knew
    /// directions.
    /// How: strike a zombie a knight's move away, then the squares around the
    /// limit, then open the game again.
    #[test]
    fn a_pike_strikes_off_the_straight_lines() {
        let start = || {
            let mut w = field(Some(Wave::CURRENT), HOME, 3);
            w.spawn_monster(at(15, 11), "mon_zombie").unwrap();
            w
        };
        let mut w = wield(start(), "pike");
        assert_eq!(w.reach(), 3);
        assert!(matches!(
            strike(&mut w, at(15, 11)),
            Outcome::Hit | Outcome::Missed | Outcome::Killed
        ));
        assert_eq!(struck(&w), [Combatant::Monster("mon_zombie".into())]);
        let before = w.elapsed_moves;
        assert_eq!(strike(&mut w, at(17, 10)), Outcome::OutOfRange);
        assert_eq!(strike(&mut w, HOME), Outcome::OutOfRange);
        assert_eq!(w.elapsed_moves, before);
        let saved = save(&w);
        assert_eq!(save(&load(start(), &saved).unwrap()), saved);
    }

    /// What: a blow at an empty square costs the time of an attack and tires
    /// nobody.
    /// Why: BN takes the moves and prints one line, but the stamina belongs to
    /// a melee attack.
    /// How: compare the clock and the stamina around the blow.
    #[test]
    fn a_blow_at_the_air_only_takes_time() {
        let mut w = armed(3, "pike");
        let (cost, before) = (w.attack_cost(), w.elapsed_moves);
        let stamina = w.survivor.unwrap().stamina;
        assert_eq!(strike(&mut w, at(14, 12)), Outcome::SwungAtAir);
        assert_eq!(
            w.elapsed_moves - before,
            u64::from(w.elapsed_cost(cost)),
            "one attack"
        );
        assert!(w.survivor.unwrap().stamina >= stamina);
    }

    /// What: without skill in stabbing whoever stands between takes the blow,
    /// and the sight names them before.
    /// Why: BN rolls (target size squared + 1) times the skill against ten
    /// times the same of the creature between.
    /// How: put a zombie before another one, and check the sizes that go into
    /// the roll with a rat and a hulk.
    #[test]
    fn a_creature_between_takes_the_blow() {
        let mut w = armed(1, "pike");
        for x in [14, 16] {
            w.spawn_monster(at(x, 10), "mon_zombie").unwrap();
        }
        let near = w.zombies[0].spawn_index;
        let (met, barrier) = w.follow_reach(at(16, 10), &mut Random(5));
        assert_eq!((met, barrier), (Some(Target::Monster(near)), None));
        assert_eq!(w.reach_line(at(16, 10)).meets.unwrap().at, at(14, 10));
        // Tiny 1, medium 3 and huge 5 are the sizes of BN plus one.
        w.zombies.clear();
        w.spawn_monster(at(14, 10), "mon_sewer_rat").unwrap();
        w.spawn_monster(at(16, 10), "mon_zombie_hulk").unwrap();
        let sizes = [0, 1].map(|i| w.size_step(Target::Monster(w.zombies[i].spawn_index)));
        assert_eq!(sizes, [1, 5]);
    }

    /// What: a wall on the way takes the blow, and the zombie behind it is
    /// safe. A fence stops a survivor who cannot stab.
    /// Why: BN bashes the first square that cannot be passed.
    /// How: strike through both and look at who was struck.
    #[test]
    fn a_wall_takes_the_blow() {
        for barrier in ["t_brick_wall", "t_chainfence"] {
            let mut w = field(Some(Wave::CURRENT), HOME, 1);
            w.enable_settlement(crate::Calendar::new(15, 12, 30).unwrap())
                .unwrap();
            w.lay_terrain(at(14, 10), barrier).unwrap();
            let mut w = wield(w, "pike");
            w.spawn_monster(at(15, 10), "mon_zombie").unwrap();
            let before = w.elapsed_moves;
            assert_eq!(strike(&mut w, at(15, 10)), Outcome::StruckBarrier);
            assert!(w.elapsed_moves > before);
            assert!(struck(&w).is_empty(), "{barrier}");
            assert_eq!(
                w.reach_line(at(15, 10)).stop,
                Some(ShotStop::Obstacle(at(14, 10)))
            );
        }
    }

    /// What: the walls of a turned car close a diagonal step to a weapon too.
    /// Why: BN asks `obstructed_by_vehicle_rotation` for each step.
    /// How: strike from (6,18) past the closed corner at (8,16).
    #[test]
    fn a_turned_car_stops_the_weapon() {
        let car = car_field(Some(Wave::CURRENT), Direction::SouthEast, at(6, 18));
        let mut w = wield(car, "pike");
        assert_eq!(strike(&mut w, at(8, 16)), Outcome::StruckBarrier);
    }

    /// What: a peaceful resident is only struck after a yes, and is angry
    /// then. One who stands in the way is struck without a question.
    /// Why: BN asks "Really attack %s?" about the chosen target alone.
    /// How: strike the broker without and with their id, then past them.
    #[test]
    fn a_peaceful_resident_needs_a_yes() {
        let mut w = armed(4, "pike");
        let id = w.spawn_npc(BROKER, at(15, 11)).unwrap();
        let before = w.elapsed_moves;
        assert_eq!(w.non_enemy_target(at(15, 11)), Some(id));
        assert_eq!(strike(&mut w, at(15, 11)), Outcome::Blocked);
        assert_eq!(w.elapsed_moves, before);
        assert!(!w.npc(id).unwrap().hostile);
        let mut past = w.clone();
        let yes = Action::ReachAt {
            target: at(15, 11),
            resident: Some(id),
        };
        assert_ne!(w.apply(yes), Outcome::Blocked);
        assert_eq!(struck(&w), [Combatant::Resident(id)]);
        assert!(w.npc(id).unwrap().hostile);
        past.npc_mut(id).position = at(14, 10);
        assert_ne!(strike(&mut past, at(16, 10)), Outcome::Blocked);
        assert_eq!(struck(&past), [Combatant::Resident(id)]);
    }

    /// What: older games keep the eight directions.
    /// Why: their saves and replays must give the same result.
    /// How: the new blow does nothing in a game of 0.211.0.
    #[test]
    fn older_games_keep_the_directions() {
        let old = Wave::of_release("0.211.0").unwrap();
        let mut w = wield(field(Some(old), HOME, 1), "pike");
        w.spawn_monster(at(15, 11), "mon_zombie").unwrap();
        let before = w.elapsed_moves;
        assert!(!w.reaches_squares());
        assert_eq!(strike(&mut w, at(15, 11)), Outcome::NoTarget);
        assert_eq!(w.elapsed_moves, before);
    }

    /// What: a bullwhip reach attack disarms an armed monster when melee > 5,
    /// does not trigger at melee 5, and stays off in waves before the gate.
    /// Why: BN `Character::reach_attack` forces `WHIP_DISARM` with `one_in(3)`
    /// for `WHIP` weapons when melee skill exceeds 5.
    /// How: strike a pipe-wielding feral human at reach 2 across seeds with
    /// melee 6 on the current wave, melee 5 on the current wave, and melee 6
    /// on 0.231.0.
    #[test]
    fn a_bullwhip_disarms_with_melee_above_five() {
        let setup = |wave, melee, seed| {
            let mut w = wield(field(Some(wave), HOME, seed), "bullwhip");
            let mut profile = crate::character::CharacterProfile::valley(w.survivor.unwrap(), 0);
            profile.skills.insert("melee".into(), melee);
            w.survivor = Some(profile.survivor(w.map.catalog()));
            w.enable_training(&profile).unwrap();
            w.enable_martial_arts(0, &[]).unwrap();
            w.enable_martial_techniques().unwrap();
            w.enable_martial_selection().unwrap();
            w.enable_equipment_blocks().unwrap();
            w.enable_martial_conditions().unwrap();
            w.spawn_monster(at(15, 10), "mon_feral_human_pipe").unwrap();
            w.zombies[0].hp = 500;
            assert!(w.zombies[0].armed());
            w
        };
        let disarms = |wave, melee| {
            (0..60).any(|seed| {
                let mut w = setup(wave, melee, seed);
                strike(&mut w, at(15, 10)) == Outcome::Hit
                    && w.zombies[0].disarmed()
                    && w.combat_report()
                        .and_then(|r| r.attacks.first())
                        .and_then(|a| a.technique.as_deref())
                        == Some("WHIP_DISARM")
            })
        };
        assert!(disarms(Wave::CURRENT, 6));
        assert!(!disarms(Wave::CURRENT, 5));
        assert!(!disarms(Wave::of_release("0.231.0").unwrap(), 6));
    }
}
