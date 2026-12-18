//! Deterministic, single-actor actions. No input devices or wall clock are needed.

use anyhow::{ensure, Result};

use crate::{Cell, Direction, Distance, Map, Point};

/// src/calendar.h converts one turn to 100 movement points.
pub const MOVES_PER_TURN: u32 = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Step(Direction),
    Open(Direction),
    Close(Direction),
    Wait,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Moved,
    Opened,
    Closed,
    Waited,
    Blocked,
}

#[derive(Clone, Debug)]
pub struct World<'a> {
    map: Map<'a>,
    player: Point,
    elapsed_moves: u64,
    pub distance: Distance,
}

impl<'a> World<'a> {
    pub fn new(map: Map<'a>, player: Point) -> Result<Self> {
        ensure!(
            map.at(player).and_then(Cell::move_cost).is_some(),
            "invalid starting position {player:?}"
        );
        Ok(Self {
            map,
            player,
            elapsed_moves: 0,
            distance: Distance::default(),
        })
    }

    pub fn map(&self) -> &Map<'a> {
        &self.map
    }

    pub fn player(&self) -> Point {
        self.player
    }

    pub fn elapsed_moves(&self) -> u64 {
        self.elapsed_moves
    }

    /// Bumping a closed door opens it without also walking through. Failed actions cost nothing.
    pub fn apply(&mut self, action: Action) -> Outcome {
        let mut cost = MOVES_PER_TURN;
        let result = match action {
            Action::Wait => Outcome::Waited,
            Action::Step(direction) | Action::Open(direction) | Action::Close(direction) => {
                let Some(target) = self.player.neighbor(direction) else {
                    return Outcome::Blocked;
                };
                let step = self.map.step_cost(self.player, target, self.distance);
                match (action, step) {
                    (Action::Step(_), Some(moves)) => {
                        self.player = target;
                        cost = moves;
                        Outcome::Moved
                    }
                    (Action::Close(_), _) if self.map.change_door(target, false) => Outcome::Closed,
                    (Action::Step(_) | Action::Open(_), _)
                        if self.map.change_door(target, true) =>
                    {
                        Outcome::Opened
                    }
                    _ => return Outcome::Blocked,
                }
            }
        };
        self.elapsed_moves = self.elapsed_moves.saturating_add(u64::from(cost));
        result
    }
}
