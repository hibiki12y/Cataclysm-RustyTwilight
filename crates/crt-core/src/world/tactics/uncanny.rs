//! Teleport, electric storm and flesh/uncanny monster special attacks.
//!
//! Each rule is registered in `named/table.rs` and gated strictly on
//! `gates::COMBAT_UNCANNY_ATTACKS`. Throws reuse [`World::hurl`], and monster
//! hits reuse [`World::strike_as`] + [`BlastQueue::resolve`].

use super::{
    distance,
    named::{always, declared, AttackText, Handles, NamedAttack, Performed, Plan, Turn},
    World, SECOND,
};
use crate::{
    random::Random,
    world::{
        combat::{Combatant, Course, Target, Throw},
        death::KillCredit,
        gates,
        lifecycle::{BirthCause, Newborn, Side},
        ranged::BlastQueue,
    },
    BodyPart, FieldKind, InjuryKind, Point,
};

/// Permanent birth cause for `TINDALOS_TELEPORT` afterimages.
pub(in crate::world) const TINDALOS_AFTERIMAGE: BirthCause = BirthCause {
    name: "tindalos_afterimage",
    wave: gates::COMBAT_UNCANNY_ATTACKS,
    body_only: false,
    allows: |_, birth| birth.kind == "mon_hound_tindalos_afterimage",
    shape: |_, _| {},
};

/// Permanent birth cause for `FLESH_TENDRIL` spawned gasbags.
pub(in crate::world) const FLESH_TENDRIL_SPAWN: BirthCause = BirthCause {
    name: "flesh_tendril_spawn",
    wave: gates::COMBAT_UNCANNY_ATTACKS,
    body_only: false,
    allows: |_, birth| {
        matches!(
            birth.kind.as_str(),
            "mon_zombie_gasbag_crawler" | "mon_zombie_gasbag_impaler"
        )
    },
    shape: |_, _| {},
};

