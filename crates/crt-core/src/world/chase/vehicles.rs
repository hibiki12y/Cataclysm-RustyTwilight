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
        let Some(def) = self.monster_def(actor) else {
            return 0;
        };
        if !def.flags.contains("GROUP_BASH") {
            return def.bashing_strength();
        }
        let helper = |at: Point| {
            self.zombies
                .iter()
                .find(|m| m.position == at)
                .and_then(|m| self.monster_def(m))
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

    /// True when an `AQUATIC` monster stands in `DEEP_WATER` outside `id`.
    pub(in crate::world) fn aquatic_hull_attack(&self, actor: &Zombie, vehicle_id: u32) -> bool {
        self.gait_flag(actor, "AQUATIC")
            && self
                .map
                .at(actor.position)
                .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"))
            && self.vehicle_at(actor.position).map(|v| v.id) != Some(vehicle_id)
    }

    /// True when a monster is currently alerted by damage, a fresh `last_seen`,
    /// direct LOS to the survivor or a living NPC, or loud sound (`>= 40` dB
    /// post-attenuation).
    fn monster_alerted(&self, index: usize, now: u64, cached_sees: Option<bool>) -> bool {
        let actor = &self.zombies[index];
        if actor.timers.struck_until > now || actor.hp < actor.max_hp() {
            return true;
        }
        if actor
            .last_seen
            .is_some_and(|(p, until)| p != actor.position && now <= until)
        {
            return true;
        }
        if cached_sees.unwrap_or_else(|| self.sees_survivor(actor, now)) {
            return true;
        }
        if !self.residents_hunted()
            && self.npcs().any(|n| {
                n.alive()
                    && n.zone == self.active_zone()
                    && self.sees_actor_at(actor, n.position, 100, now)
            })
        {
            return true;
        }
        !actor.deafened(now) && self.hears_loud_sound(actor.position, now, 40)
    }

    /// True when a hostile monster stands on a roofed/deck-covered vehicle
    /// interior tile without LOS, `last_seen`, recent damage, or `>= 40` dB
    /// post-attenuation sound.
    pub(super) fn dormant_in_compartment(
        &self,
        index: usize,
        now: u64,
        cached_sees: Option<bool>,
    ) -> bool {
        if !self.in_wave(gates::MONSTER_SHIPBOARD) {
            return false;
        }
        let actor = &self.zombies[index];
        if actor.timers.friendly_until.is_some()
            || actor.timers.thrall
            || !self.vehicle_roofed_interior(actor.position)
        {
            return false;
        }
        !self.monster_alerted(index, now, cached_sees)
    }

    /// The blow of `bash_at` on a mount that blocks: it lands on a random
    /// working part of the mount, armor and resistance included. From
    /// `MONSTER_SHIPBOARD`, underbody/flotation/floor parts are spared while a
    /// blocking superstructure part stands (except exterior `AQUATIC` attacks
    /// in `DEEP_WATER` with no board above), and zero-damage blows emit at most
    /// a muffled thud instead of a 70 dB cascade. True if the action is used
    /// or waits for moves.
    pub(in crate::world) fn bash_vehicle(&mut self, index: usize, at: Point, now: u64) -> bool {
        let Some(id) = self.blocking_vehicle(at) else {
            return false;
        };
        let shipboard = self.in_wave(gates::MONSTER_SHIPBOARD);
        let force = self.wading_force(index, self.bashing_force(index, at));
        let allow_hull = shipboard && self.aquatic_hull_attack(&self.zombies[index], id);
        let slot = self.zombies[index].spawn_index;
        let mut rolls = self.vehicle_rolls(index, now, 0);
        if !self.zombies[index].spend(100) {
            return true;
        }
        let parts = if shipboard {
            self.vehicle_bash_parts(id, at, allow_hull)
        } else {
            self.working_parts(id, at)
        };
        let mut loss = 0u16;
        let mut threshold = 0u16;
        if !parts.is_empty() {
            let part = parts[rolls.below(parts.len() as u64) as usize];
            threshold = self.vehicle_part_bash_threshold(id, part);
            let before = self.mount_health(id, at);
            if self
                .damage_vehicle_part(id, part, DamageType::Bash, force)
                .is_ok()
            {
                let dealt = before.saturating_sub(self.mount_health(id, at));
                loss = u16::try_from(dealt).unwrap_or(u16::MAX);
                if loss > 0 {
                    self.record_vehicle_blow(slot, id, force, loss);
                }
            }
        }
        if !shipboard || loss > 0 {
            self.noise(at, 70, now);
        } else if force >= threshold {
            self.noise(at, 12, now);
        }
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
    /// nothing in its turn. From `MONSTER_SHIPBOARD`, unalerted monsters aboard
    /// a moving vehicle also hold their footing so they do not step off-tile.
    pub(super) fn rides_idly(&self, index: usize, now: u64) -> bool {
        let actor = &self.zombies[index];
        if !self.monsters_meet_vehicles()
            || !self
                .vehicle_at(actor.position)
                .is_some_and(|v| v.speed != 0)
        {
            return false;
        }
        if actor.timers.friendly_until.is_some() && self.mount_has(actor.position, "BOARDABLE") {
            return true;
        }
        if !self.in_wave(gates::MONSTER_SHIPBOARD) {
            return false;
        }
        let on_deck = self.mount_has(actor.position, "BOARDABLE")
            || self.blocking_vehicle(actor.position).is_none();
        on_deck && !self.monster_alerted(index, now, None)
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
            .monster_def(actor)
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
            .monster_def(actor)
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

    use crate::{
        catalog::checkout::data, vehicles::VehicleCatalog, Action, Calendar, Cell, Direction, Map,
        Survivor, Wave,
    };
    use serde_json::{json, Value};

    fn shipboard_parts() -> Vec<Value> {
        vec![
            json!({"type":"vehicle_part","id":"ship_frame","item":"frame","location":"structure",
                "symbol":"h","durability":400,"flags":["INITIAL_PART","MOUNTABLE"],
                "damage_reduction":{"all":28}}),
            json!({"type":"vehicle_part","id":"ship_hull","item":"sheet_metal","location":"under",
                "symbol":"o","durability":240,"flags":["FLOATS"],
                "damage_reduction":{"all":28}}),
            json!({"type":"vehicle_part","id":"ship_board","item":"sheet_metal","location":"center",
                "symbol":"#","durability":120,"flags":["OPAQUE","OBSTACLE","FULL_BOARD","NO_ROOF_NEEDED"],
                "damage_reduction":{"all":28}}),
            json!({"type":"vehicle_part","id":"ship_door","item":"frame","location":"center",
                "symbol":"+","durability":240,"flags":["CARGO","OBSTACLE","OPAQUE","OPENABLE","BOARDABLE"],
                "damage_reduction":{"all":28}}),
            json!({"type":"vehicle_part","id":"ship_windshield","item":"sheet_metal","location":"center",
                "symbol":"\"","durability":120,"flags":["OBSTACLE","WINDOW"],
                "damage_reduction":{"all":10}}),
            json!({"type":"vehicle_part","id":"ship_roof","item":"sheet_metal","location":"on_roof",
                "symbol":"r","durability":120,"flags":["ROOF"]}),
            json!({"type":"vehicle_part","id":"ship_aisle","item":"sheet_metal","location":"center",
                "symbol":"=","durability":400,"flags":["AISLE"],
                "damage_reduction":{"all":28}}),
            json!({"type":"vehicle_part","id":"ship_cargo","item":"cargo_rack","location":"center",
                "symbol":"=","durability":200,"flags":["CARGO","COVERED"],
                "damage_reduction":{"all":28}}),
            json!({"type":"vehicle_part","id":"ship_seat","item":"seat","location":"center",
                "symbol":"#","durability":150,"flags":["SEAT","BOARDABLE","CONTROLS"],
                "damage_reduction":{"all":10}}),
        ]
    }

    fn sealed_cargo_ship_catalog() -> VehicleCatalog {
        let mut rows = shipboard_parts();
        let mut mounts = Vec::new();
        // Two 4x2 sealed steel compartments separated by an opaque bulkhead at x=5.
        // Outer walls at x=0, x=10, y=0, y=3; door_opaque at (0,1); windshield at (10,1).
        for y in 0..=3i16 {
            for x in 0..=10i16 {
                let mut parts = vec!["ship_frame", "ship_hull", "ship_roof"];
                if x == 0 && y == 1 {
                    parts.push("ship_door");
                } else if x == 10 && y == 1 {
                    parts.push("ship_windshield");
                } else if x == 0 || x == 10 || y == 0 || y == 3 || x == 5 {
                    parts.push("ship_board");
                } else if (x + y) % 2 == 0 {
                    parts.push("ship_aisle");
                }
                mounts.push(json!({"x":x,"y":y,"parts":parts}));
            }
        }
        rows.push(json!({"type":"vehicle","id":"sealed_ship","name":"sealed ship","parts":mounts}));
        VehicleCatalog::from_json(&json!(rows).to_string()).unwrap()
    }

    fn water_world(catalog: &VehicleCatalog, wave: Wave, player: Point) -> World<'static> {
        let d = data();
        let water = Cell {
            terrain: d.terrain("t_water_dp").unwrap(),
            furniture: None,
        };
        let mut cells = vec![water; 30 * 20];
        // Corner dock tile solely for spawning monsters before placing them on decks.
        cells[0] = Cell {
            terrain: d.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(d, 30, 20, cells);
        let mut w = World::new(map, player).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(d)).unwrap();
        w.enable_injuries().unwrap();
        w.seed_combat(42);
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        let cal = Calendar::new(15, 12, 30).unwrap();
        w.enable_senses(cal).unwrap();
        w.enable_vehicles(catalog, cal).unwrap();
        w.hp = 10_000;
        w
    }

    fn place_zombie(w: &mut World<'_>, at: Point, kind: &str) {
        w.spawn_monster(Point { x: 0, y: 0 }, kind).unwrap();
        w.zombies.last_mut().unwrap().position = at;
    }

    fn hull_hps(w: &World<'_>, id: u32) -> Vec<(usize, u16)> {
        let v = w.vehicle(id).unwrap();
        v.parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.part == "ship_hull")
            .map(|(i, p)| (i, p.hp))
            .collect()
    }

    /// Test A: 16 zombies sealed inside two steel ship compartments remain
    /// dormant for 300 turns while external 45 dB noises fire outside the hull,
    /// losing 0 hull/wall HP and keeping the vessel afloat.
    #[test]
    fn sealed_ship_compartments_keep_zombies_dormant_and_hull_intact() {
        let vcat = sealed_cargo_ship_catalog();
        let origin = Point { x: 8, y: 8 };
        let mut w = water_world(&vcat, Wave::CURRENT, Point { x: 2, y: 2 });
        let id = w
            .spawn_vehicle("sealed_ship", origin, Direction::East, 0)
            .unwrap();
        assert_eq!(w.vehicle_can_float(id), Some(true));
        let hulls_before = hull_hps(&w, id);
        let walls_before: Vec<(usize, u16)> = w
            .vehicle(id)
            .unwrap()
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| matches!(p.part.as_str(), "ship_board" | "ship_door"))
            .map(|(i, p)| (i, p.hp))
            .collect();

        let mut starts = Vec::new();
        for x in [9, 10, 11, 12, 14, 15, 16, 17] {
            for y in [9, 10] {
                let at = Point { x, y };
                place_zombie(&mut w, at, "mon_zombie");
                starts.push(at);
            }
        }
        assert_eq!(starts.len(), 16);

        let outside = Point { x: 7, y: 9 };
        w.emit_sound(outside, 45).unwrap();
        // 45 - (24 + 3) through closed door_opaque - 3 into interior = 15 dB (< 40).
        assert_eq!(w.sound_at(Point { x: 9, y: 9 }), 15);

        for _ in 0..300 {
            w.emit_sound(outside, 45).unwrap();
            w.apply(Action::Wait);
        }

        assert_eq!(hull_hps(&w, id), hulls_before, "hull took damage");
        let walls_after: Vec<(usize, u16)> = w
            .vehicle(id)
            .unwrap()
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| matches!(p.part.as_str(), "ship_board" | "ship_door"))
            .map(|(i, p)| (i, p.hp))
            .collect();
        assert_eq!(walls_after, walls_before, "bulkhead or door took damage");
        assert_eq!(w.vehicle_can_float(id), Some(true));
        let positions: Vec<Point> = w.zombies.iter().map(|m| m.position).collect();
        assert_eq!(positions, starts, "dormant zombies moved or bumped");
    }

    /// Test B: an alerted zombie hulk inside a boat cabin smashes the interior
    /// opaque door until it breaks while `ship_hull` (`location: "under"`,
    /// `FLOATS`) takes 0 damage and the boat stays afloat. Falling/reach
    /// `batter_vehicle` also spares the hull, while an exterior `AQUATIC`
    /// attacker in `DEEP_WATER` may target an unboarded hull edge.
    #[test]
    fn alerted_hulk_breaks_cabin_door_without_damaging_boat_hull() {
        let mut rows = shipboard_parts();
        let mut mounts = Vec::new();
        for y in 0..=2i16 {
            for x in 0..=4i16 {
                let mut parts = vec!["ship_frame", "ship_hull", "ship_roof"];
                if x == 2 && y == 1 {
                    parts.push("ship_door");
                } else if x == 0 || x == 4 || y == 0 || y == 2 || x == 2 {
                    parts.push("ship_board");
                } else {
                    parts.push("ship_aisle");
                }
                mounts.push(json!({"x":x,"y":y,"parts":parts}));
            }
        }
        // Exterior bare hull edge with no blocking board above.
        mounts.push(json!({"x":5,"y":1,"parts":["ship_frame","ship_hull"]}));
        rows.push(json!({"type":"vehicle","id":"hulk_boat","name":"hulk boat","parts":mounts}));
        let vcat = VehicleCatalog::from_json(&json!(rows).to_string()).unwrap();

        let origin = Point { x: 8, y: 8 };
        let mut w = water_world(&vcat, Wave::CURRENT, Point { x: 2, y: 2 });
        let id = w
            .spawn_vehicle("hulk_boat", origin, Direction::East, 0)
            .unwrap();
        w.player = Point { x: 11, y: 9 };
        w.refresh_senses();
        let hulls_before = hull_hps(&w, id);
        let door_at = Point { x: 10, y: 9 };
        let door_idx = w
            .vehicle(id)
            .unwrap()
            .parts
            .iter()
            .position(|p| p.part == "ship_door")
            .unwrap();
        place_zombie(&mut w, Point { x: 9, y: 9 }, "mon_zombie_hulk");
        // Alert the hulk with a loud noise on the survivor's side of the door.
        w.emit_sound(Point { x: 11, y: 9 }, 100).unwrap();
        for _ in 0..20 {
            if w.vehicle(id).unwrap().parts[door_idx].hp == 0 {
                break;
            }
            w.apply(Action::Wait);
            w.hp = 10_000;
        }
        assert_eq!(
            w.vehicle(id).unwrap().parts[door_idx].hp,
            0,
            "hulk should break interior cabin door"
        );
        assert_eq!(hull_hps(&w, id), hulls_before, "hull must take 0 damage");
        assert_eq!(w.vehicle_can_float(id), Some(true));

        // Verify `batter_vehicle` breaks the door while sparing `ship_hull`.
        let mut w_batter = water_world(&vcat, Wave::CURRENT, Point { x: 2, y: 2 });
        let bid = w_batter
            .spawn_vehicle("hulk_boat", origin, Direction::East, 0)
            .unwrap();
        let b_hulls = hull_hps(&w_batter, bid);
        let mut tries = 0u64;
        while w_batter.vehicle(bid).unwrap().parts[door_idx].hp > 0 && tries < 30 {
            let mut rolls = Random(tries + 1);
            assert!(w_batter.batter_vehicle(door_at, 120, &mut rolls));
            tries += 1;
        }
        assert_eq!(w_batter.vehicle(bid).unwrap().parts[door_idx].hp, 0);
        assert_eq!(hull_hps(&w_batter, bid), b_hulls);

        // Exterior bare hull edge: non-aquatic/batter spares hull; AQUATIC in deep water may hit it.
        let bare_edge = Point { x: 13, y: 9 };
        let non_hull_parts = w_batter.vehicle_bash_parts(bid, bare_edge, false);
        assert!(non_hull_parts
            .iter()
            .all(|&i| w_batter.vehicle(bid).unwrap().parts[i].part != "ship_hull"));
        let aquatic_parts = w_batter.vehicle_bash_parts(bid, bare_edge, true);
        assert!(aquatic_parts
            .iter()
            .any(|&i| w_batter.vehicle(bid).unwrap().parts[i].part == "ship_hull"));
    }

    /// Test C: vehicle bulkheads attenuate sound (+24 closed opaque, +10
    /// windshield, 0 open door), and either opening a sealed container door or
    /// firing a >= 70 dB gunshot right outside wakes dormant container zombies.
    #[test]
    fn opening_door_or_gunshot_wakes_sealed_container_zombies() {
        let vcat = sealed_cargo_ship_catalog();
        let origin = Point { x: 8, y: 8 };
        let door_at = Point { x: 8, y: 9 };
        let inside_door = Point { x: 9, y: 9 };
        let inside_glass = Point { x: 17, y: 9 };

        // Check attenuation across opaque door (24), windshield (10), and open door (0).
        let mut w = water_world(&vcat, Wave::CURRENT, Point { x: 7, y: 9 });
        let id = w
            .spawn_vehicle("sealed_ship", origin, Direction::East, 0)
            .unwrap();
        place_zombie(&mut w, inside_door, "mon_zombie");
        w.emit_sound(Point { x: 19, y: 9 }, 45).unwrap();
        // 45 - (10 + 3) through windshield - 3 = 29 dB.
        assert_eq!(w.sound_at(inside_glass), 29);
        w.emit_sound(Point { x: 7, y: 9 }, 45).unwrap();
        // 45 - (24 + 3) through closed opaque door - 3 = 15 dB.
        assert_eq!(w.sound_at(inside_door), 15);
        assert!(w.dormant_in_compartment(0, w.elapsed_moves, None));
        for _ in 0..10 {
            w.emit_sound(Point { x: 7, y: 9 }, 45).unwrap();
            w.apply(Action::Wait);
        }
        assert_eq!(w.zombies[0].position, inside_door);
        assert!(w.zombies[0].last_seen.is_none());

        // Sub-case 1: opening the sealed door wakes the zombie immediately and drops loss to 0.
        assert_eq!(
            w.apply(Action::Open(Direction::East)),
            crate::Outcome::Opened
        );
        assert_eq!(w.vehicle_door(door_at), Some(true));
        w.emit_sound(Point { x: 7, y: 9 }, 45).unwrap();
        assert_eq!(w.sound_at(inside_door), 39);
        assert!(!w.dormant_in_compartment(0, w.elapsed_moves, None));
        assert!(w.zombies[0].last_seen.is_some());
        assert!(w.vehicle_can_float(id).unwrap());

        // Sub-case 2: gunshot (>= 70 dB) right outside the closed bulkhead wakes immediately.
        let mut wg = water_world(&vcat, Wave::CURRENT, Point { x: 1, y: 1 });
        wg.spawn_vehicle("sealed_ship", origin, Direction::East, 0)
            .unwrap();
        place_zombie(&mut wg, inside_door, "mon_zombie");
        assert!(wg.dormant_in_compartment(0, wg.elapsed_moves, None));
        wg.emit_sound(Point { x: 7, y: 9 }, 70).unwrap();
        // 70 - (24 + 3) through closed opaque door - 3 = 40 dB (== wake threshold).
        assert_eq!(wg.sound_at(inside_door), 40);
        assert!(!wg.dormant_in_compartment(0, wg.elapsed_moves, None));
        wg.apply(Action::Wait);
        assert!(wg.zombies[0].last_seen.is_some());
    }

    /// Test D: moving and rotating a boat carries Deck 0 zombies standing on
    /// `aisle`, `cargo_space`, and `BOARDABLE` tiles without dropping any into
    /// deep water, and unalerted stowaways hold their footing while moving.
    #[test]
    fn moving_and_rotating_boat_carries_all_deck_0_riders_and_holds_unalerted() {
        let mut rows = shipboard_parts();
        let mounts = vec![
            json!({"x":0,"y":0,"parts":["ship_frame","ship_hull","ship_seat"]}),
            json!({"x":1,"y":0,"parts":["ship_frame","ship_hull","ship_aisle"]}),
            json!({"x":2,"y":0,"parts":["ship_frame","ship_hull","ship_cargo"]}),
            json!({"x":3,"y":0,"parts":["ship_frame","ship_hull","ship_board"]}),
        ];
        rows.push(json!({"type":"vehicle","id":"deck0_boat","name":"deck0 boat","parts":mounts}));
        let vcat = VehicleCatalog::from_json(&json!(rows).to_string()).unwrap();

        let origin = Point { x: 10, y: 10 };
        let mut w = water_world(&vcat, Wave::CURRENT, Point { x: 1, y: 1 });
        // Surround the distant survivor with opaque walls so deck riders have no LOS.
        let wall = Cell {
            terrain: data().terrain("t_wall").unwrap(),
            furniture: None,
        };
        for p in [
            Point { x: 1, y: 0 },
            Point { x: 0, y: 1 },
            Point { x: 2, y: 1 },
            Point { x: 1, y: 2 },
            Point { x: 2, y: 2 },
        ] {
            w.map.rebuild_tile(p, wall);
        }
        w.refresh_senses();
        let id = w
            .spawn_vehicle("deck0_boat", origin, Direction::East, 0)
            .unwrap();
        let seat_pos = Point { x: 10, y: 10 };
        let aisle_pos = Point { x: 11, y: 10 };
        let cargo_pos = Point { x: 12, y: 10 };
        for p in [seat_pos, aisle_pos, cargo_pos] {
            place_zombie(&mut w, p, "mon_zombie");
        }
        let offsets: Vec<[i16; 2]> = w
            .zombies
            .iter()
            .map(|m| w.vehicle(id).unwrap().mount_at(m.position).unwrap())
            .collect();

        // Nudge east twice, then rotate to South.
        assert!(w.nudge_vehicle(id, (1, 0)));
        assert!(w.nudge_vehicle(id, (1, 0)));
        w.rotate_for_test(id, Direction::South, Point { x: 12, y: 10 });

        let v = w.vehicle(id).unwrap();
        for (i, m) in w.zombies.iter().enumerate() {
            let expected = v.position(offsets[i]).expect("rotated mount");
            assert_eq!(m.position, expected, "rider {i} dropped or shifted");
            assert_eq!(w.vehicle_at(m.position).map(|veh| veh.id), Some(id));
        }

        // Moving vessel (`speed != 0`): unalerted stowaways hold footing; alerted ones act.
        w.set_vehicle_speed(id, 2);
        assert!(w.rides_idly(0, w.elapsed_moves));
        assert!(w.rides_idly(1, w.elapsed_moves));
        assert!(w.rides_idly(2, w.elapsed_moves));
        w.zombies[1].last_seen = Some((Point { x: 1, y: 1 }, w.elapsed_moves + 500));
        assert!(!w.rides_idly(1, w.elapsed_moves));
    }

    /// M2 regression check: zero-damage vehicle bashes emit 0 dB below
    /// threshold, 12 dB at/above threshold when resisted, and 70 dB only when
    /// actual structural damage (`loss > 0`) occurs.
    #[test]
    fn bash_vehicle_muffles_zero_damage_blows_and_keeps_70db_on_real_hits() {
        let vcat = sealed_cargo_ship_catalog();
        let origin = Point { x: 8, y: 8 };
        let wall = Point { x: 9, y: 8 };

        // Place dry dock tiles north of the wall so wading_force does not halve bash force.
        let dry_world = || {
            let d = data();
            let water = Cell {
                terrain: d.terrain("t_water_dp").unwrap(),
                furniture: None,
            };
            let floor = Cell {
                terrain: d.terrain("t_floor").unwrap(),
                furniture: None,
            };
            let mut cells = vec![water; 30 * 20];
            cells[0] = floor;
            cells[7 * 30 + 9] = floor;
            cells[6 * 30 + 9] = floor;
            let map = Map::from_cells(d, 30, 20, cells);
            let mut w = World::new(map, Point { x: 1, y: 1 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(d)).unwrap();
            w.enable_injuries().unwrap();
            w.seed_combat(42);
            w.enable_combat().unwrap();
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
            let cal = Calendar::new(15, 12, 30).unwrap();
            w.enable_senses(cal).unwrap();
            w.enable_vehicles(&vcat, cal).unwrap();
            w.hp = 10_000;
            w.spawn_vehicle("sealed_ship", origin, Direction::East, 0)
                .unwrap();
            w
        };

        // Lone zombie (force 9 < threshold 12): loss == 0 -> 0 noise.
        let mut w0 = dry_world();
        place_zombie(&mut w0, Point { x: 9, y: 7 }, "mon_zombie");
        w0.zombies[0].credit = 200 * 100;
        assert!(w0.bash_vehicle(0, wall, 0));
        assert_eq!(w0.sound_at(wall), 0);

        // Pair of GROUP_BASH zombies (force 18 >= threshold 12, <= resist 28): loss == 0 -> 12 dB.
        let mut w12 = dry_world();
        place_zombie(&mut w12, Point { x: 9, y: 7 }, "mon_zombie");
        place_zombie(&mut w12, Point { x: 9, y: 6 }, "mon_zombie");
        w12.zombies[0].credit = 200 * 100;
        assert!(w12.bash_vehicle(0, wall, 0));
        assert_eq!(w12.sound_at(wall), 12);

        // Hulk (force 80 > resist 28): loss > 0 -> 70 dB.
        let mut w70 = dry_world();
        place_zombie(&mut w70, Point { x: 9, y: 7 }, "mon_zombie_hulk");
        w70.zombies[0].credit = 200 * 100;
        assert!(w70.bash_vehicle(0, wall, 0));
        assert_eq!(w70.sound_at(wall), 70);
    }

    /// Pre-`MONSTER_SHIPBOARD` wave (0.233.0) preserves legacy behavior for
    /// sound attenuation, futile bashing, 70 dB zero-damage noise, compartment
    /// dormancy, moving `rides_idly`, and non-`BOARDABLE` stowaway riding.
    #[test]
    fn pre_shipboard_wave_preserves_legacy_behavior() {
        let vcat = sealed_cargo_ship_catalog();
        let origin = Point { x: 8, y: 8 };
        let inside_door = Point { x: 9, y: 9 };
        let non_boardable_pos = Point { x: 10, y: 9 };
        let wall = Point { x: 9, y: 8 };
        let legacy = Wave::of_release("0.233.0").unwrap();
        let mut w = water_world(&vcat, legacy, Point { x: 1, y: 1 });
        let id = w
            .spawn_vehicle("sealed_ship", origin, Direction::East, 0)
            .unwrap();
        place_zombie(&mut w, inside_door, "mon_zombie");
        place_zombie(&mut w, non_boardable_pos, "mon_zombie");
        // No bulkhead sound attenuation: 45 - 3 - 3 = 39.
        w.emit_sound(Point { x: 7, y: 9 }, 45).unwrap();
        assert_eq!(w.sound_at(inside_door), 39);
        assert!(!w.dormant_in_compartment(0, w.elapsed_moves, None));
        // Weak zombie without LOS still reports legacy bash rating against steel wall.
        assert_eq!(w.monster_bash_force(0, wall), Some((2, 0, 10)));
        // Zero-damage bash still emits 70 dB on legacy wave.
        w.zombies[0].credit = 200 * 100;
        assert!(w.bash_vehicle(0, wall, 0));
        assert_eq!(w.sound_at(wall), 70);
        // Unalerted hostile monster on moving boat does not ride idly on legacy wave.
        w.set_vehicle_speed(id, 2);
        assert!(!w.rides_idly(0, w.elapsed_moves));
        w.set_vehicle_speed(id, 0);
        // Non-BOARDABLE interior rider is left behind on legacy wave.
        let mut rows = shipboard_parts();
        rows.push(
            json!({"type":"vehicle","id":"legacy_boat","name":"legacy boat","parts":[
                {"x":0,"y":0,"parts":["ship_frame","ship_hull","ship_seat"]},
                {"x":1,"y":0,"parts":["ship_frame","ship_hull","ship_aisle"]}
            ]}),
        );
        let lcat = VehicleCatalog::from_json(&json!(rows).to_string()).unwrap();
        let mut wl = water_world(&lcat, legacy, Point { x: 1, y: 1 });
        let lid = wl
            .spawn_vehicle("legacy_boat", Point { x: 10, y: 10 }, Direction::East, 0)
            .unwrap();
        let aisle_spot = Point { x: 11, y: 10 };
        place_zombie(&mut wl, aisle_spot, "mon_zombie");
        assert!(wl.nudge_vehicle(lid, (0, -1)));
        assert_eq!(wl.zombies[0].position, aisle_spot);
    }

    /// Verifies `vehicle_bash_can_damage` matches `pierce_mount` and
    /// `Blow::against` on armored mounts: `force=15` with `armor.resist=8`
    /// reduces `rest` to `7 < thin_wall.thresh=12`, dealing 0 real damage.
    #[test]
    fn armored_bash_threshold_matches_pierce_mount() {
        let mut rows = shipboard_parts();
        rows.push(
            json!({"type":"vehicle_part","id":"light_armor","item":"sheet_metal",
                "location":"armor","symbol":"X","durability":200,"flags":["ARMOR"],
                "damage_reduction":{"all":8}}),
        );
        rows.push(
            json!({"type":"vehicle_part","id":"thin_wall","item":"sheet_metal",
                "location":"center","symbol":"#","durability":120,"flags":["OPAQUE","OBSTACLE"],
                "damage_reduction":{"all":4}}),
        );
        rows.push(
            json!({"type":"vehicle","id":"armored_box","name":"armored box","parts":[
                {"x":0,"y":0,"parts":["ship_frame","ship_hull","thin_wall","light_armor"]}
            ]}),
        );
        let vcat = VehicleCatalog::from_json(&json!(rows).to_string()).unwrap();
        let mut w = water_world(&vcat, Wave::CURRENT, Point { x: 1, y: 1 });
        let id = w
            .spawn_vehicle("armored_box", Point { x: 8, y: 8 }, Direction::East, 0)
            .unwrap();
        let armored_at = Point { x: 8, y: 8 };
        assert!(!w.vehicle_bash_can_damage(id, armored_at, 15, false));
        let before = w.mount_health(id, armored_at);
        let wall_idx = w
            .vehicle(id)
            .unwrap()
            .parts
            .iter()
            .position(|p| p.part == "thin_wall")
            .unwrap();
        w.damage_vehicle_part(id, wall_idx, DamageType::Bash, 15)
            .unwrap();
        assert_eq!(w.mount_health(id, armored_at), before);

        assert!(w.vehicle_bash_can_damage(id, armored_at, 20, false));
        w.damage_vehicle_part(id, wall_idx, DamageType::Bash, 20)
            .unwrap();
        assert!(w.mount_health(id, armored_at) < before);
    }
}
