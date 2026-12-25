//! Movement cost, limb impairment and time estimates for a survivor.

use super::{Action, Injuries, Load, Outcome, Survivor, World, MOVES_PER_TURN};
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
        self.adjusted_cost(
            base,
            diagonal,
            running,
            None,
            crate::MutationEffects::default(),
            0.0,
        )
    }

    fn adjusted_cost(
        self,
        base: u32,
        diagonal: bool,
        running: bool,
        injuries: Option<&Injuries>,
        traits: crate::MutationEffects,
        burden: f32,
    ) -> u32 {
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
        cost += burden;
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
            if let Some(m) = &mut self.mobility {
                m.posture = super::Posture::Standing;
            }
            self.running = true;
            self.stop_haul();
            Outcome::Running
        }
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
        let mut modifiers = self.mutation_effects();
        modifiers.movecost_modifier *= self.servo_rate(running) * self.wing_rate();
        self.map
            .catalog()
            .stamina_rules()
            .adjusted_cost(
                base,
                diagonal,
                running,
                self.injuries.as_ref(),
                modifiers,
                self.stride_burden(),
            )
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
        let terms = |loaded: u32| {
            #[allow(clippy::let_and_return)] // The lua feature adds a step.
            let speed = loaded
                .saturating_add_signed(self.lua_stats.map_or(0, |s| i32::from(s.speed_bonus)))
                .saturating_add_signed(self.native_bonus(|e| e.speed))
                .saturating_add_signed(self.current_bonuses().speed)
                .saturating_sub(self.combat_speed_penalty())
                .saturating_sub(u32::from(self.web_speed_penalty()))
                .saturating_sub(self.instrument_speed_penalty())
                .saturating_sub(pain + needs + self.exposure().map_or(0, |e| e.speed_penalty()));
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

    /// Omit a square from the search without changing terrain, supplies or
    /// monster movement. The player can always walk off the starting square.
    pub fn walking_route_avoiding(&self, to: Point, avoid: Option<Point>) -> Option<Route> {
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
        let find = |water: &[Point]| {
            self.map.route_with(
                self.player,
                to,
                self.distance,
                elapsed_at_speed(MOVES_PER_TURN, speed),
                avoid
                    .into_iter()
                    .chain(water.iter().copied())
                    .chain(self.ramps_in_the_way(to))
                    .chain(self.occupied_mounts().filter(|_| !doors))
                    .chain(
                        self.known_traps()
                            .map(|(p, _)| p)
                            .filter(|&p| self.trap_on_the_way(p)),
                    ),
                self.in_wave(crate::world::gates::W_LOCKS),
                |base, diagonal| elapsed_at_speed(self.movement_cost(base, diagonal, false), speed),
                (&decks, &|a, b| self.vehicle_wall(a, b)),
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
            find(&water).or_else(|| find(&[]))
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
