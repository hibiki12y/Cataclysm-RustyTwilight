//! What BN asks before a step: `game::prompt_dangerous_tile` and the
//! questions of `avatar_action::move`. The world only names the reason. The
//! client asks, and a step of a replay is never held back.
use super::contact::env_immune;
use crate::{
    world::{items::has_flag, vehicles::step_offset},
    Cell, DamageType, Direction, EdgeSquare, FieldKind, Monster, MonsterAttitude, Point, Trap,
    World,
};

/// Why BN asks before this step.
#[derive(Debug)]
pub enum StepWarning<'a> {
    /// The step hits a creature that would leave the survivor alone.
    Neutral,
    /// From dry land into deep water.
    Water,
    /// Everything on the square that can hurt, in the order of BN.
    Danger(Vec<StepDanger<'a>>),
}

#[derive(Debug)]
pub enum StepDanger<'a> {
    Field(FieldKind),
    Trap(&'a Trap),
    /// Rough or sharp ground.
    Ground(Cell<'a>),
}

impl<'a> World<'a> {
    /// None if the step needs no question or cannot happen. Only what the
    /// survivor knows counts, so that the question gives nothing away.
    pub fn step_warning(&self, dir: Direction) -> Option<StepWarning<'a>> {
        let to = self.player.neighbor(dir)?;
        let cell = self.map.at(to)?;
        if !self.steps_freely() || self.senses_enabled() && !self.can_see(to) {
            return None;
        }
        if self.fixed_friend(dir).is_some() {
            return None;
        }
        // A friend makes room, so its square is as good as empty.
        if let Some(there) = self
            .zombies
            .iter()
            .find(|m| m.position == to && m.hp > 0 && !self.befriended(m))
        {
            // Somebody who cannot be seen must not show in a question.
            let neutral = self.can_see_monster(there) && self.left_alone(there);
            return neutral.then_some(StepWarning::Neutral);
        }
        if self.npc_at(to).is_some() {
            return None;
        }
        // A closed door opens, and nobody stands on the other square yet.
        self.walk_cost(self.player, to)?;
        let afloat = self.vehicle_at(self.player).is_some();
        if self.deep(to) && self.vehicle_at(to).is_none() {
            return (afloat || !self.deep(self.player)).then_some(StepWarning::Water);
        }
        let mut dangers: Vec<_> = self.fresh_fields(to).map(StepDanger::Field).collect();
        if let Some(trap) = self.known_trap(to).filter(|_| self.trap_on_the_way(to)) {
            // From any pit into a plain one BN asks nothing (`pit_trap_helpers`).
            let inside = self.known_trap(self.player).is_some_and(|t| {
                matches!(t.id.as_str(), "tr_pit" | "tr_spike_pit" | "tr_glass_pit")
            });
            if !(inside && trap.id == "tr_pit") {
                dangers.push(StepDanger::Trap(trap));
            }
        }
        if !self.vehicle_mount_flag(to, "BOARDABLE") && self.hurts_to_step(to) {
            dangers.push(StepDanger::Ground(cell));
        }
        (!dangers.is_empty()).then_some(StepWarning::Danger(dangers))
    }

    /// The same for a square of the next area as the survivor sees it. A
    /// remembered square says nothing: what is there now is not known.
    pub fn edge_step_warning(&self, square: &EdgeSquare<'a>) -> Option<StepWarning<'a>> {
        let EdgeSquare::Shown {
            at, cell, objects, ..
        } = square
        else {
            return None;
        };
        let there = objects.monster_slot.and_then(|slot| {
            let dir = Direction::ALL.into_iter().find(|&dir| {
                let (dx, dy) = step_offset(dir);
                let Point { x, y } = self.player;
                [x as i16 + i16::from(dx), y as i16 + i16::from(dy)] == *at
            })?;
            let (id, _) = self.scenario_neighbor(dir)?;
            let area = self.zones.parked.get(&id)?;
            area.monsters.iter().find(|m| m.spawn_index == slot)
        });
        let friend = there.is_some_and(|m| self.befriended(m));
        if self.steps_freely() && there.is_some_and(|m| self.left_alone(m)) {
            return Some(StepWarning::Neutral);
        }
        if !self.steps_freely()
            || objects.monster.is_some() && !friend
            || objects.resident.is_some()
            || cell.move_cost().is_none()
        {
            return None;
        }
        let bare = objects.vehicle.is_none();
        if bare && has_flag(*cell, "DEEP_WATER") && has_flag(*cell, "SWIMMABLE") {
            let dry = self.vehicle_at(self.player).is_some() || !self.deep(self.player);
            return dry.then_some(StepWarning::Water);
        }
        let field = objects
            .field
            .filter(|&(kind, level)| self.fresh_field(kind, level));
        let mut dangers: Vec<_> = field
            .map(|(kind, _)| StepDanger::Field(kind))
            .into_iter()
            .collect();
        let trap = objects
            .trap
            .filter(|t| bare && !t.benign && t.action != "none");
        dangers.extend(trap.map(StepDanger::Trap));
        if bare && self.ground_hurts(*cell) {
            dangers.push(StepDanger::Ground(*cell));
        }
        (!dangers.is_empty()).then_some(StepWarning::Danger(dangers))
    }

    /// The open air that a step would lead to, where BN opens the menu of the
    /// ledge (`game::prompt_dangerous_tile`). None for a square out of sight.
    pub fn ledge_ahead(&self, dir: Direction) -> Option<Point> {
        let to = self.player.neighbor(dir)?;
        let free = self.steps_freely()
            && (!self.senses_enabled() || self.can_see(to))
            && self.vehicle_at(to).is_none()
            && self.npc_at(to).is_none()
            && !self.zombies.iter().any(|m| m.position == to && m.hp > 0);
        (free && self.is_ledge(to)).then_some(to)
    }

    /// A neighbor that BN calls neutral, unless the survivor struck it lately.
    fn left_alone(&self, m: &Monster<'_>) -> bool {
        m.timers.struck_until <= self.elapsed_moves
            && matches!(
                self.monster_attitude_at_distance(m, 1),
                MonsterAttitude::Ignore | MonsterAttitude::Flee
            )
    }

    /// Whether a key moves the survivor and not a vehicle, or a web first.
    fn steps_freely(&self) -> bool {
        self.boarded_vehicle().is_none()
            && self.rc_controller().is_none()
            && self.webbed() == 0
            && self.mount_webbed() == 0
            && !self.knocked_down()
    }

    /// Dangerous fields on a square of which the survivor's own has none.
    fn fresh_fields(&self, to: Point) -> impl Iterator<Item = FieldKind> + '_ {
        self.fields_at(to)
            .filter(|&(kind, level)| self.fresh_field(kind, level))
            .map(|(kind, _)| kind)
    }

    fn fresh_field(&self, kind: FieldKind, level: u8) -> bool {
        let rules = &self.map.catalog().climate.fields[&kind];
        let (mouth, eyes, _) = self.breathing_guard();
        let immune = self.immune_by_trait(kind)
            || env_immune(rules, mouth, eyes)
            || kind == FieldKind::Electricity && self.hazard_immune(DamageType::Electric);
        let harms = level > 0 && rules.dangerous.get(usize::from(level) - 1) == Some(&true);
        harms && !immune && self.field_at(self.player, kind) == 0
    }
}
