//! Movement of a survivor with two healthy legs.

use super::{Action, Load, Outcome, Survivor, World, MOVES_PER_TURN};
use crate::{Distance, Point, Route, StaminaRules};

impl StaminaRules {
    /// Character::run_cost takes map::combined_movecost as its base. BN normalizes
    /// a diagonal with the rounded float 0.7071f, then rescales it using double
    /// precision and stores it back into a float. For example, 142 becomes 141.
    pub fn move_cost(self, base: u32, diagonal: bool, running: bool) -> u32 {
        let mut cost = base as f32;
        if diagonal {
            cost *= 7071.0 / 10_000.0;
        }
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
    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn can_run(&self) -> bool {
        self.survivor.is_some_and(|s| s.can_run(self.stamina_max()))
    }

    /// True only when the previous step ended a run automatically.
    pub fn stopped_running(&self) -> bool {
        self.stopped_running
    }

    pub(super) fn toggle_run(&mut self) -> Outcome {
        if self.running {
            self.running = false;
            Outcome::Walking
        } else if self.survivor.is_none() {
            Outcome::Blocked
        } else if !self.can_run() {
            Outcome::TooTired
        } else {
            self.running = true;
            Outcome::Running
        }
    }

    pub(super) fn adjust_step(&self, base: u32, diagonal: bool, running: bool) -> u32 {
        if self.survivor.is_none() {
            return base;
        }
        let diagonal = diagonal && self.distance == Distance::Circular;
        self.map
            .catalog()
            .stamina_rules()
            .move_cost(base, diagonal, running)
    }

    /// Plan a walk at the current speed, then price the selected path with
    /// automatic pickups. To estimate running time, replay on a navigation copy.
    pub fn walking_route(&self, to: Point) -> Option<Route> {
        self.walking_route_avoiding(to, None)
    }

    /// Omit a square from the search without changing terrain, supplies or
    /// monster movement. The player can always walk off the starting square.
    pub fn walking_route_avoiding(&self, to: Point, avoid: Option<Point>) -> Option<Route> {
        let load = self.load();
        let mut route = self.map.route_with(
            self.player,
            to,
            self.distance,
            load.elapsed(MOVES_PER_TURN),
            avoid,
            |base, diagonal| load.elapsed(self.adjust_step(base, diagonal, false)),
        )?;
        if self.hp > 0 && self.pickups_can_slow(load) {
            let mut trial = self.navigation_copy();
            trial.running = false;
            for &step in &route.steps {
                trial.apply(Action::Step(step));
            }
            route.moves = trial.elapsed_moves() - self.elapsed_moves();
        }
        Some(route)
    }
}
