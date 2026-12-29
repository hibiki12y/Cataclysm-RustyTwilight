//! What BN asks before a step: `game::prompt_dangerous_tile` and the
//! questions of `avatar_action::move`. The world only names the reason. The
//! client asks, and a step of a replay is never held back.
use super::contact::env_immune;
use crate::{DamageType, Direction, FieldKind, MonsterAttitude, Point, Trap, World};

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
    /// Rough or sharp ground on this square.
    Ground(Point),
}

impl<'a> World<'a> {
    /// None if the step needs no question or cannot happen. Only what the
    /// survivor knows counts, so that the question gives nothing away.
    pub fn step_warning(&self, dir: Direction) -> Option<StepWarning<'a>> {
        let to = self.player.neighbor(dir)?;
        self.map.at(to)?;
        if self.boarded_vehicle().is_some()
            || self.rc_controller().is_some()
            || self.webbed() > 0
            || self.mount_webbed() > 0
            || self.knocked_down()
            || self.senses_enabled() && !self.can_see(to)
        {
            return None;
        }
        if let Some(there) = self.zombies.iter().find(|m| m.position == to && m.hp > 0) {
            // Somebody who cannot be seen must not show in a question.
            let neutral = self.can_see_monster(there)
                && there.timers.struck_until <= self.elapsed_moves
                && matches!(
                    there.attitude(self.player),
                    MonsterAttitude::Ignore | MonsterAttitude::Flee
                );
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
            dangers.push(StepDanger::Ground(to));
        }
        (!dangers.is_empty()).then_some(StepWarning::Danger(dangers))
    }

    /// Dangerous fields on a square of which the survivor's own has none.
    fn fresh_fields(&self, to: Point) -> impl Iterator<Item = FieldKind> + '_ {
        self.fields_at(to).filter_map(|(kind, level)| {
            let rules = &self.map.catalog().climate.fields[&kind];
            let (mouth, eyes, _) = self.breathing_guard();
            let immune = self.immune_by_trait(kind)
                || env_immune(rules, mouth, eyes)
                || kind == FieldKind::Electricity && self.hazard_immune(DamageType::Electric);
            let harms = level > 0 && rules.dangerous.get(usize::from(level) - 1) == Some(&true);
            (harms && !immune && self.field_at(self.player, kind) == 0).then_some(kind)
        })
    }
}
