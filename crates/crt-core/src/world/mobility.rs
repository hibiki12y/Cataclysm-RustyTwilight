//! Survivor movement modes and crossings. Running stays in the existing
//! stamina system. Low stances, swimming and jobs opt in together.

mod diving;
pub use diving::OxygenEffect;

use super::{
    gates, items::has_flag, movement::elapsed_at_speed, BuildActivity, InjuryKind, Item, Outcome,
    World,
};
use crate::{BodyPart, BodySite, Direction, Distance, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Posture {
    #[default]
    Standing,
    Crouching,
    Prone,
}
impl Posture {
    pub(super) fn cost(self) -> u32 {
        match self {
            Self::Standing => 1,
            Self::Crouching => 2,
            Self::Prone => 5,
        }
    }

    pub(super) fn visibility(self) -> u32 {
        match self {
            Self::Standing => 100,
            Self::Crouching => 70,
            Self::Prone => 50,
        }
    }

    pub(super) fn footsteps(self) -> u8 {
        match self {
            Self::Standing => 60,
            Self::Crouching => 50,
            Self::Prone => 40,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Mobility {
    pub(super) posture: Posture,
    swimming: u8,
    oxygen: Option<u8>,
    pub(super) job: Option<BuildActivity>,
}

/// iexamine::chainfence charges 400 moves and gives back ten for each point
/// of dexterity. More than 40 points also pay for the `landing` behind the
/// fence. BN even returns the moves beyond that. Here a climb takes time.
pub(super) fn climbing_cost(dexterity: u8, landing: u32) -> u32 {
    (400 + landing)
        .saturating_sub(10 * u32::from(dexterity))
        .max(1)
}

impl World<'_> {
    pub fn enable_mobility(&mut self, swimming: u8) -> Result<()> {
        ensure!(
            self.survivor.is_some()
                && self.elapsed_moves == 0
                && self.zones.parked.is_empty()
                && self.mobility.is_none()
                && self.hp > 0,
            "mobility requires a new survivor"
        );
        ensure!(swimming <= 10, "invalid swimming skill");
        self.mobility = Some(Mobility {
            posture: Posture::Standing,
            swimming,
            oxygen: None,
            job: None,
        });
        self.enter_water();
        Ok(())
    }

    pub fn mobility_enabled(&self) -> bool {
        self.mobility.is_some()
    }

    pub fn posture(&self) -> Posture {
        self.mobility
            .as_ref()
            .map_or(Posture::Standing, |m| m.posture)
    }

    /// The time that `avatar::set_movement_mode` takes to change between
    /// standing, crouching and lying. A mech changes only its leg power.
    pub(super) fn charge_posture(&mut self, from: Posture, to: Posture) {
        use Posture::{Crouching, Prone, Standing};
        let cost = match (from, to) {
            (Standing, Crouching) | (Crouching, Standing) => 100,
            (Crouching, Prone) | (Prone, Crouching) => 200,
            (Standing, Prone) | (Prone, Standing) => 300,
            _ => return,
        };
        if self.is_riding() || !self.in_wave(super::gates::POSTURE_MOVES) {
            return;
        }
        let load = self.load();
        let elapsed = self.elapsed_cost(cost);
        self.advance_clock(Outcome::Waited, cost, elapsed, load);
    }

    /// Set up a posture without the time that the change takes.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn start_in_posture(&mut self, posture: Posture) {
        self.mobility.as_mut().expect("mobility").posture = posture;
    }

    /// Older games change the posture for free. The next action decides how
    /// many movement points to spend at the selected pace.
    pub fn set_posture(&mut self, posture: Posture) -> Result<()> {
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(self.boarded_vehicle().is_none(), "leave the vehicle first");
        ensure!(
            !self.is_riding() || self.piloting_mech() && posture != Posture::Prone,
            "dismount first"
        );
        if self.knocked_down() && posture != Posture::Prone {
            self.clear_action_feedback();
            let load = self.load();
            let elapsed = self.elapsed_cost(MOVES_PER_TURN);
            self.try_stand();
            self.advance_clock(Outcome::Waited, MOVES_PER_TURN, elapsed, load);
            return Ok(());
        }
        let state = self.mobility.as_mut().context("mobility disabled")?;
        let before = state.posture;
        if state.posture != posture || self.running {
            state.posture = posture;
            self.running = false;
            self.reset_aim();
        }
        self.clear_action_feedback();
        if posture == Posture::Prone {
            self.stop_haul();
        }
        self.charge_posture(before, posture);
        Ok(())
    }

    pub(super) fn deep(&self, p: Point) -> bool {
        self.map
            .at(p)
            .is_some_and(|c| has_flag(c, "DEEP_WATER") && has_flag(c, "SWIMMABLE"))
            && !self.on_floating_deck(p)
    }

    /// The athletics skill at the start, for a game without training.
    pub(in crate::world) fn swimming_level(&self) -> u8 {
        self.mobility.as_ref().map_or(0, |m| m.swimming)
    }

    pub fn swimming(&self) -> bool {
        self.mobility_enabled() && self.deep(self.player)
    }

    /// Seconds of breath remaining while submerged. None at the surface.
    pub fn oxygen(&self) -> Option<u8> {
        self.mobility.as_ref()?.oxygen
    }

    /// Character::swim_speed uses 60 g of load and 125 ml of worn volume per
    /// increment. A cost of at least 500 means the swimmer cannot stay afloat.
    pub fn swim_cost(&self) -> Option<u32> {
        let state = self.mobility.as_ref()?;
        let s = self.survivor?;
        let skill = i64::from(state.swimming);
        let mut cost = 440 + (self.load().weight_mg / 60_000) as i64 - 50 * skill;
        let legs =
            self.clothing_encumbrance(BodyPart::LegL) + self.clothing_encumbrance(BodyPart::LegR);
        cost += (50 - 2 * skill) * i64::from(legs / 10)
            + (80 - 3 * skill) * i64::from(self.clothing_encumbrance(BodyPart::Torso) / 10);
        let mut flotation = false;
        for id in self.worn_armor_ids() {
            let kind = self.instance(id)?.kind;
            let Some(def) = self.item_definition(kind) else {
                continue;
            };
            cost = cost.saturating_add((def.volume_ml / 125).saturating_mul(10 - skill));
            flotation |= def.flags.contains("FLOTATION");
        }
        cost = cost.saturating_sub(i64::from(s.strength) * 6 + i64::from(s.dexterity) * 4);
        cost = (cost as f64 * f64::from(self.mutation_effects().movecost_swim_modifier)) as i64;
        for (b, _) in self
            .installed_bionics()
            .filter(|(b, _)| b.swim_bonus != 0. && self.bionic_active(&b.id))
        {
            cost = (cost as f64 * (1. + f64::from(b.swim_bonus))) as i64;
        }
        cost = (cost as f64 - self.stroke_bonus(s.strength)) as i64;
        if flotation && !self.water_cube() {
            cost = cost.clamp(200, 400);
        }
        if state.oxygen.is_some() && cost < 500 {
            cost -= 50;
        }
        cost = cost.saturating_add(if self.running {
            -80
        } else {
            match state.posture {
                Posture::Standing => 0,
                Posture::Crouching => 50,
                Posture::Prone => 150,
            }
        });
        Some(cost.clamp(30, i64::from(u32::MAX)) as u32)
    }

    /// What fins on the feet and paws or webs on free hands take off the cost
    /// (BN `Character::swim_speed`).
    fn stroke_bonus(&self, strength: u8) -> f64 {
        if !self.in_wave(gates::SM_SWIM_GEAR) {
            return 0.;
        }
        let strength = f64::from(strength);
        let count = |sites: [BodySite; 2], met: &dyn Fn(BodySite) -> bool| {
            sites.into_iter().filter(|&site| met(site)).count()
        };
        let hands = count([BodySite::HandL, BodySite::HandR], &|site| {
            !self.flag_covers(site, "ALLOWS_NATURAL_ATTACKS")
        }) as f64
            / 2.;
        let palms: f64 = [
            ("PAWS", 20. + 3. * strength),
            ("PAWS_LARGE", 20. + 4. * strength),
            ("WEBBED", 60. + 5. * strength),
        ]
        .into_iter()
        .filter(|(id, _)| self.has_mutation(id))
        .map(|(_, bonus)| bonus * hands)
        .sum();
        let fins = count([BodySite::FootL, BodySite::FootR], &|site| {
            self.wears_flag_on(site, "FIN")
        });
        // BN halves whole moves for a single fin.
        palms + (15. * strength * fins as f64 / 2.).floor()
    }

    pub(super) fn step_moves(&self, target: Point, base: u32, diagonal: bool) -> u32 {
        self.step_moves_into(self, target, base, diagonal)
    }

    /// The landing decides whether to swim. Price the stride with the
    /// survivor and road at departure, even when the target is on another map.
    pub(super) fn step_moves_into(
        &self,
        destination: &Self,
        target: Point,
        base: u32,
        diagonal: bool,
    ) -> u32 {
        if self.mobility_enabled() && destination.deep(target) {
            let cost = self.swim_cost().expect("swimmer");
            if diagonal && self.distance == Distance::Circular {
                (f64::from(cost) * std::f64::consts::SQRT_2) as u32
            } else {
                cost
            }
        } else {
            self.movement_cost(base, diagonal, self.running)
        }
    }

    /// BN's submerged bed terrains omit `WATER_CUBE` (`terrain-liquids.json`).
    pub(in crate::world) fn is_submerged_bed(&self, cell: crate::Cell<'_>) -> bool {
        self.in_wave(gates::W_SUBMERGED_BEDS)
            && matches!(
                cell.terrain.id.as_str(),
                "t_ocean_bed" | "t_lake_bed_concrete" | "t_lake_bed_concrete_yellow"
            )
    }

    /// BN's `t_ocean_bed` omits `SALT_WATER` (`terrain-liquids.json`).
    pub(in crate::world) fn is_salt_water(&self, cell: crate::Cell<'_>) -> bool {
        has_flag(cell, "SALT_WATER")
            || self.in_wave(gates::W_SUBMERGED_BEDS) && cell.terrain.id == "t_ocean_bed"
    }

    fn water_cube(&self) -> bool {
        self.map
            .at(self.player)
            .is_some_and(|c| has_flag(c, "WATER_CUBE") || self.is_submerged_bed(c))
    }

    fn underwater_stairs(&self) -> bool {
        self.map.at(self.player).is_some_and(|c| {
            matches!(
                c.terrain.id.as_str(),
                "t_stairs_up_underwater" | "t_stairs_down_underwater"
            )
        })
    }

    pub(super) fn enter_water(&mut self) {
        self.douse_in_water();
        if !self.mobility_enabled() {
            return;
        }
        let deep = self.swimming();
        let water_cube = self.water_cube();
        let submerged = deep || water_cube;
        let sinking = submerged && (water_cube || self.swim_cost().is_some_and(|n| n >= 500));
        if submerged {
            self.soak();
        }
        let state = self.mobility.as_mut().expect("enabled");
        if !submerged {
            state.oxygen = None;
        } else if sinking && state.oxygen.is_none() {
            state.oxygen = Some(30 + 2 * self.survivor.expect("swimmer").strength);
        }
    }

    pub fn surface(&mut self) -> Result<()> {
        ensure!(
            self.hp > 0
                && self.oxygen().is_some()
                && !self.water_cube()
                && self.swim_cost().is_some_and(|n| n < 500),
            "cannot surface here"
        );
        self.mobility.as_mut().expect("enabled").oxygen = None;
        self.advance_time(self.elapsed_cost(MOVES_PER_TURN))
    }

    pub(super) fn use_oxygen(&mut self, turns: u64) {
        if self.has_mutation("GILLS") || self.has_mutation("GILLS_CEPH") {
            return;
        }
        let mut turns = turns;
        if self.diving_enabled() {
            turns = self.breathe_from_tank(turns);
        }
        if self.in_wave(gates::SM_REBREATHER) {
            turns = self.breathe_from_mask(turns);
        }
        let Some(oxygen) = self.oxygen() else {
            return;
        };
        while turns > u64::from(oxygen) && self.implant_trigger("bio_gills") {
            turns = turns.saturating_sub(5);
        }
        let left = oxygen.saturating_sub(turns.min(255) as u8);
        self.mobility.as_mut().expect("enabled").oxygen = Some(left);
        let drowning = turns.saturating_sub(u64::from(oxygen));
        if self.hp > 0 && drowning > 0 {
            let before = self.damage_taken;
            self.receive_damage(
                BodyPart::Torso,
                drowning.saturating_mul(5).min(u64::from(u16::MAX)) as u16,
                InjuryKind::Bash,
            );
            let lost = self.damage_taken.saturating_sub(before);
            self.note_environmental_harm(super::EnvironmentalHarm::Drowning, lost);
            self.reset_aim();
            if self.hp == 0 {
                self.running = false;
            }
        }
    }

    /// Whether a step onto this square picks up what lies there. The owner
    /// of the ground is a separate question.
    fn collects_at(&self, target: Point) -> bool {
        self.auto_pickup_enabled()
            && !self.is_riding()
            && !self.hauling()
            && self.can_access_items(target)
    }

    /// Deployed equipment of a mission is an item in CRT and furniture in BN.
    /// Neither a step nor a haul takes it from the square `at`.
    pub(super) fn stays_on_floor(&self, kind: Item, at: Point) -> bool {
        self.deployed_in(kind, self.items_at(at))
    }

    /// [`World::stays_on_floor`] for the pile of a floor that is not active.
    pub(super) fn deployed_in(&self, kind: Item, pile: &[(Item, u32)]) -> bool {
        match self.item_id(kind) {
            "rmi2_corpse" => matches!(
                self.field_target(),
                Some(("MISSION_ROBOFAC_INTERCOM_2", _, _))
            ),
            "autodoc" | "autodoc_couch" => self.surgery_enabled(),
            "autoclave" | "medium_storage_battery" | "jug_plastic" => {
                self.implant_fuel().is_some()
                    && pile
                        .iter()
                        .any(|&(other, _)| self.item_id(other) == "autoclave")
            }
            _ => false,
        }
    }

    /// The owner of the ground under the survivor, if only that keeps the
    /// items there from being picked up with the step.
    pub fn pickup_barred_by(&self) -> Option<&str> {
        let here = self.player;
        if !self.collects_at(here) || self.items_at(here).is_empty() {
            return None;
        }
        self.land_owner(here).or_else(|| {
            let id = self.theirs_at(here).into_iter().next()?;
            let owner = self.foreign_item(id)?;
            self.faction_title(owner)
        })
    }

    pub(super) fn arrive(&mut self, target: Point) {
        self.move_in(target, true);
    }

    /// [`Self::arrive`], or the same walk without collecting anything.
    pub(super) fn move_in(&mut self, target: Point, collect: bool) {
        let moved = self.player != target;
        if moved {
            self.leave_scent();
        }
        self.player = target;
        if moved && self.contacts_enabled() && self.native_modifier_active("grabbed") {
            // BN's try_remove_grab: without a holder the first step frees.
            // The effect needs the timed effects, so it cannot be refused.
            let _ = self.end_effect("grabbed", None);
        }
        if let Some(i) = self.ridden_index() {
            // game::place_player resolves the mount before the avatar's field pass.
            self.zombies[i].position = target;
            self.enter_monster_web(i);
        } else if collect && self.collects_at(target) && self.map.faction_owner(target).is_none() {
            let leave: Vec<Item> = self
                .items_at(target)
                .iter()
                .map(|&(kind, _)| kind)
                .filter(|&kind| self.stays_on_floor(kind, target) || !self.auto_pickup_allows(kind))
                .collect();
            let mut skip = self.theirs_at(target);
            // BN leaves a filled bucket without a question. An empty glass of
            // the same kind can still be picked up.
            if self.in_wave(crate::gates::B_OPEN_VESSELS) {
                skip.extend(
                    self.ground_batches_at(target)
                        .filter(|&id| self.filled_bucket(id)),
                );
            }
            // Without the option of the player only the limit of BN holds.
            let limited = self.pickup_limit_capacity();
            if self.survivor.is_some() && (limited || self.in_wave(crate::gates::CARRY_OVERLOAD)) {
                let mut load = self.load();
                let candidates: Vec<_> = self
                    .items
                    .batches()
                    .filter(|(id, b)| {
                        b.position == Some(target) && !leave.contains(&b.kind) && !skip.contains(id)
                    })
                    .map(|(id, b)| (id, b.kind, b.count, b.contents))
                    .collect();
                for (id, kind, count, contents) in candidates {
                    let (weight, volume) = self.physical_dimensions(id, kind, count, contents);
                    let fits = match limited {
                        true => load.can_store(weight, volume, false),
                        false => load.can_lift(weight, true),
                    };
                    if fits {
                        load.weight_mg = load.weight_mg.saturating_add(weight);
                        load.volume_ml = load.volume_ml.saturating_add(volume);
                    } else {
                        skip.insert(id);
                        self.last_pickup_blocked = true;
                    }
                }
            }
            let (mut stacks, ids) = self
                .items
                .take_at(target, |kind| leave.contains(&kind), &skip);
            for (kind, count) in &mut stacks {
                let batches = ids.iter().filter_map(|&id| self.items.batch(id));
                let units = batches
                    .filter(|(_, batch)| batch.kind == *kind)
                    .flat_map(|(first, batch)| (first..).take(batch.units().into()))
                    .filter_map(|id| self.instance(id))
                    .map(|it| self.pickup_units(it))
                    .fold(0, u32::saturating_add);
                // A snapshot refuses a record above this limit.
                *count = units.min(self.quantity_limit());
            }
            self.last_pickups = stacks;
            self.note_own_pickups(ids);
        }
        if moved
            && self.gun_wear_enabled()
            && self.swimming()
            && self
                .map
                .at(target)
                .is_some_and(|cell| self.is_salt_water(cell))
        {
            self.rust_inventory();
        }
        self.enter_water();
        self.meet_traps();
    }

    /// Crossing a thin obstacle ends on the next free square so a survivor
    /// never occupies an impassable fence in a snapshot.
    pub fn climb(&mut self, direction: Direction) -> Result<()> {
        self.cross_obstacle(direction, false)
    }

    pub fn vault(&mut self, direction: Direction) -> Result<()> {
        self.cross_obstacle(direction, true)
    }

    fn cross_obstacle(&mut self, direction: Direction, vault: bool) -> Result<()> {
        ensure!(!self.mutation_powered("SHELL2"), "leave the shell first");
        ensure!(!self.is_riding(), "dismount first");
        ensure!(self.webbed() == 0, "escape the web first");
        ensure!(!self.grabbed(), "break the grab first");
        ensure!(
            self.hp > 0
                && self.mobility_enabled()
                && self.boarded_vehicle().is_none()
                && self.posture() != Posture::Prone
                && !self.swimming(),
            "cannot cross in this state"
        );
        let middle = self.player.neighbor(direction).context("no obstacle")?;
        let tile = self.map.at(middle).context("outside the map")?;
        // The gate menu and the movement menu use the same slip roll, cost
        // and landing rules for a chain-link fence.
        if tile.terrain.id == "t_chainfence" && self.settlement_enabled() {
            ensure!(!vault, "climb the fence");
            return self.climb_fence(middle).map(|_| ());
        }
        let simple = has_flag(tile, "CLIMB_SIMPLE");
        let thin = has_flag(tile, "THIN_OBSTACLE");
        ensure!(
            if vault {
                simple || (thin && !has_flag(tile, "CLIMBABLE"))
            } else {
                has_flag(tile, "CLIMBABLE") && !has_flag(tile, "TREE")
            },
            "unsuitable obstacle"
        );
        let target = middle.neighbor(direction).context("no landing")?;
        ensure!(
            self.map.standing_cost(target).is_some()
                && self.npc_at(target).is_none()
                && self.npc_at(middle).is_none()
                && self.vehicle_at(middle).is_none()
                && self.vehicle_at(target).is_none()
                && !self
                    .zombies
                    .iter()
                    .any(|m| m.position == target || m.position == middle),
            "blocked crossing"
        );
        let s = self.survivor.expect("enabled");
        ensure!(self.can_run(), "too tired or injured to climb");
        let cost = if simple || vault {
            300
        } else {
            climbing_cost(s.dexterity, 0)
        };
        self.move_with_effort(target, cost);
        Ok(())
    }

    pub(super) fn move_with_effort(&mut self, target: Point, cost: u32) {
        self.clear_action_feedback();
        self.reset_aim();
        self.running = false;
        let load = self.load();
        let speed = self.speed_with_load(load);
        let (from, gait) = (self.elevation(), self.move_gait());
        self.arrive(target);
        self.moved_to(from, gait);
        let cost = cost.saturating_add(self.trap_delay());
        let elapsed = elapsed_at_speed(cost, speed);
        self.advance_clock(Outcome::Moved, cost, elapsed, load);
    }

    pub(super) fn restore_mobility(&mut self, saved: Option<&Mobility>) -> Result<()> {
        ensure!(
            self.mobility.as_ref().map(|m| m.swimming) == saved.map(|m| m.swimming),
            "incompatible mobility settings"
        );
        let Some(saved) = saved else { return Ok(()) };
        let s = self.survivor.context("missing swimmer")?;
        ensure!(
            !self.running || saved.posture == Posture::Standing,
            "cannot run in a low stance"
        );
        let submerged = self.swimming() || self.water_cube();
        ensure!(
            saved
                .oxygen
                .map_or(!self.water_cube() || self.underwater_stairs(), |n| n
                    <= 30 + 2 * s.strength
                    && submerged),
            "invalid breath"
        );
        if let Some(job) = &saved.job {
            job.validate(self)?;
        }
        self.mobility = Some(saved.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, MapSpec, Survivor, Wave};
    use serde_json::json;

    /// Reproduces #417: stepping onto `t_stairs_up_underwater` or
    /// `t_stairs_down_underwater` (DEEP_WATER + WATER_CUBE without SWIMMABLE)
    /// must keep/start oxygen without replenishing it and reload cleanly.
    /// Legacy saves with `oxygen: None` on underwater stairs remain recoverable,
    /// while `oxygen: None` on `t_water_cube` is still rejected.
    #[test]
    fn underwater_stairs_preserve_breath_and_recover_legacy_saves() {
        let data = crate::catalog::checkout::data();
        let make = |start: Point| {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": [
                    ".....",
                    "..^..",
                    ".d.u.",
                    "..b~.",
                    "....."
                ],
                "fill_ter": "t_floor",
                "terrain": {
                    "^": "t_stairs_up",
                    "d": "t_stairs_down_underwater",
                    "u": "t_stairs_up_underwater",
                    "b": "t_lake_bed",
                    "~": "t_water_cube"
                }
            }))
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), start).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_mobility(8).unwrap();
            w
        };
        let reload = |start: Point, w: &World<'_>| {
            let snap = w.snapshot().expect("snapshot");
            let mut copy = make(start);
            copy.restore_snapshot(&snap, |_| unreachable!())
                .expect("restore snapshot");
            copy
        };

        // Dry floor -> underwater stairs up / down starts breath and reloads.
        for (dir, label) in [(Direction::East, "up"), (Direction::West, "down")] {
            let mut w = make(Point { x: 2, y: 2 });
            assert_eq!(w.oxygen(), None);
            let outcome = w.apply(Action::Step(dir));
            assert_eq!(outcome, Outcome::Moved, "{label}");
            let air = w.oxygen().expect("oxygen must stay active on stairs");
            assert!(air > 0 && air <= w.max_oxygen(), "{label}: air={air}");
            let copy = reload(Point { x: 2, y: 2 }, &w);
            assert_eq!(copy.oxygen(), Some(air), "{label}");
            assert_eq!(copy.player(), w.player(), "{label}");
        }

        // Lake bed with depleted breath -> underwater stairs up does not clear or replenish.
        let mut w = make(Point { x: 2, y: 2 });
        assert_eq!(w.apply(Action::Step(Direction::South)), Outcome::Moved);
        w.mobility.as_mut().unwrap().oxygen = Some(25);
        assert_eq!(w.apply(Action::Step(Direction::NorthEast)), Outcome::Moved);
        let air = w.oxygen().expect("oxygen must not clear from lake bed");
        assert!(air <= 25 && air > 0, "air must not replenish: {air}");
        let copy = reload(Point { x: 2, y: 2 }, &w);
        assert_eq!(copy.oxygen(), Some(air));

        // Legacy checkpoint with missing oxygen on underwater stairs recovers cleanly.
        let mut legacy = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        legacy["mobility"]["oxygen"] = serde_json::Value::Null;
        let legacy_snap = serde_json::from_value(legacy).unwrap();
        let mut recovered = make(Point { x: 2, y: 2 });
        recovered
            .restore_snapshot(&legacy_snap, |_| unreachable!())
            .expect("legacy underwater stairs save must recover");
        assert_eq!(recovered.oxygen(), None);

        // Corrupted checkpoint with missing oxygen on `t_water_cube` is still rejected.
        let mut cube = make(Point { x: 2, y: 2 });
        assert_eq!(
            cube.apply(Action::Step(Direction::SouthEast)),
            Outcome::Moved
        );
        let mut bad_cube = serde_json::to_value(cube.snapshot().unwrap()).unwrap();
        bad_cube["mobility"]["oxygen"] = serde_json::Value::Null;
        let bad_snap = serde_json::from_value(bad_cube).unwrap();
        let err = make(Point { x: 2, y: 2 })
            .restore_snapshot(&bad_snap, |_| unreachable!())
            .unwrap_err();
        assert_eq!(err.root_cause().to_string(), "invalid breath");
    }

    /// What: BN's stubbed submerged bed terrains (`t_lake_bed_concrete`,
    /// `t_lake_bed_concrete_yellow`, `t_ocean_bed`) prevent surfacing
    /// underwater and keep breath active; `t_ocean_bed` yields `salt_water`;
    /// pre-gate `0.257.0` keeps legacy behavior and accepts `oxygen: None`.
    /// Why: BN omits `WATER_CUBE` / `SALT_WATER` on those entries in
    /// `terrain-liquids.json`, letting swimmers breathe on B4 and gather
    /// fresh water on B5 (`#489`, `#490`).
    /// How: step from dry floor onto each bed terrain under `Wave::CURRENT`
    /// and `0.257.0`, check `surface()`, `oxygen()`, `source_liquid()`, and
    /// `restore_snapshot`.
    #[test]
    fn submerged_beds_require_breath_and_ocean_bed_yields_salt_water() {
        let data = crate::catalog::checkout::data();
        let start = Point { x: 2, y: 2 };
        let make = |wave| {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": [
                    ".....",
                    "..o..",
                    ".c.y.",
                    ".....",
                    "....."
                ],
                "terrain": {
                    ".": "t_floor",
                    "c": "t_lake_bed_concrete",
                    "y": "t_lake_bed_concrete_yellow",
                    "o": "t_ocean_bed"
                }
            }))
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), start).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_mobility(8).unwrap();
            w.enable_settlement(crate::Calendar::new(15, 12, 30).unwrap())
                .unwrap();
            w
        };

        let salt = data.item_kind("salt_water").unwrap();
        let fresh = data.item_kind("water").unwrap();
        for (dir, label, expected_liquid) in [
            (Direction::West, "t_lake_bed_concrete", fresh),
            (Direction::East, "t_lake_bed_concrete_yellow", fresh),
            (Direction::North, "t_ocean_bed", salt),
        ] {
            let mut w = make(Wave::CURRENT);
            assert_eq!(w.apply(Action::Step(dir)), Outcome::Moved, "{label}");
            let pos = w.player();
            assert_eq!(w.source_liquid(pos), Some(expected_liquid), "{label}");
            let air = w.oxygen().expect("oxygen must stay active on bed");
            assert!(air > 0 && air <= w.max_oxygen(), "{label}");
            assert!(w.surface().is_err(), "{label} must refuse surface()");
            let mut bad = serde_json::to_value(w.snapshot().unwrap()).unwrap();
            bad["mobility"]["oxygen"] = serde_json::Value::Null;
            let bad_snap = serde_json::from_value(bad).unwrap();
            let err = make(Wave::CURRENT)
                .restore_snapshot(&bad_snap, |_| unreachable!())
                .unwrap_err();
            assert_eq!(err.root_cause().to_string(), "invalid breath", "{label}");
        }

        // Flotation vest must not clamp swim cost to 400 on submerged beds.
        let mut diver = make(Wave::CURRENT);
        diver.mobility.as_mut().unwrap().swimming = 0;
        diver.enable_combat().unwrap();
        let vest = data.item_kind("flotation_vest").unwrap();
        let vest_id = diver.give_starting_item(vest).unwrap();
        assert_eq!(
            diver.apply(Action::ToggleInstance(vest_id)),
            Outcome::Worn(vest)
        );
        assert_eq!(diver.apply(Action::Step(Direction::North)), Outcome::Moved);
        assert!(diver.swim_cost().unwrap() > 400);

        let mut old_diver = make(Wave::of_release("0.257.0").unwrap());
        old_diver.mobility.as_mut().unwrap().swimming = 0;
        old_diver.enable_combat().unwrap();
        let old_vest_id = old_diver.give_starting_item(vest).unwrap();
        assert_eq!(
            old_diver.apply(Action::ToggleInstance(old_vest_id)),
            Outcome::Worn(vest)
        );
        assert_eq!(
            old_diver.apply(Action::Step(Direction::West)),
            Outcome::Moved
        );
        assert_eq!(old_diver.swim_cost(), Some(400));

        // Pre-gate 0.257.0 keeps legacy behavior and loads oxygen: None saves.
        let mut old = make(Wave::of_release("0.257.0").unwrap());
        assert_eq!(old.apply(Action::Step(Direction::West)), Outcome::Moved);
        assert_eq!(old.oxygen(), None);
        assert_eq!(old.source_liquid(Point { x: 2, y: 1 }), Some(fresh));
        let snap = old.snapshot().unwrap();
        make(Wave::of_release("0.257.0").unwrap())
            .restore_snapshot(&snap, |_| unreachable!())
            .expect("legacy oxygen: None on concrete bed must still load");
    }
}