/// `mattack::disappear`: vanishes silently with no corpse, loot, or kill credit.
pub(in crate::world) const DISAPPEAR: NamedAttack = NamedAttack {
    handles: Handles::Id("DISAPPEAR"),
    wave: gates::COMBAT_UNCANNY_ATTACKS,
    name: AttackText::new("사라짐", "Disappear"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| {
        world.lifecycle.as_ref()?;
        let idx = world.monster_index(turn.slot)?;
        // Summoned creatures (`mon_mirror_image`) expire via `Summon::until`.
        if world.zombies[idx].summon.is_some() {
            return None;
        }
        Some(Plan {
            cost: 0,
            target: None,
            square: None,
        })
    },
    perform: |world, turn, _| {
        let Some(idx) = world.monster_index(turn.slot) else {
            return Performed::No;
        };
        world.record_deactivation(idx);
        world.zombies.remove(idx);
        Performed::Yes
    },
};

/// `mattack::tindalos_teleport`: blinks to an empty passable tile keeping sight.
pub(in crate::world) const TINDALOS_TELEPORT: NamedAttack = NamedAttack {
    handles: Handles::Id("TINDALOS_TELEPORT"),
    wave: gates::COMBAT_UNCANNY_ATTACKS,
    name: AttackText::new("차원 도약", "Tindalos teleport"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| {
        world.monster_index(turn.slot)?;
        let target = turn.foe?;
        Some(Plan {
            cost: 0,
            target: Some(target),
            square: world.target_square(target),
        })
    },
    perform: |world, turn, plan| world.perform_tindalos_teleport(turn, plan),
};

/// `mattack::shockstorm`: arcs electricity along the line of sight, stopped by walls.
pub(in crate::world) const SHOCKSTORM: NamedAttack = NamedAttack {
    handles: Handles::Id("SHOCKSTORM"),
    wave: gates::COMBAT_UNCANNY_ATTACKS,
    name: AttackText::new("전격 폭풍", "Shockstorm"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| {
        let actor = &world.zombies[world.monster_index(turn.slot)?];
        if actor.disarmed() {
            return None;
        }
        let target = turn.foe?;
        let pos = world.target_square(target)?;
        if distance(actor.position, pos) > 12 || !world.sees_actor_at(actor, pos, 100, turn.now) {
            return None;
        }
        Some(Plan {
            cost: 50,
            target: Some(target),
            square: Some(pos),
        })
    },
    perform: |world, turn, plan| world.perform_shockstorm(turn, plan),
};

/// `mattack::flesh_golem`: roars from afar or batters an adjacent target.
pub(in crate::world) const FLESH_GOLEM: NamedAttack = NamedAttack {
    handles: Handles::Id("FLESH_GOLEM"),
    wave: gates::COMBAT_UNCANNY_ATTACKS,
    name: AttackText::new("살덩이 강타", "Flesh golem"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| {
        let actor = &world.zombies[world.monster_index(turn.slot)?];
        let target = turn.foe?;
        let pos = world.target_square(target)?;
        let dist = distance(actor.position, pos);
        if dist > 20 || !world.sees_actor_at(actor, pos, 100, turn.now) {
            return None;
        }
        Some(Plan {
            cost: if dist > 1 { 200 } else { 100 },
            target: Some(target),
            square: Some(pos),
        })
    },
    perform: |world, turn, plan| world.perform_flesh_golem(turn, plan),
};

/// `mattack::flesh_tendril`: summons helpers at range or pulls and flings at dist 2..=3.
pub(in crate::world) const FLESH_TENDRIL: NamedAttack = NamedAttack {
    handles: Handles::Id("FLESH_TENDRIL"),
    wave: gates::COMBAT_UNCANNY_ATTACKS,
    name: AttackText::new("살덩이 촉수", "Flesh tendril"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| {
        let actor = &world.zombies[world.monster_index(turn.slot)?];
        let target = turn.foe?;
        let pos = world.target_square(target)?;
        let dist = distance(actor.position, pos);
        if dist < 2 || !world.sees_actor_at(actor, pos, 100, turn.now) {
            return None;
        }
        Some(Plan {
            cost: 100,
            target: Some(target),
            square: Some(pos),
        })
    },
    perform: |world, turn, plan| world.perform_flesh_tendril(turn, plan),
};

/// `mattack::stretch_bite`: lunges up to 3 tiles; bounces off obstacles (stuns self 6s).
pub(in crate::world) const STRETCH_BITE: NamedAttack = NamedAttack {
    handles: Handles::Id("STRETCH_BITE"),
    wave: gates::COMBAT_UNCANNY_ATTACKS,
    name: AttackText::new("늘어나는 깨물기", "Stretch bite"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| {
        let actor = &world.zombies[world.monster_index(turn.slot)?];
        let target = turn.foe?;
        let pos = world.target_square(target)?;
        if distance(actor.position, pos) > 3 || !world.sees_actor_at(actor, pos, 100, turn.now) {
            return None;
        }
        Some(Plan {
            cost: 150,
            target: Some(target),
            square: Some(pos),
        })
    },
    perform: |world, turn, plan| world.perform_stretch_bite(turn, plan),
};

/// `mattack::dogthing`: 1/3 chance when seen to split into `mon_headless_dog_thing`.
pub(in crate::world) const DOGTHING: NamedAttack = NamedAttack {
    handles: Handles::Id("DOGTHING"),
    wave: gates::COMBAT_UNCANNY_ATTACKS,
    name: AttackText::new("촉수 변이", "Dogthing"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| {
        let actor = &world.zombies[world.monster_index(turn.slot)?];
        if !world.sees(actor.position, world.player) {
            return None;
        }
        Some(Plan {
            cost: 0,
            target: None,
            square: Some(actor.position),
        })
    },
    perform: |world, turn, _| world.perform_dogthing(turn),
};

fn roll_between(rolls: &mut Random, lo: u64, hi: u64) -> u64 {
    lo + rolls.below(hi - lo + 1)
}

/// Trace integer points from `from` toward `to`, stopping before the first impassable tile.
pub(in crate::world) fn open_line(
    is_open: impl Fn(Point) -> bool,
    from: Point,
    to: Point,
) -> Vec<Point> {
    let (mut x0, mut y0) = (i32::from(from.x), i32::from(from.y));
    let (x1, y1) = (i32::from(to.x), i32::from(to.y));
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    let mut path = Vec::new();
    loop {
        let p = Point {
            x: x0 as u16,
            y: y0 as u16,
        };
        if p != from {
            if !is_open(p) {
                break;
            }
            path.push(p);
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
    path
}

impl World<'_> {
    fn tile_passable(&self, p: Point) -> bool {
        self.map.standing_cost(p).is_some()
    }

    fn tile_empty(&self, p: Point) -> bool {
        self.tile_passable(p)
            && p != self.player
            && !self.zombies.iter().any(|z| z.position == p)
            && self.npc_at(p).is_none()
            && self.vehicle_at(p).is_none()
    }

    fn free_adjacent(&self, center: Point) -> Option<Point> {
        for dy in -1..=1i32 {
            for dx in -1..=1i32 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = i32::from(center.x) + dx;
                let ny = i32::from(center.y) + dy;
                if nx < 0 || ny < 0 {
                    continue;
                }
                let p = Point {
                    x: nx as u16,
                    y: ny as u16,
                };
                if p.x < self.map.width() && p.y < self.map.height() && self.tile_empty(p) {
                    return Some(p);
                }
            }
        }
        None
    }

    fn damage_monster_uncanny(&mut self, slot: usize, damage: u16) -> bool {
        let Some(idx) = self.monster_index(slot) else {
            return false;
        };
        let mut blasts = BlastQueue::default();
        self.strike_as(idx, u32::from(damage), KillCredit::Other, &mut blasts);
        blasts.resolve(self);
        true
    }

    fn perform_tindalos_teleport(&mut self, turn: &Turn<'_>, plan: &Plan) -> Performed {
        let Some(idx) = self.monster_index(turn.slot) else {
            return Performed::No;
        };
        let Some(target_pos) = plan.square else {
            return Performed::No;
        };
        let oldpos = self.zombies[idx].position;
        if self.combat_state().rolls.below(7) == 0 {
            if let Some(spot) = self.free_adjacent(oldpos) {
                let maker = self.zombies[idx].kind.id().to_owned();
                let _ = self.give_birth(
                    &TINDALOS_AFTERIMAGE,
                    Newborn {
                        kind: "mon_hound_tindalos_afterimage",
                        maker: Some(&maker),
                        side: Side::Wild,
                        position: spot,
                    },
                );
            }
        }
        if distance(oldpos, target_pos) <= 5 {
            return Performed::Yes;
        }
        let mut dest = None;
        'search: for dy in -4..=4i32 {
            for dx in -4..=4i32 {
                let nx = i32::from(target_pos.x) + dx;
                let ny = i32::from(target_pos.y) + dy;
                if nx < 0 || ny < 0 {
                    continue;
                }
                let candidate = Point {
                    x: nx as u16,
                    y: ny as u16,
                };
                if candidate.x >= self.map.width() || candidate.y >= self.map.height() {
                    continue;
                }
                if self.tile_empty(candidate) && self.sees(candidate, target_pos) {
                    dest = Some(candidate);
                    break 'search;
                }
            }
        }
        if let (Some(idx), Some(to)) = (self.monster_index(turn.slot), dest) {
            self.zombies[idx].position = to;
        }
        Performed::Yes
    }

    fn perform_shockstorm(&mut self, turn: &Turn<'_>, plan: &Plan) -> Performed {
        let Some(idx) = self.monster_index(turn.slot) else {
            return Performed::No;
        };
        let Some(target_pos) = plan.square else {
            return Performed::No;
        };
        let origin = self.zombies[idx].position;
        let dx = (self.combat_state().rolls.below(3) as i32 - 1)
            + (self.combat_state().rolls.below(3) as i32 - 1);
        let dy = (self.combat_state().rolls.below(3) as i32 - 1)
            + (self.combat_state().rolls.below(3) as i32 - 1);
        let tarp = Point {
            x: (i32::from(target_pos.x) + dx).clamp(0, i32::from(self.map.width()) - 1) as u16,
            y: (i32::from(target_pos.y) + dy).clamp(0, i32::from(self.map.height()) - 1) as u16,
        };
        let line = open_line(|p| self.tile_passable(p), origin, tarp);
        let end = line.last().copied().unwrap_or(origin);
        let mut cells = Vec::new();
        for p in line {
            if self.combat_state().rolls.below(4) != 0 {
                let s = roll_between(&mut self.combat_state().rolls, 1, 3) as u8;
                cells.push((p, s));
            }
        }
        for ry in -2..=2i32 {
            for rx in -2..=2i32 {
                let nx = i32::from(end.x) + rx;
                let ny = i32::from(end.y) + ry;
                if nx < 0 || ny < 0 {
                    continue;
                }
                let p = Point {
                    x: nx as u16,
                    y: ny as u16,
                };
                if p.x < self.map.width()
                    && p.y < self.map.height()
                    && self.tile_passable(p)
                    && self.sees(end, p)
                    && self.combat_state().rolls.below(4) != 0
                {
                    let s = roll_between(&mut self.combat_state().rolls, 1, 3) as u8;
                    cells.push((p, s));
                }
            }
        }
        if self.environment.is_some() {
            self.place_field_area(FieldKind::Electricity, cells);
            self.noise(origin, 95, turn.now);
        }
        Performed::Yes
    }

    fn perform_flesh_golem(&mut self, turn: &Turn<'_>, plan: &Plan) -> Performed {
        let Some(idx) = self.monster_index(turn.slot) else {
            return Performed::No;
        };
        let (Some(target), Some(target_pos)) = (plan.target, plan.square) else {
            return Performed::No;
        };
        let origin = self.zombies[idx].position;
        if distance(origin, target_pos) > 1 {
            if self.combat_state().rolls.below(12) == 0 {
                self.noise(origin, 120, turn.now);
            }
            return Performed::Yes;
        }
        let damage = roll_between(&mut self.combat_state().rolls, 5, 10) as u16;
        match target {
            Target::Player => {
                self.receive_damage(BodyPart::Torso, damage, InjuryKind::Bash);
                if self.combat_state().rolls.below(6) == 0 && self.ailments_enabled() && self.hp > 0
                {
                    let _ = self.take_dose(crate::world::ailments::Dose {
                        id: "downed",
                        part: None,
                        seconds: 180,
                        intensity: 1,
                    });
                }
                Performed::Yes
            }
            Target::Monster(slot) => {
                if !self.damage_monster_uncanny(slot, damage) {
                    return Performed::No;
                }
                if self.combat_state().rolls.below(6) == 0 && self.advanced_tactics_enabled() {
                    if let Some(alive) = self.monster_index(slot) {
                        self.zombies[alive].timers.down_until =
                            turn.now.saturating_add(180 * SECOND);
                    }
                }
                Performed::Yes
            }
            Target::Resident(id) => {
                self.hurt_npc(id, damage);
                Performed::Yes
            }
            Target::Vehicle { .. } => Performed::No,
        }
    }

    fn perform_flesh_tendril(&mut self, turn: &Turn<'_>, plan: &Plan) -> Performed {
        let Some(idx) = self.monster_index(turn.slot) else {
            return Performed::No;
        };
        let (Some(target), Some(target_pos)) = (plan.target, plan.square) else {
            return Performed::No;
        };
        let origin = self.zombies[idx].position;
        let kind_id = self.zombies[idx].kind.id().to_owned();
        let dist = distance(origin, target_pos);
        if dist > 3 {
            if self.combat_state().rolls.below(12) == 0 {
                let spawn = if self.combat_state().rolls.below(2) == 0 {
                    "mon_zombie_gasbag_impaler"
                } else {
                    "mon_zombie_gasbag_crawler"
                };
                if let Some(spot) = self.free_adjacent(origin) {
                    let _ = self.give_birth(
                        &FLESH_TENDRIL_SPAWN,
                        Newborn {
                            kind: spawn,
                            maker: Some(&kind_id),
                            side: Side::Wild,
                            position: spot,
                        },
                    );
                }
            }
            return Performed::Yes;
        }
        // Pull toward the monster along an open line, then knock back via `World::hurl`.
        let line = open_line(|p| self.tile_passable(p), target_pos, origin);
        let mut launch_pos = target_pos;
        if line.last() == Some(&origin) {
            if let Some(&pull_to) = line.len().checked_sub(2).and_then(|i| line.get(i)) {
                if pull_to != origin && self.tile_empty(pull_to) {
                    let pulled = match target {
                        Target::Player if self.boarded_vehicle().is_none() && !self.is_riding() => {
                            self.player = pull_to;
                            true
                        }
                        Target::Monster(slot) => self
                            .monster_index(slot)
                            .filter(|&i| {
                                !self.zombies[i].has_monster_flag("IMMOBILE")
                                    && self.ridden_index() != Some(i)
                                    && self.zombies[i].definition.is_some_and(|d| {
                                        self.map
                                            .at(pull_to)
                                            .is_some_and(|c| d.allows_water_depth(c))
                                    })
                            })
                            .map(|i| self.zombies[i].position = pull_to)
                            .is_some(),
                        Target::Resident(id)
                            if self
                                .npc(id)
                                .is_some_and(|n| n.alive() && n.zone == self.active_zone())
                                && !self.is_vehicle_passenger(id) =>
                        {
                            self.npc_mut(id).position = pull_to;
                            true
                        }
                        Target::Player | Target::Resident(_) | Target::Vehicle { .. } => false,
                    };
                    if pulled {
                        launch_pos = pull_to;
                    }
                }
            }
        }
        let dx = i32::from(launch_pos.x) - i32::from(origin.x);
        let dy = i32::from(launch_pos.y) - i32::from(origin.y);
        let throw = Throw {
            course: Course::toward(dx, dy),
            twice_velocity: 80,
            now: turn.now,
            by: Combatant::Monster(kind_id),
            credit: KillCredit::Other,
        };
        let mut blasts = BlastQueue::default();
        self.hurl(target, throw, &mut blasts);
        blasts.resolve(self);
        Performed::Yes
    }

    fn perform_stretch_bite(&mut self, turn: &Turn<'_>, plan: &Plan) -> Performed {
        let Some(idx) = self.monster_index(turn.slot) else {
            return Performed::No;
        };
        let (Some(target), Some(target_pos)) = (plan.target, plan.square) else {
            return Performed::No;
        };
        let origin = self.zombies[idx].position;
        let line = open_line(|p| self.tile_passable(p), origin, target_pos);
        if line.last().copied().unwrap_or(origin) != target_pos {
            if self.advanced_tactics_enabled() {
                self.zombies[idx].timers.stunned_until = turn.now.saturating_add(6 * SECOND);
            }
            return Performed::Saying(AttackText::new(
                "머리를 벽에 부딪혀 기절했다!",
                "Its head bounces off the obstacle!",
            ));
        }
        let damage = roll_between(&mut self.combat_state().rolls, 5, 15) as u16;
        match target {
            Target::Player => {
                self.receive_damage(BodyPart::Torso, damage, InjuryKind::Cut);
                Performed::Yes
            }
            Target::Monster(slot) => {
                if self.damage_monster_uncanny(slot, damage) {
                    Performed::Yes
                } else {
                    Performed::No
                }
            }
            Target::Resident(id) => {
                self.hurt_npc(id, damage);
                Performed::Yes
            }
            Target::Vehicle { .. } => Performed::No,
        }
    }

    fn perform_dogthing(&mut self, turn: &Turn<'_>) -> Performed {
        let Some(idx) = self.monster_index(turn.slot) else {
            return Performed::No;
        };
        if self.combat_state().rolls.below(3) != 0 {
            return Performed::No;
        }
        let Some(def) = self
            .map
            .catalog()
            .monster_definition("mon_headless_dog_thing")
        else {
            return Performed::No;
        };
        let wave = self.wave();
        let actor = &mut self.zombies[idx];
        actor.transform(def);
        actor.timers.friendly_until = None;
        actor.timers.dogthing = true;
        actor.restart_named_attacks(self.map.catalog(), turn.now, wave);
        Performed::Saying(AttackText::new(
            "머리가 촉수 덩어리로 터졌다!",
            "Its head explodes in a mass of tentacles!",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
        })
    }

    fn arena_in(rows: &[&str], player: Point, wave: Wave) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_grass",
            "terrain": { "#": "t_wall" }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), player).unwrap();
        w.enable_wave(wave).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
        w
    }

    fn arena(rows: &[&str], player: Point) -> World<'static> {
        arena_in(rows, player, Wave::CURRENT)
    }

    /// What: `open_line` stops before an impassable tile.
    /// Why: `SHOCKSTORM` and `STRETCH_BITE` must never cross solid walls.
    /// How: trace across a wall at x=3 and confirm no point past x=2 is returned.
    #[test]
    fn open_line_stops_before_wall() {
        let line = open_line(|p| p.x != 3, Point { x: 1, y: 0 }, Point { x: 6, y: 0 });
        assert_eq!(line, vec![Point { x: 2, y: 0 }]);
    }

    /// What: `FLESH_GOLEM` batters an adjacent target and `FLESH_TENDRIL` flings via `hurl`.
    /// Why: flesh attacks must damage through standard paths and throw with `World::hurl`.
    /// How: invoke both handlers directly on adjacent/distance-2 targets.
    #[test]
    fn flesh_golem_and_tendril_act_through_shared_paths() {
        let mut w = arena(&["........."], Point { x: 2, y: 0 });
        w.spawn_monster(Point { x: 3, y: 0 }, "mon_flesh_golem")
            .unwrap();
        let slot = w.zombies[0].spawn_index;
        let attack = &w.zombies[0].definition.unwrap().tactics.declared["FLESH_GOLEM"];
        let turn = Turn {
            slot,
            now: 100,
            foe: Some(Target::Player),
            attack,
        };
        let plan = (FLESH_GOLEM.prepare)(&w, &turn).expect("adjacent golem");
        let hp_before = w.hp;
        assert_eq!(w.perform_flesh_golem(&turn, &plan), Performed::Yes);
        assert!(w.hp < hp_before);

        let mut t = arena(&["............"], Point { x: 5, y: 0 });
        t.spawn_monster(Point { x: 3, y: 0 }, "mon_zombie_crushed_giant")
            .unwrap();
        let tslot = t.zombies[0].spawn_index;
        let tattack = &t.zombies[0].definition.unwrap().tactics.declared["FLESH_TENDRIL"];
        let tturn = Turn {
            slot: tslot,
            now: 100,
            foe: Some(Target::Player),
            attack: tattack,
        };
        let tplan = (FLESH_TENDRIL.prepare)(&t, &tturn).expect("tendril dist 2");
        assert_eq!(t.perform_flesh_tendril(&tturn, &tplan), Performed::Yes);
        assert!(t.player.x > 5, "expected shared hurl to push survivor east");
    }

    /// What: `FLESH_TENDRIL` pulls the target toward the monster before flinging
    /// and its fling report round-trips snapshots while non-tendril / old-wave
    /// trajectories are rejected. Why: BN `mattack::flesh_tendril` pulls before
    /// flinging and `snapshot/combat.rs` previously rejected `aim: None` throws
    /// from non-mech monsters. How: execute from dist 3, verify pull-then-fling
    /// origin, round-trip snapshot, and check closed-gate rejection.
    #[test]
    fn flesh_tendril_pull_before_fling_round_trips_snapshot() {
        let initial = {
            let mut w = arena(&["............"], Point { x: 6, y: 0 });
            w.spawn_monster(Point { x: 3, y: 0 }, "mon_zombie_crushed_giant")
                .unwrap();
            w
        };
        let mut w = initial.clone();
        let tslot = w.zombies[0].spawn_index;
        let tattack = &w.zombies[0].definition.unwrap().tactics.declared["FLESH_TENDRIL"];
        let tturn = Turn {
            slot: tslot,
            now: 100,
            foe: Some(Target::Player),
            attack: tattack,
        };
        let tplan = (FLESH_TENDRIL.prepare)(&w, &tturn).expect("tendril dist 3");
        assert_eq!(w.perform_flesh_tendril(&tturn, &tplan), Performed::Yes);
        assert_eq!(w.player.x, 8, "pulled from 6 to 4 then hurled 4 tiles east");
        let report = w.combat_state().report.as_ref().unwrap();
        assert_eq!(
            report.attacks[0].trajectory.as_ref().unwrap().origin,
            Point { x: 4, y: 0 }
        );
        let snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let mut back = initial;
        back.restore_snapshot(
            &serde_json::from_value(snap.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
        assert_eq!(back.player, w.player);

        // Pre-wave snapshot cannot carry a FLESH_TENDRIL fling path.
        let mut old_w = arena_in(
            &["............"],
            Point { x: 6, y: 0 },
            Wave::of_release("0.209.0").unwrap(),
        );
        old_w
            .spawn_monster(Point { x: 3, y: 0 }, "mon_zombie_crushed_giant")
            .unwrap();
        let mut old_snap = snap;
        old_snap["wave"] = serde_json::to_value(Wave::of_release("0.209.0").unwrap()).unwrap();
        assert!(old_w
            .restore_snapshot(&serde_json::from_value(old_snap).unwrap(), |_| {
                unreachable!()
            })
            .is_err());
    }

    /// What: `FLESH_TENDRIL` targeting a resident round-trips snapshots, and
    /// pull skips mounted players and land monsters over `DEEP_WATER`. Why:
    /// `possible_pair` previously rejected monster-vs-resident fling paths, and
    /// pulling a mounted player or land monster onto deep water broke snapshot
    /// invariants. How: execute `perform_flesh_tendril` against a resident, a
    /// player mounted on a tamed horse, and a zombie across `t_water_dp`.
    #[test]
    fn flesh_tendril_resident_round_trips_and_pull_guards_hold() {
        // 1. Resident pull-before-fling round-trip + pre-wave rejection.
        let community = crate::community::CommunityCatalog::from_json(
            &json!([
                {"type":"npc_class","id":"bystander","name":"bystander","job_description":"test"},
                {"type":"faction","id":"test_faction","name":"test","likes_u":0,"respects_u":0,"trusts_u":0,"known_by_u":true,"size":10,"power":10,"food_supply":{"rations":0},"wealth":0,"currency":"USD"},
                {"type":"npc","id":"bystander","name_suffix":"bystander","class":"bystander","faction":"test_faction"}
            ])
            .to_string(),
        )
        .unwrap();
        let make_npc_world = |wave: Wave| {
            let mut w = arena_in(&["............"], Point { x: 0, y: 0 }, wave);
            w.enable_community(&community).unwrap();
            w.spawn_monster(Point { x: 3, y: 0 }, "mon_zombie_crushed_giant")
                .unwrap();
            let npc_id = w.spawn_npc("bystander", Point { x: 6, y: 0 }).unwrap();
            (w, npc_id)
        };
        let (initial, npc_id) = make_npc_world(Wave::CURRENT);
        let mut w = initial.clone();
        let tslot = w.zombies[0].spawn_index;
        let tattack = &w.zombies[0].definition.unwrap().tactics.declared["FLESH_TENDRIL"];
        let tturn = Turn {
            slot: tslot,
            now: 100,
            foe: Some(Target::Resident(npc_id)),
            attack: tattack,
        };
        let tplan = (FLESH_TENDRIL.prepare)(&w, &tturn).expect("resident tendril dist 3");
        assert_eq!(w.perform_flesh_tendril(&tturn, &tplan), Performed::Yes);
        assert_eq!(w.npc(npc_id).unwrap().position, Point { x: 8, y: 0 });
        let report = w.combat_state().report.as_ref().unwrap();
        assert_eq!(report.attacks[0].defender, Combatant::Resident(npc_id));
        assert_eq!(
            report.attacks[0].trajectory.as_ref().unwrap().origin,
            Point { x: 4, y: 0 }
        );
        let snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let mut back = initial;
        back.restore_snapshot(
            &serde_json::from_value(snap.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
        assert_eq!(
            back.npc(npc_id).unwrap().position,
            w.npc(npc_id).unwrap().position
        );

        let (mut old_w, _) = make_npc_world(Wave::of_release("0.209.0").unwrap());
        let mut old_snap = snap;
        old_snap["wave"] = serde_json::to_value(Wave::of_release("0.209.0").unwrap()).unwrap();
        assert!(old_w
            .restore_snapshot(&serde_json::from_value(old_snap).unwrap(), |_| {
                unreachable!()
            })
            .is_err());

        // 2. Mounted player stays on mount (not pulled away).
        let mounted_initial = {
            let mut m = arena(&["............"], Point { x: 6, y: 0 });
            m.enable_mobility(0).unwrap();
            m.enable_thermoregulation().unwrap();
            m.enable_hazard_fields().unwrap();
            m.enable_web_fields().unwrap();
            m.enable_animal_mounts(175).unwrap();
            m.enable_animal_care().unwrap();
            m.spawn_monster(Point { x: 3, y: 0 }, "mon_zombie_crushed_giant")
                .unwrap();
            m.spawn_monster(Point { x: 7, y: 0 }, "mon_horse").unwrap();
            m
        };
        let mut mounted = mounted_initial.clone();
        mounted.elapsed_moves = 100;
        mounted.zombies[1].position = Point { x: 6, y: 0 };
        let horse_slot = mounted.zombies[1].spawn_index;
        mounted.zombies[1].timers.care = Some(
            serde_json::from_value(json!({
                "fed_until": 86_400 * u64::from(crate::MOVES_PER_TURN),
                "tack": null,
                "tack_removed": false,
            }))
            .unwrap(),
        );
        let mut mv = serde_json::to_value(mounted.mounts.unwrap()).unwrap();
        mv["slot"] = json!(horse_slot);
        mounted.mounts = Some(serde_json::from_value(mv).unwrap());
        let mslot = mounted.zombies[0].spawn_index;
        let mattack = &mounted.zombies[0].definition.unwrap().tactics.declared["FLESH_TENDRIL"];
        let mturn = Turn {
            slot: mslot,
            now: 100,
            foe: Some(Target::Player),
            attack: mattack,
        };
        let mplan = (FLESH_TENDRIL.prepare)(&mounted, &mturn).expect("mounted tendril dist 3");
        assert_eq!(
            mounted.perform_flesh_tendril(&mturn, &mplan),
            Performed::Yes
        );
        assert_eq!(mounted.player, Point { x: 6, y: 0 });
        assert_eq!(mounted.zombies[1].position, Point { x: 6, y: 0 });
        let msnap = serde_json::to_value(mounted.snapshot().unwrap()).unwrap();
        let mut mback = mounted_initial;
        mback
            .restore_snapshot(&serde_json::from_value(msnap).unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(mback.player, Point { x: 6, y: 0 });

        // 3. Land monster is not pulled onto DEEP_WATER.
        let water_initial = {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": ["....~..#...."],
                "fill_ter": "t_grass",
                "terrain": { "#": "t_wall", "~": "t_water_dp" }
            }))
            .unwrap();
            let mut zw = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
            zw.enable_wave(Wave::CURRENT).unwrap();
            zw.seed_combat(42);
            zw.set_survivor(Survivor::new(data())).unwrap();
            zw.enable_injuries().unwrap();
            zw.enable_combat().unwrap();
            zw.enable_monster_tactics().unwrap();
            zw.enable_advanced_tactics().unwrap();
            zw.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
                .unwrap();
            zw.spawn_monster(Point { x: 3, y: 0 }, "mon_zombie_crushed_giant")
                .unwrap();
            zw.spawn_monster(Point { x: 6, y: 0 }, "mon_zombie")
                .unwrap();
            zw
        };
        let mut water = water_initial.clone();
        let wslot = water.zombies[0].spawn_index;
        let zslot = water.zombies[1].spawn_index;
        let wattack = &water.zombies[0].definition.unwrap().tactics.declared["FLESH_TENDRIL"];
        let wturn = Turn {
            slot: wslot,
            now: 100,
            foe: Some(Target::Monster(zslot)),
            attack: wattack,
        };
        let wplan = (FLESH_TENDRIL.prepare)(&water, &wturn).expect("water tendril dist 3");
        assert_eq!(water.perform_flesh_tendril(&wturn, &wplan), Performed::Yes);
        let zidx = water.monster_index(zslot).unwrap();
        assert_eq!(water.zombies[zidx].position, Point { x: 6, y: 0 });
        let wsnap = serde_json::to_value(water.snapshot().unwrap()).unwrap();
        let mut wback = water_initial;
        wback
            .restore_snapshot(&serde_json::from_value(wsnap).unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(
            wback.zombies[wback.monster_index(zslot).unwrap()].position,
            Point { x: 6, y: 0 }
        );
    }

    /// What: `STRETCH_BITE` damages on a clear line and stuns self 6s on a wall.
    /// Why: BN bounces the extending head off obstacles and stuns the hollow zombie.
    /// How: run `perform_stretch_bite` once on grass and once across a wall.
    #[test]
    fn stretch_bite_hits_open_and_stuns_on_wall() {
        let mut open = arena(&["......"], Point { x: 1, y: 0 });
        open.spawn_monster(Point { x: 3, y: 0 }, "mon_zombie_hollow")
            .unwrap();
        let slot = open.zombies[0].spawn_index;
        let attack = &open.zombies[0].definition.unwrap().tactics.declared["STRETCH_BITE"];
        let turn = Turn {
            slot,
            now: 100,
            foe: Some(Target::Player),
            attack,
        };
        let plan = (STRETCH_BITE.prepare)(&open, &turn).expect("in range");
        let hp_before = open.hp;
        assert_eq!(open.perform_stretch_bite(&turn, &plan), Performed::Yes);
        assert!(open.hp < hp_before);

        let mut blocked = arena(&["..#..."], Point { x: 1, y: 0 });
        blocked
            .spawn_monster(Point { x: 3, y: 0 }, "mon_zombie_hollow")
            .unwrap();
        let bslot = blocked.zombies[0].spawn_index;
        let bturn = Turn {
            slot: bslot,
            now: 100,
            foe: Some(Target::Player),
            attack,
        };
        let bplan = Plan {
            cost: 150,
            target: Some(Target::Player),
            square: Some(Point { x: 1, y: 0 }),
        };
        blocked.perform_stretch_bite(&bturn, &bplan);
        assert_eq!(blocked.zombies[0].timers.stunned_until, 100 + 6 * SECOND);
    }

    /// What: snapshot round-trip preserves `TINDALOS_TELEPORT` spawns, `FLESH_TENDRIL`
    /// spawns, `DOGTHING` morphs (proportional HP), and `DISAPPEAR` removals.
    /// Why: unrecorded dynamic spawns or unpersisted morphs fail `restore_snapshot`.
    /// How: enable lifecycle, trigger each outcome, save, and restore onto the initial clone.
    #[test]
    fn uncanny_spawns_morph_and_disappear_round_trip_snapshots() {
        // TINDALOS_TELEPORT afterimage birth.
        let mut t = arena(
            &["..........", "..........", ".........."],
            Point { x: 1, y: 1 },
        );
        t.enable_lifecycle(42).unwrap();
        t.spawn_monster(Point { x: 4, y: 1 }, "mon_hound_tindalos")
            .unwrap();
        let t_base = t.clone();
        let tslot = t.zombies[0].spawn_index;
        let tattack = &t.zombies[0].definition.unwrap().tactics.declared["TINDALOS_TELEPORT"];
        let tturn = Turn {
            slot: tslot,
            now: 100,
            foe: Some(Target::Player),
            attack: tattack,
        };
        let tplan = (TINDALOS_TELEPORT.prepare)(&t, &tturn).unwrap();
        let afterimage_seed = (1..200u64)
            .find(|&s| Random(s).below(7) == 0)
            .expect("afterimage seed");
        t.combat_state().rolls = Random(afterimage_seed);
        assert_eq!(t.perform_tindalos_teleport(&tturn, &tplan), Performed::Yes);
        assert_eq!(t.zombies.len(), 2);
        let t_saved = t.snapshot().unwrap();
        let mut t_loaded = t_base;
        t_loaded
            .restore_snapshot(&t_saved, |_| unreachable!())
            .unwrap();
        assert_eq!(t_loaded.zombies.len(), 2);

        // FLESH_TENDRIL gasbag birth.
        let mut f = arena(
            &["............", "............", "............"],
            Point { x: 1, y: 1 },
        );
        f.enable_lifecycle(42).unwrap();
        f.spawn_monster(Point { x: 7, y: 1 }, "mon_zombie_crushed_giant")
            .unwrap();
        let f_base = f.clone();
        let fslot = f.zombies[0].spawn_index;
        let fattack = &f.zombies[0].definition.unwrap().tactics.declared["FLESH_TENDRIL"];
        let fturn = Turn {
            slot: fslot,
            now: 100,
            foe: Some(Target::Player),
            attack: fattack,
        };
        let fplan = (FLESH_TENDRIL.prepare)(&f, &fturn).unwrap();
        let summon_seed = (1..200u64)
            .find(|&s| Random(s).below(12) == 0)
            .expect("summon seed");
        f.combat_state().rolls = Random(summon_seed);
        assert_eq!(f.perform_flesh_tendril(&fturn, &fplan), Performed::Yes);
        assert_eq!(f.zombies.len(), 2);
        let f_saved = f.snapshot().unwrap();
        let mut f_loaded = f_base;
        f_loaded
            .restore_snapshot(&f_saved, |_| unreachable!())
            .unwrap();
        assert_eq!(f_loaded.zombies.len(), 2);

        // DOGTHING morph scales HP proportionally and round-trips through snapshot.
        let mut d = arena(&["......."], Point { x: 1, y: 0 });
        d.spawn_monster(Point { x: 4, y: 0 }, "mon_dog_thing")
            .unwrap();
        let d_base = d.clone();
        let dslot = d.zombies[0].spawn_index;
        let dattack = &d.zombies[0].definition.unwrap().tactics.declared["DOGTHING"];
        let dturn = Turn {
            slot: dslot,
            now: 100,
            foe: Some(Target::Player),
            attack: dattack,
        };
        d.zombies[0].hp /= 2;
        let morph_seed = (1..200u64)
            .find(|&s| Random(s).below(3) == 0)
            .expect("morph seed");
        d.combat_state().rolls = Random(morph_seed);
        assert!(matches!(d.perform_dogthing(&dturn), Performed::Saying(_)));
        assert_eq!(d.zombies[0].kind.id(), "mon_headless_dog_thing");
        assert!(d.zombies[0].hp < d.zombies[0].max_hp());
        let d_saved = d.snapshot().unwrap();
        let mut d_loaded = d_base;
        d_loaded
            .restore_snapshot(&d_saved, |_| unreachable!())
            .unwrap();
        assert_eq!(d_loaded.zombies[0].kind.id(), "mon_headless_dog_thing");

        // DISAPPEAR removal round-trips through snapshot.
        let mut v = arena(&["......."], Point { x: 1, y: 0 });
        v.enable_lifecycle(42).unwrap();
        v.spawn_monster(Point { x: 4, y: 0 }, "mon_hallu_hatman")
            .unwrap();
        let v_base = v.clone();
        let vslot = v.zombies[0].spawn_index;
        let vattack = &v.zombies[0].definition.unwrap().tactics.declared["DISAPPEAR"];
        let vturn = Turn {
            slot: vslot,
            now: 100,
            foe: None,
            attack: vattack,
        };
        let vplan = (DISAPPEAR.prepare)(&v, &vturn).unwrap();
        assert_eq!((DISAPPEAR.perform)(&mut v, &vturn, &vplan), Performed::Yes);
        assert!(v.zombies.is_empty());
        let v_saved = v.snapshot().unwrap();
        let mut v_loaded = v_base;
        v_loaded
            .restore_snapshot(&v_saved, |_| unreachable!())
            .unwrap();
        assert!(v_loaded.zombies.is_empty());
    }
}
