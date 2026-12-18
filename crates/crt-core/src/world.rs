//! Player actions and deterministic, speed-based monster turns.

mod chase;
mod items;

use anyhow::{ensure, Context, Result};
pub use items::Item;

use crate::{random::Random, Cell, Direction, Distance, Map, Point, ZombieKind, ZombieStats};

/// src/calendar.h converts one turn to 100 movement points.
pub const MOVES_PER_TURN: u32 = 100;
pub const PLAYER_MAX_HP: u16 = 100;
pub const PLAYER_DAMAGE: u16 = 40;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Step(Direction),
    Open(Direction),
    Close(Direction),
    Wait,
    Bandage,
    ToggleGear(Item),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Moved,
    Opened,
    Closed,
    Waited,
    Blocked,
    Hit,
    Killed,
    Bandaged,
    FullHealth,
    NoBandage,
    Wielded(Item),
    Stowed(Item),
    Worn(Item),
    Removed(Item),
    MissingGear(Item),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Zombie {
    pub kind: ZombieKind,
    pub position: Point,
    pub hp: u16,
    stats: ZombieStats,
    // Hundredths of a move. Keep fractional credit across diagonal and slow player actions.
    credit: u64,
    last_seen: Option<(Point, u64)>,
}

#[derive(Clone, Debug)]
pub struct World<'a> {
    map: Map<'a>,
    player: Point,
    elapsed_moves: u64,
    pub distance: Distance,
    zombies: Vec<Zombie>,
    hp: u16,
    kills: u32,
    damage_taken: u16,
    blocked_damage: u16,
    damage_dealt: u16,
    last_target: Option<ZombieKind>,
    items: items::Items,
    last_pickups: Vec<(Item, u16)>,
    healed: u16,
    combat: Random,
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
            zombies: Vec::new(),
            hp: PLAYER_MAX_HP,
            kills: 0,
            damage_taken: 0,
            blocked_damage: 0,
            damage_dealt: 0,
            last_target: None,
            items: items::Items::default(),
            last_pickups: Vec::new(),
            healed: 0,
            combat: Random(0),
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

    pub fn hp(&self) -> u16 {
        self.hp
    }

    pub fn kills(&self) -> u32 {
        self.kills
    }

    /// Actual health lost during the last player action, summed across attackers.
    pub fn damage_taken(&self) -> u16 {
        self.damage_taken
    }

    /// Damage stopped by armor across all hits during the last action.
    pub fn blocked_damage(&self) -> u16 {
        self.blocked_damage
    }

    /// Actual damage dealt by the player's last strike, excluding overkill.
    pub fn damage_dealt(&self) -> u16 {
        self.damage_dealt
    }

    /// The enemy struck on this action, including one removed by a killing blow.
    pub fn last_target(&self) -> Option<ZombieKind> {
        self.last_target
    }

    /// Living enemies in their deterministic turn order.
    pub fn zombies(&self) -> &[Zombie] {
        &self.zombies
    }

    /// Combat randomness is independent of terrain generation and the order of visits.
    pub fn seed_combat(&mut self, seed: u64) {
        self.combat = Random(seed);
    }

    pub fn spawn_zombie(&mut self, position: Point, stats: ZombieStats) -> Result<()> {
        self.spawn(position, ZombieKind::Basic, stats)
    }

    /// Spawn the selected monster with the map catalog's combat stats.
    pub fn spawn_enemy(&mut self, position: Point, kind: ZombieKind) -> Result<()> {
        let stats = self
            .map
            .catalog()
            .zombie_stats(kind)
            .with_context(|| format!("missing {} definition", kind.id()))?;
        self.spawn(position, kind, stats)
    }

    fn spawn(&mut self, position: Point, kind: ZombieKind, stats: ZombieStats) -> Result<()> {
        stats.validate()?;
        ensure!(
            self.map.at(position).and_then(Cell::move_cost).is_some(),
            "invalid zombie position {position:?}"
        );
        ensure!(
            self.player != position && self.zombies.iter().all(|z| z.position != position),
            "occupied zombie position {position:?}"
        );
        self.zombies.push(Zombie {
            kind,
            position,
            hp: stats.hp,
            stats,
            credit: 0,
            last_seen: None,
        });
        Ok(())
    }

    /// Simulate a terrain-only route without fighting or moving enemies in the live world.
    pub fn navigation_copy(&self) -> Self {
        let mut copy = self.clone();
        copy.zombies.clear();
        copy
    }

    /// Resolve the player action before advancing living monsters. Failed actions cost nothing.
    pub fn apply(&mut self, action: Action) -> Outcome {
        if self.hp == 0 {
            return Outcome::Blocked;
        }
        self.damage_dealt = 0;
        self.last_target = None;
        self.damage_taken = 0;
        self.blocked_damage = 0;
        self.last_pickups.clear();
        self.healed = 0;
        let mut cost = MOVES_PER_TURN;
        let result = match action {
            Action::Wait => Outcome::Waited,
            Action::ToggleGear(item) => {
                let count = self.count(item);
                let (slot, equip, unequip) = match item {
                    Item::Bat | Item::Cudgel => (
                        &mut self.items.weapon,
                        Outcome::Wielded(item),
                        Outcome::Stowed(item),
                    ),
                    Item::Jacket | Item::Kevlar => (
                        &mut self.items.armor,
                        Outcome::Worn(item),
                        Outcome::Removed(item),
                    ),
                    Item::Battery | Item::Bandage => return Outcome::Blocked,
                };
                if count == 0 {
                    return Outcome::MissingGear(item);
                }
                if *slot == Some(item) {
                    *slot = None;
                    unequip
                } else {
                    // Selecting a different item replaces the slot before retaliation.
                    *slot = Some(item);
                    equip
                }
            }
            Action::Bandage => {
                let Some(stats) = self.bandage_stats() else {
                    return Outcome::NoBandage;
                };
                if self.count(Item::Bandage) == 0 {
                    return Outcome::NoBandage;
                }
                if self.hp == PLAYER_MAX_HP {
                    return Outcome::FullHealth;
                }
                self.consume(Item::Bandage);
                self.healed = stats.healing().min(PLAYER_MAX_HP - self.hp);
                self.hp += self.healed;
                cost = stats.move_cost;
                Outcome::Bandaged
            }
            Action::Step(direction) | Action::Open(direction) | Action::Close(direction) => {
                let Some(target) = self.player.neighbor(direction) else {
                    return Outcome::Blocked;
                };
                if let Some(index) = self.zombies.iter().position(|z| z.position == target) {
                    if !matches!(action, Action::Step(_)) {
                        return Outcome::Blocked;
                    }
                    cost = self.attack_cost();
                    self.strike(index)
                } else {
                    let step = self.map.step_cost(self.player, target, self.distance);
                    match (action, step) {
                        (Action::Step(_), Some(moves)) => {
                            self.player = target;
                            self.last_pickups = self.items.take_at(target);
                            cost = moves;
                            Outcome::Moved
                        }
                        (Action::Close(_), _) if self.map.change_door(target, false) => {
                            Outcome::Closed
                        }
                        (Action::Step(_) | Action::Open(_), _)
                            if self.map.change_door(target, true) =>
                        {
                            Outcome::Opened
                        }
                        _ => return Outcome::Blocked,
                    }
                }
            }
        };
        self.elapsed_moves = self.elapsed_moves.saturating_add(u64::from(cost));
        if !self.zombies.is_empty() {
            self.advance_zombies(cost);
        }
        result
    }

    fn strike(&mut self, index: usize) -> Outcome {
        self.last_target = Some(self.zombies[index].kind);
        self.damage_dealt = self.attack_damage().min(self.zombies[index].hp);
        let hp = &mut self.zombies[index].hp;
        *hp -= self.damage_dealt;
        if *hp > 0 {
            return Outcome::Hit;
        }
        self.zombies.remove(index);
        self.kills += 1;
        Outcome::Killed
    }
}
