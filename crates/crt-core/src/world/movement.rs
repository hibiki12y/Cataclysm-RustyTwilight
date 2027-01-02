//! Movement cost, limb impairment and time estimates for a survivor.

mod scenario;

use super::{
    gates, items::has_flag, Action, Injuries, Load, Outcome, Survivor, World, MOVES_PER_TURN,
};
use crate::{Distance, Point, Route, StaminaRules};

/// Only the resolved rule is stored on the world. Replaying a route or
/// cloning a parked zone must not run a script or share mutable Lua globals.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LuaStats {
    scripts: u64,
    dexterity: u8,
    speed_bonus: i16,
}

/// What the body and the gear of a survivor do to each step.
struct Stride {
    traits: crate::MutationEffects,
    /// The factor of wheels on a flat road, and on any other ground.
    road: f32,
    rough: f32,
    burden: f32,
}

impl Default for Stride {
    fn default() -> Self {
        Self {
            traits: crate::MutationEffects::default(),
            road: 1.,
            rough: 1.,
            burden: 0.,
        }
    }
}

impl Stride {
    fn apply_gear(&mut self, wears: impl Fn(&str) -> bool) {
        let pace = &mut self.traits.movecost_modifier;
        if wears("SLOWS_MOVEMENT") {
            *pace *= 1.1;
        }
        for (flag, road, rough) in [
            ("ROLLER_INLINE", 0.5, 1.5),
            ("ROLLER_QUAD", 0.7, 1.3),
            ("ROLLER_ONE", 0.85, 1.1),
        ] {
            if wears(flag) {
                self.road *= road;
                self.rough *= rough;
            }
        }
    }
}

pub(super) fn elapsed_at_speed(moves: u32, speed: u32) -> u32 {
    if speed == MOVES_PER_TURN {
        return moves;
    }
    let elapsed = (u64::from(moves) * u64::from(MOVES_PER_TURN)).div_ceil(u64::from(speed));
    u32::try_from(elapsed).unwrap_or(u32::MAX)
}

impl StaminaRules {
    /// Character::run_cost takes map::combined_movecost as its base. BN normalizes
    /// a diagonal with the rounded float 0.7071f, then rescales it using double
    /// precision and stores it back into a float. For example, 142 becomes 141.
    pub fn move_cost(self, base: u32, diagonal: bool, running: bool) -> u32 {
        self.adjusted_cost(base, diagonal, running, None, &Stride::default(), false)
    }

    fn adjusted_cost(
        self,
        base: u32,
        diagonal: bool,
        running: bool,
        injuries: Option<&Injuries>,
        stride: &Stride,
        road: bool,
    ) -> u32 {
        let traits = &stride.traits;
        let mut cost = base as f32;
        if diagonal {
            cost *= 7071.0 / 10_000.0;
        }
        let flat = cost < 105.;
        if cost > 100. {
            cost = (cost * traits.movecost_obstacle_modifier).max(100.);
        }
        if let Some(wounds) = injuries {
            cost = wounds.adjust_legs(cost);
        }
        cost *= traits.movecost_modifier;
        if flat {
            cost *= traits.movecost_flatground_modifier;
        }
        cost *= if flat && road {
            stride.road
        } else {
            stride.rough
        };
        cost += stride.burden;
        if running {
            cost /= 2.0;
        }
        cost = cost.max(self.min_move_cost.max(1) as f32);
        if diagonal {
            cost = (f64::from(cost) * std::f64::consts::SQRT_2) as f32;
        }
        cost as u32
    }
}

impl Survivor {
    /// Character::can_run requires more than a tenth of maximum stamina.
    pub fn can_run(self, maximum: u32) -> bool {
        u64::from(self.stamina) * 10 > u64::from(maximum)
    }

    pub fn walk_cost(self, moves: u32, rules: StaminaRules) -> u32 {
        self.move_burn(moves, rules, false)
    }

    /// Character::burn_move_stamina takes the actual moves spent. A run consumes
    /// seven times the base rate with a further 2× modifier for double speed.
    pub fn move_burn(self, moves: u32, rules: StaminaRules, running: bool) -> u32 {
        self.loaded_move_burn(moves, rules, running, Load::default())
    }

    /// Overburden adds to the base rate before applying the running multiplier.
    pub fn loaded_move_burn(
        self,
        moves: u32,
        rules: StaminaRules,
        running: bool,
        load: Load,
    ) -> u32 {
        let mut rate = f64::from(rules.walk_burn) + f64::from(load.overburden_percent());
        let mut modifier = (self.stamina_ratio(rules.maximum) + 1.0) / 2.0;
        if running {
            rate *= 7.0;
            modifier *= 2.0;
        }
        (f64::from(moves) * rate / 100.0 * f64::from(modifier)) as u32
    }
}

impl World<'_> {
    /// Run the selected stat hooks once against the actual initial survivor.
    /// Errors are atomic. The loaded catalog fixes dexterity for a campaign.
    #[cfg(feature = "lua")]
    pub fn enable_lua(&mut self, runtime: &crate::mods::LuaRuntime) -> anyhow::Result<()> {
        self.attach_lua(runtime, false)
    }

    /// Attach Lua scripts for a world that is about to call
    /// `restore_snapshot`, without firing new-character starting-trait
    /// callbacks before the saved state is restored.
    #[cfg(feature = "lua")]
    pub fn enable_lua_for_restore(
        &mut self,
        runtime: &crate::mods::LuaRuntime,
    ) -> anyhow::Result<()> {
        self.attach_lua(runtime, true)
    }

    #[cfg(feature = "lua")]
    fn attach_lua(
        &mut self,
        runtime: &crate::mods::LuaRuntime,
        restoring: bool,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.elapsed_moves == 0 && self.lua_stats.is_none(),
            "Lua requires an unmodified start"
        );
        anyhow::ensure!(
            self.map.catalog().mod_hash() == Some(runtime.catalog_hash()),
            "Lua belongs to a different mod plan"
        );
        let dexterity = self
            .survivor
            .ok_or_else(|| anyhow::anyhow!("Lua stats require a survivor"))?
            .dexterity;
        let speed_bonus = runtime.speed_bonus_in(
            dexterity,
            self.in_wave(crate::world::gates::LUA_HOOK_BUS_REGISTRY),
        )?;
        self.start_lua_session(runtime, restoring)?;
        self.lua_stats = Some(LuaStats {
            scripts: runtime.hash(),
            dexterity,
            speed_bonus,
        });
        Ok(())
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn can_run(&self) -> bool {
        (!self.is_riding() || self.piloting_mech())
            && !self.knocked_down()
            && self.webbed() == 0
            && !self.mutation_powered("SHELL2")
            && self.survivor.is_some_and(|s| s.can_run(self.stamina_max()))
            && self.injuries.as_ref().map_or(true, Injuries::can_run)
    }

    /// True only when the previous step ended a run automatically.
    pub fn stopped_running(&self) -> bool {
        self.stopped_running
    }

    pub(super) fn toggle_run(&mut self) -> Outcome {
        if self.boarded_vehicle().is_some()
            || self.webbed() > 0
            || self.is_riding() && !self.piloting_mech()
        {
            return Outcome::Blocked;
        }
        if self.running {
            self.running = false;
            Outcome::Walking
        } else if self.survivor.is_none() {
            Outcome::Blocked
        } else if !self.can_run() {
            Outcome::TooTired
        } else {
            let before = self.posture();
            if let Some(m) = &mut self.mobility {
                m.posture = super::Posture::Standing;
            }
            self.running = true;
            self.stop_haul();
            self.charge_posture(before, super::Posture::Standing);
            Outcome::Running
        }
    }

    /// The traits, implants, worn gear and burden of the survivor.
    fn stride(&self, running: bool) -> Stride {
        let mut stride = Stride {
            traits: self.mutation_effects(),
            burden: self.stride_burden(),
            ..Stride::default()
        };
        let pace = &mut stride.traits.movecost_modifier;
        *pace *= self.servo_rate(running) * self.wing_rate();
        if self.in_wave(gates::SM_SWIM_GEAR) && self.wears_flag("FIN") {
            *pace *= 1.5;
        }
        if self.in_wave(gates::SM_STRIDE_GEAR) {
            stride.apply_gear(|flag| self.wears_flag(flag));
        }
        stride
    }

    /// BN `Character::run_cost` footwear, `SLOWS_MOVEMENT`, `FIN`, and `ROLLER_*`
    /// modifiers for a resident, gated on `gates::NPC_STRIDE_GEAR`.
    fn resident_stride(&self, id: u32) -> Stride {
        let mut stride = Stride::default();
        if !self.in_wave(gates::NPC_STRIDE_GEAR) {
            return stride;
        }
        if self.resident_wears_flag(id, "FIN") {
            stride.traits.movecost_modifier *= 1.5;
        }
        stride.apply_gear(|flag| self.resident_wears_flag(id, flag));
        let (mut feet, mut legs) = (0_u32, 0_u32);
        if let Some(gear) = self.npc(id).and_then(|npc| npc.gear.as_ref()) {
            for &worn in &gear.worn {
                let Some(kind) = self.cargo_item(worn).map(|it| it.kind) else {
                    continue;
                };
                let Some(armor) = self.armor_stats(kind) else {
                    continue;
                };
                let sewn = self.clothing_mod_stats(worn).encumbrance.round() as i32;
                let adjust = |base: u32| {
                    if base == 0 {
                        0
                    } else {
                        base.saturating_add_signed(sewn)
                    }
                };
                let whole = u32::from(armor.encumbrance);
                for side in [crate::Side::Left, crate::Side::Right] {
                    if armor.covers_foot(side) || armor.suit_contact[1] {
                        let base = if armor.is_split() {
                            armor.encumbrance_foot(side)
                        } else {
                            whole
                        };
                        feet = feet.saturating_add(adjust(base));
                    }
                }
                for part in [crate::BodyPart::LegL, crate::BodyPart::LegR] {
                    legs = legs.saturating_add(adjust(armor.encumbrance_on(part)));
                }
            }
        }
        stride.burden = (feet as f32 * 2.5 + legs as f32 * 1.5) / 10.0;
        stride
    }

    pub(in crate::world) fn resident_pricer(
        &self,
        id: u32,
    ) -> impl Fn(u32, bool, bool) -> u32 + '_ {
        let active = self.in_wave(gates::NPC_STRIDE_GEAR);
        let circular = self.distance == Distance::Circular;
        let rules = self.map.catalog().stamina_rules();
        let stride = self.resident_stride(id);
        move |base: u32, diagonal: bool, road: bool| {
            if active {
                rules.adjusted_cost(base, diagonal && circular, false, None, &stride, road)
            } else {
                base
            }
        }
    }

    /// The step cost of a resident leaving `from` toward `to`, including
    /// footwear and roller gear under `gates::NPC_STRIDE_GEAR`.
    pub(in crate::world) fn resident_step_cost(
        &self,
        id: u32,
        from: Point,
        to: Point,
    ) -> Option<u32> {
        let doors = self.in_wave(gates::VEH_ACCESS_DOORS);
        let base = if doors {
            self.walk_cost(from, to)?
        } else {
            self.map.step_cost(from, to, self.distance)?
        };
        if !self.in_wave(gates::NPC_STRIDE_GEAR) {
            return Some(base);
        }
        let diagonal = self.distance == Distance::Circular && from.x != to.x && from.y != to.y;
        let road = self.map.at(from).is_some_and(|c| has_flag(c, "ROAD"));
        Some(self.map.catalog().stamina_rules().adjusted_cost(
            base,
            diagonal,
            false,
            None,
            &self.resident_stride(id),
            road,
        ))
    }

    /// Raw movement points for the current legs, before speed affects elapsed time.
    pub fn movement_cost(&self, base: u32, diagonal: bool, running: bool) -> u32 {
        if let Some(cost) = self.riding_cost(base) {
            return cost;
        }
        if self.survivor.is_none() {
            return base;
        }
        let diagonal = diagonal && self.distance == Distance::Circular;
        // BN asks for a road on the square that the step leaves.
        let road = self
            .map
            .at(self.player)
            .is_some_and(|c| has_flag(c, "ROAD"));
        let cost = self.map.catalog().stamina_rules().adjusted_cost(
            base,
            diagonal,
            running,
            self.injuries.as_ref(),
            &self.stride(running),
            road,
        );
        self.relic_move_cost(cost)
            .saturating_mul(self.posture().cost())
    }

    /// Moves credited each second before load, health or environmental effects.
    pub fn base_speed(&self) -> u32 {
        self.base_speed.map_or(MOVES_PER_TURN, u32::from)
    }

    /// BN subtracts load and pain penalties from the same speed bonus.
    pub fn speed(&self) -> u32 {
        self.speed_with_load(self.load())
    }

    pub(super) fn speed_with_load(&self, load: Load) -> u32 {
        // Character::get_speed credits the rider at the animal's speed.
        if let Some(speed) = self.riding_speed() {
            return u32::from(speed.max(1));
        }
        let pain = Injuries::penalty_at(self.perceived_pain());
        let needs = self.needs().map_or(0, super::Needs::speed_penalty);
        let base = self.base_speed();
        // Keep the original load calculation for legacy worlds. On a
        // native base, take the weight penalty from that base exactly once.
        let loaded = if self.base_speed.is_some() {
            base.saturating_sub(load.speed_penalty())
        } else {
            load.speed()
        };
        let (rad_speed, exposure) = if self.in_wave(gates::SM_RADIATION_SPEED) {
            (
                self.radiation_stat_mods().speed,
                self.exposure()
                    .map_or(0, |e| e.speed_penalty_without_radiation()),
            )
        } else {
            (0, self.exposure().map_or(0, |e| e.speed_penalty()))
        };
        let terms = |loaded: u32| {
            #[allow(clippy::let_and_return)] // The lua feature adds a step.
            let speed = loaded
                .saturating_add_signed(self.lua_stats.map_or(0, |s| i32::from(s.speed_bonus)))
                .saturating_add_signed(self.native_bonus(|e| e.speed))
                .saturating_add_signed(self.current_bonuses().speed)
                .saturating_add_signed(rad_speed)
                .saturating_sub(self.combat_speed_penalty())
                .saturating_sub(u32::from(self.web_speed_penalty()))
                .saturating_sub(self.instrument_speed_penalty())
                .saturating_sub(pain + needs + exposure);
            #[cfg(feature = "lua")]
            let speed = speed
                .saturating_add(u32::from(self.rpg_bonus(4)))
                .saturating_sub(if self.damaged_soul_remaining() > 0 {
                    25
                } else {
                    0
                });
            speed
        };
        let speed = terms(loaded);
        let bonus = self
            .installed_bionics()
            .map(|(b, _)| b.speed_bonus)
            .sum::<f32>();
        let floor = ((base + 2) / 4).max(1);
        // The same terms far above zero, where none of them can be cut off.
        let signed = || {
            const OFFSET: u32 = 1 << 30;
            let whole = if self.base_speed.is_some() {
                base
            } else {
                crate::MOVES_PER_TURN
            };
            let start = (OFFSET + whole).saturating_sub(load.speed_penalty());
            i64::from(terms(start)) - i64::from(OFFSET)
        };
        let factor = self.mutation_effects().speed_modifier;
        let speed = self.relic_speed(speed, signed, factor, floor);
        let scaled = speed as f32 * self.mutation_effects().speed_modifier * (1. + bonus);
        // Creature::get_speed rounds both the multiplier and its quarter-base
        // floor. Legacy saves keep their original multiplier truncation.
        let speed = if self.base_speed.is_some() {
            scaled.round()
        } else {
            scaled
        };
        (speed as u32)
            .saturating_add_signed(self.spell_bonus(|r| r.speed))
            .max(floor)
    }

    /// Preview the time for an action with the current load and pain.
    pub fn elapsed_cost(&self, moves: u32) -> u32 {
        elapsed_at_speed(moves, self.speed())
    }

    /// Plan a walk at the current speed, then price the selected path with
    /// automatic pickups. To estimate running time, replay on a navigation copy.
    pub fn walking_route(&self, to: Point) -> Option<Route> {
        self.walking_route_avoiding(to, None)
    }

    /// Precompute all loop-invariant modifiers of [`Self::movement_cost`] so
    /// A* edge relaxation pays only per-edge arithmetic. The last argument
    /// says whether the step leaves a road.
    fn movement_pricer(&self, running: bool, speed: u32) -> impl Fn(u32, bool, bool) -> u32 + '_ {
        let riding = self.riding_cost_params();
        let has_survivor = self.survivor.is_some();
        let circular = self.distance == Distance::Circular;
        let rules = self.map.catalog().stamina_rules();
        let injuries = self.injuries.as_ref();
        let stride = if riding.is_none() && has_survivor {
            self.stride(running)
        } else {
            Stride::default()
        };
        let posture = self.posture().cost();
        move |base: u32, diagonal: bool, road: bool| {
            let moves = if let Some((excess, mount_speed)) = riding {
                Self::riding_moves(base, excess, mount_speed)
            } else if !has_survivor {
                base
            } else {
                rules
                    .adjusted_cost(base, diagonal && circular, running, injuries, &stride, road)
                    .saturating_mul(posture)
            };
            elapsed_at_speed(moves, speed)
        }
    }

    /// Omit a square from the search without changing terrain, supplies or
    /// monster movement. The player can always walk off the starting square.
    pub fn walking_route_avoiding(&self, to: Point, avoid: Option<Point>) -> Option<Route> {
        /// Deterministic upper bound on expanded A* states per search pass,
        /// larger than every generated single-level map (up to 240×240 = 57,600)
        /// while bounding pathological or unreachable searches.
        const MAX_EXPANSIONS: usize = 65_536;

        if self.webbed() > 0 || self.mount_webbed() > 0 || self.knocked_down() {
            return None;
        }
        let load = self.load();
        let speed = self.speed_with_load(load);
        if self.boarded_vehicle().is_some() || self.mutation_powered("SHELL2") {
            return None;
        }
        let doors = self.in_wave(crate::world::gates::VEH_ACCESS_DOORS);
        let decks = self.vehicle_decks(crate::world::vehicles::Walker::Player);
        let open_cost = elapsed_at_speed(MOVES_PER_TURN, speed);
        let latches = self.in_wave(crate::world::gates::W_LOCKS);
        let adjust = self.movement_pricer(false, speed);
        let static_avoid: Vec<Point> = avoid
            .into_iter()
            .chain(self.ramps_in_the_way(to))
            .chain(self.occupied_mounts().filter(|_| !doors))
            .chain(
                self.known_traps()
                    .map(|(p, _)| p)
                    .filter(|&p| self.trap_on_the_way(p)),
            )
            .collect();
        let map_cells = usize::from(self.map.width()) * usize::from(self.map.height());
        let budget = Some(map_cells.saturating_mul(2).min(MAX_EXPANSIONS));
        let leave_obstacle = self.on_exhumed_grave(self.active_zone(), &self.map, self.player)
            || self.between_bars(&self.map, self.player);
        let find = |water: &[Point]| {
            self.map.route_with_budget(
                self.player,
                to,
                self.distance,
                open_cost,
                static_avoid.iter().copied().chain(water.iter().copied()),
                latches,
                &adjust,
                (&decks, &|a, b| self.vehicle_wall(a, b)),
                budget,
                leave_obstacle,
            )
        };
        // A chase or a wet clothing penalty can exhaust the breath
        // budget of a sinking swimmer before the next dry square.
        // Still allow a water destination and unavoidable crossings.
        let mut route = if self.thermoregulation_enabled()
            && !self.deep(to)
            && self.swim_cost().is_some_and(|cost| cost >= 500)
            && !self.has_mutation("GILLS")
            && !self.has_mutation("GILLS_CEPH")
        {
            let water: Vec<_> = (0..self.map.height())
                .flat_map(|y| (0..self.map.width()).map(move |x| Point { x, y }))
                .filter(|p| self.deep(*p))
                .collect();
            if water.is_empty() {
                find(&[])
            } else {
                find(&water).or_else(|| find(&[]))
            }
        } else {
            find(&[])
        }?;
        if self.is_riding() {
            if let Some(charge) = self.mech_charge() {
                let steps = charge.div_ceil(self.mech_step_cost());
                if route.steps.len() > steps as usize {
                    return None;
                }
            }
            let mut p = self.player;
            for dir in &route.steps {
                let from = p;
                p = p.neighbor(*dir)?;
                if !self.mount_will_move_from(from, p) || !self.can_ride_to(p) {
                    return None;
                }
            }
        }
        if self.hp > 0
            && (self.pickups_can_slow(load)
                || self.mobility_enabled()
                    // A door consumes a step without moving. Let the
                    // simulation open it before pricing the rest.
                    && route.squares.iter().any(|&p| self.map.standing_cost(p).is_none() || self.deep(p))
                || doors && route.squares.iter().any(|&p| self.vehicle_at(p).is_some())
                || self.injuries.as_ref().is_some_and(Injuries::has_effects)
                || self.hauling())
        {
            let mut trial = self.navigation_copy();
            trial.running = false;
            for &step in &route.steps {
                trial.apply(Action::Step(step));
                if trial.hp() == 0 {
                    return None;
                }
            }
            route.moves = trial.elapsed_moves() - self.elapsed_moves();
        }
        Some(route)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::data,
        overmap::{Frontier, Overmap, RegionCoord, Site},
        Calendar, Direction, Posture, Wave,
    };

    /// What: hoisted `movement_pricer` matches `movement_cost` bit-for-bit across
    /// stances, speeds, and leg encumbrance, and Evac Shelter routes to East and
    /// South exits (both normal and sinking-swimmer across the river) stay fast.
    /// Why: guards `[LPB-01]` against A* edge-pricing regressions and river hangs.
    /// How: compares pricer output across a parameter grid, then plans East/South
    /// routes on Dusk Valley seed 42 before and after overloading into sinking load.
    #[test]
    fn movement_pricer_matches_movement_cost_and_evac_routes_stay_fast() {
        let catalog = data();
        let region = Overmap::new(42);
        let shelter = region.landmark(Site::Shelter).expect("evac shelter");
        let mut world = World::new(region.generate_layered(catalog).unwrap(), shelter).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(catalog)).unwrap();
        world.enable_injuries().unwrap();
        world.enable_mobility(0).unwrap();
        world.enable_needs().unwrap();
        let calendar = Calendar::default();
        world.enable_settlement(calendar).unwrap();
        world.enable_senses(calendar).unwrap();
        world.enable_environment(calendar, 42).unwrap();

        // The anvil below needs a survivor whose game has not started.
        for posture in [Posture::Standing, Posture::Crouching, Posture::Prone] {
            world.start_in_posture(posture);
            for running in [false, true] {
                for speed in [50u32, 100, 125] {
                    let pricer = world.movement_pricer(running, speed);
                    for base in [100u32, 141, 200, 350] {
                        for diagonal in [false, true] {
                            let want = elapsed_at_speed(
                                world.movement_cost(base, diagonal, running),
                                speed,
                            );
                            assert_eq!(
                                pricer(base, diagonal, false),
                                want,
                                "mismatch for posture={posture:?} running={running} speed={speed} base={base} diag={diagonal}"
                            );
                        }
                    }
                }
            }
        }
        world.start_in_posture(Posture::Standing);

        let frontier = Frontier::new(42);
        let east = frontier
            .exit(RegionCoord::VALLEY, world.map(), Direction::East)
            .expect("east exit");
        let south = frontier
            .exit(RegionCoord::VALLEY, world.map(), Direction::South)
            .expect("south exit");

        let t0 = std::time::Instant::now();
        let east_route = world.walking_route(east).expect("east exit reachable");
        let south_route = world.walking_route(south).expect("south exit reachable");
        let normal_ms = t0.elapsed().as_millis();
        assert!(!east_route.steps.is_empty() && !south_route.steps.is_empty());
        assert!(
            normal_ms < 1_000,
            "Evac Shelter East+South routing regressed to {normal_ms} ms"
        );

        // Overload survivor past sinking threshold (swim_cost >= 500) so avoid_water
        // triggers both the dry search and deep-water river crossing check.
        let anvil = catalog.item_kind("anvil").expect("anvil item");
        world.give_starting_item(anvil).unwrap();
        assert!(
            world.swim_cost().is_some_and(|c| c >= 500),
            "expected sinking swim_cost >= 500, got {:?}",
            world.swim_cost()
        );
        let t1 = std::time::Instant::now();
        let _heavy_east = world.walking_route(east).expect("heavy east reachable");
        let _heavy_south = world.walking_route(south);
        let heavy_ms = t1.elapsed().as_millis();
        assert!(
            heavy_ms < 1_000,
            "Sinking-swimmer Evac Shelter East+South routing regressed to {heavy_ms} ms"
        );
    }

    /// What: verifies `NPC_STRIDE_GEAR` applies BN `Character::run_cost`
    /// footwear encumbrance, `SLOWS_MOVEMENT`, and `ROLLER_*` modifiers on road
    /// and rough ground for NPCs in Wave 23, while keeping `0.229.0` unchanged.
    /// Why: matches BN `src/npc.cpp:3137` / `src/character.cpp:12153-12190`.
    /// How: spawns a resident wearing real `data/json` skates/suit/sneakers on
    /// road (`t_floor`) and rough (`t_grass`) maps across `0.229.0` and `Wave::CURRENT`.
    #[test]
    fn npc_stride_gear_matches_bn_in_wave_17_only() {
        let catalog = data();
        let make = |wave: Wave, terrain: &str, item: &str| {
            let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
                "rows": [".....", ".....", "....."],
                "fill_ter": terrain,
            }))
            .unwrap();
            let mut w = World::new(spec.build(catalog).unwrap(), Point { x: 0, y: 1 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(catalog)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_needs().unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w.enable_community(catalog.community_catalog().unwrap())
                .unwrap();
            let id = w
                .spawn_npc("survivor_camper", Point { x: 2, y: 1 })
                .unwrap();
            let gear = w.place_single_by_id(Point { x: 3, y: 1 }, item).unwrap();
            w.shelve_upright(gear);
            w.npc_mut(id).gear.get_or_insert_with(Default::default).worn = vec![gear];
            (w, id)
        };
        let old = Wave::of_release("0.229.0").unwrap();
        let from = Point { x: 2, y: 1 };
        let to = Point { x: 3, y: 1 };
        for (item, road_delta, rough_delta) in [
            ("roller_blades", -50_i64, 50_i64),
            ("rollerskates", -30, 30),
            ("roller_shoes_on", -15, 10),
            ("stillsuit", 10, 10),
            ("sneakers", 0, 0),
        ] {
            for (terrain, delta) in [("t_pavement", road_delta), ("t_grass", rough_delta)] {
                let (w_old, id_old) = make(old, terrain, item);
                let (w_new, id_new) = make(Wave::CURRENT, terrain, item);
                let base = w_old.walk_cost(from, to).unwrap();
                assert_eq!(w_old.resident_step_cost(id_old, from, to), Some(base));
                let cur = w_new.resident_step_cost(id_new, from, to).unwrap();
                // Player wearing the exact same item on the same terrain must match.
                let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
                    "rows": [".....", ".....", "....."],
                    "fill_ter": terrain,
                }))
                .unwrap();
                let mut wp = World::new(spec.build(catalog).unwrap(), from).unwrap();
                wp.enable_wave(Wave::CURRENT).unwrap();
                wp.set_survivor(Survivor::new(catalog)).unwrap();
                wp.enable_injuries().unwrap();
                wp.enable_combat().unwrap();
                wp.enable_needs().unwrap();
                let p_item = wp
                    .give_starting_item(catalog.item_kind(item).unwrap())
                    .unwrap();
                let worn = wp.apply(Action::ToggleInstance(p_item));
                assert!(matches!(worn, Outcome::Worn(_)), "{item}: {worn:?}");
                let expected = wp.movement_cost(base, false, false);
                assert_eq!(
                    cur, expected,
                    "{item} on {terrain}: npc={cur} player={expected} base={base}"
                );
                // Confirm directional delta relative to base (road_delta/rough_delta + encumbrance).
                let diff = i64::from(cur) - i64::from(base);
                assert!(
                    if delta < 0 {
                        diff < 0
                    } else if delta > 0 {
                        diff > 0
                    } else {
                        diff >= 0
                    },
                    "{item} on {terrain}: diff={diff} delta={delta} cur={cur} base={base}"
                );
            }
        }
    }
}
