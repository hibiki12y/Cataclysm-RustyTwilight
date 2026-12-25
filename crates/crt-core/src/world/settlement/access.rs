//! BN's iexamine::cardreader and doors::open_locked_door_rows. A deactivated
//! turret disappears without counting as a combat kill or dropping loot. The
//! other readers and hacking are jobs in `worksite/hacking.rs`.
use super::World;
use crate::{gates, overmap::Overmap, Direction, Monster, MonsterAttitude, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

fn controlled(m: &Monster<'_>) -> bool {
    m.definition
        .is_some_and(|d| d.flags.contains("ID_CARD_DESPAWN"))
}

impl World<'_> {
    /// A console that the old key `z` can hack. With the rules for terminals
    /// a console with a record of its own is hacked from its screen instead.
    fn plain_console(&self, at: Point) -> bool {
        self.map.at(at).is_some_and(|c| c.terrain.id == "t_console")
            && !(self.in_wave(gates::W_CONSOLE_CORE_HACKING)
                && self
                    .annotated_map()
                    .is_some_and(|m| m.console_at(at).is_some()))
    }

    /// Microlab firebreaks have a pair of consoles. Other lab computers
    /// keep their own actions and cannot be used as a security terminal.
    pub fn firebreak_console(&self, at: Point) -> bool {
        self.plain_console(at)
            && self.map.floor_sections.iter().any(|s| {
                s.map == "microlab_generic_firebreak"
                    && Overmap::sector_of(s.origin) == Overmap::sector_of(at)
            })
    }

    /// The Armory Access console sits at the outer edge of a selected
    /// prison block. A log console in another room cannot open any doors.
    pub fn armory_console(&self, at: Point) -> bool {
        self.plain_console(at)
            && self.map.floor_sections.iter().any(|s| {
                s.map == "lab_security_z-1"
                    && [4, 20].into_iter().any(|y| {
                        [13, 17]
                            .into_iter()
                            .any(|x| s.translate(Point { x, y }) == Some(at))
                    })
            })
    }

    pub fn unlock_armory(&mut self, at: Point) -> Result<bool> {
        ensure!(self.armory_console(at), "not an armory console");
        self.unlock_security_doors(at, 3)
    }

    /// Original UNLOCK SECURITY DOORS action. Failure shuts the adjacent
    /// console down or sounds an alarm. Neither outcome uses an ID card.
    pub fn unlock_firebreak(&mut self, at: Point) -> Result<bool> {
        ensure!(self.firebreak_console(at), "not a firebreak console");
        self.unlock_security_doors(at, 5)
    }

    fn unlock_security_doors(&mut self, at: Point, security: u8) -> Result<bool> {
        self.ensure_focus()?;
        let mut console = self.work_square(at)?;
        let data = self.map.catalog();
        let closed = data
            .terrain("t_door_metal_c")
            .context("missing metal door")?;
        let broken = data
            .terrain("t_console_broken")
            .context("missing broken console")?;
        let p = self.player;
        let doors = (p.y.saturating_sub(8)..=p.y.saturating_add(8))
            .flat_map(|y| {
                (p.x.saturating_sub(8)..=p.x.saturating_add(8)).map(move |x| Point { x, y })
            })
            .filter(|q| {
                let dx = u32::from(q.x.abs_diff(p.x));
                let dy = u32::from(q.y.abs_diff(p.y));
                dx * dx + dy * dy <= 64
            })
            .filter_map(|q| {
                let cell = self.map.at(q)?;
                (cell.terrain.id == "t_door_metal_locked").then_some((q, cell))
            })
            .collect::<Vec<_>>();
        ensure!(!doors.is_empty(), "no locked security doors nearby");
        let computer = self.skill("computer");
        let intelligence =
            self.effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence));
        let rng = &mut self
            .settlement
            .as_mut()
            .context("missing settlement")?
            .rolls;
        let passed = Self::computer_access(rng, computer, intelligence, security.into());
        let mut cost = 10 * (5 + 2 * u32::from(security)) / (1 + u32::from(computer));
        if passed {
            cost += 30;
            for (q, mut door) in doors {
                door.terrain = closed;
                self.edit_site(q, door);
            }
        } else if rng.below(2) == 0 {
            console.terrain = broken;
            self.edit_site(at, console);
        } else {
            self.noise(p, 100, self.elapsed_moves);
        }
        self.practice(
            "computer",
            if passed {
                15 + u32::from(security) * 3
            } else {
                7
            },
            10,
        );
        self.work(self.elapsed_cost(cost))?;
        Ok(passed)
    }

    /// Swipe one carried lab ID. A swipe at an already unlocked entrance still
    /// disarms nearby hostile turrets, but only newly unlocked doors cost a card.
    pub fn use_science_id(&mut self, reader: Point) -> Result<usize> {
        ensure!(
            self.work_square(reader)?.terrain.id == "t_card_science",
            "not a science card reader"
        );
        let mut trial = self.clone();
        let opened = trial.swipe_card(reader, "id_science")?;
        trial.work(trial.elapsed_cost(MOVES_PER_TURN))?;
        *self = trial;
        Ok(opened)
    }

    /// The effect of one swipe of a carried `card`, without its time.
    pub(in crate::world) fn swipe_card(&mut self, reader: Point, card: &str) -> Result<usize> {
        let card = self
            .map
            .catalog()
            .item_kind(card)
            .context("missing ID card type")?;
        ensure!(self.count(card) > 0, "no ID card");
        let opened = self.unlock_door_rows(reader)?;
        if opened > 0 {
            ensure!(self.consume(card), "no unequipped ID card");
        }
        let mut retired = Vec::new();
        let player = self.player;
        self.zombies.retain(|m| {
            if Overmap::sector_of(m.position) == Overmap::sector_of(reader)
                && controlled(m)
                && m.attitude(player) == MonsterAttitude::Attack
            {
                retired.push(m.spawn_index);
                false
            } else {
                true
            }
        });
        self.site_mut().retired.extend(retired);
        Ok(opened)
    }

    /// BN `doors::open_locked_door_rows`: every locked metal door within three
    /// squares, and the whole row that joins it. Returns how many unlocked.
    pub(in crate::world) fn unlock_door_rows(&mut self, center: Point) -> Result<usize> {
        let closed = self
            .map
            .catalog()
            .terrain("t_door_metal_c")
            .context("missing metal door")?;
        let mut pending = Vec::new();
        for y in center.y.saturating_sub(3)..=center.y.saturating_add(3) {
            for x in center.x.saturating_sub(3)..=center.x.saturating_add(3) {
                pending.push(Point { x, y });
            }
        }
        let mut visited = BTreeSet::new();
        let mut opened = 0;
        while let Some(p) = pending.pop() {
            if !visited.insert(p) {
                continue;
            }
            let Some(mut cell) = self
                .map
                .at(p)
                .filter(|c| c.terrain.id == "t_door_metal_locked")
            else {
                continue;
            };
            cell.terrain = closed;
            self.edit_site(p, cell);
            opened += 1;
            pending.extend(
                [
                    Direction::North,
                    Direction::East,
                    Direction::South,
                    Direction::West,
                ]
                .into_iter()
                .filter_map(|d| p.neighbor(d)),
            );
        }
        Ok(opened)
    }

    pub(in crate::world) fn retire_turrets(&mut self, slots: impl IntoIterator<Item = usize>) {
        self.site_mut().retired.extend(slots);
    }

    pub(in crate::world) fn retired_turrets(
        &self,
        id: &str,
        generated: &[Monster<'_>],
    ) -> Result<usize> {
        let Some(site) = self.settlement.as_ref().and_then(|s| s.zones.get(id)) else {
            return Ok(0);
        };
        let allow_console = self.in_wave(gates::LUA_CONSOLE_DESPAWN);
        ensure!(
            site.retired.iter().all(|&i| {
                generated.get(i).is_some_and(|m| {
                    controlled(m)
                        || (allow_console
                            && crate::world::console_despawn::despawnable_by_console(m))
                })
            }),
            "invalid deactivated turret"
        );
        Ok(site.retired.len())
    }

    pub(in crate::world) fn after_retired_slot(&self) -> usize {
        self.settlement
            .as_ref()
            .and_then(|s| s.zones.get(self.active_zone()))
            .and_then(|site| site.retired.last())
            .map_or(0, |slot| slot.saturating_add(1))
    }

    pub(in crate::world) fn is_retired(&self, id: &str, slot: usize) -> bool {
        self.settlement
            .as_ref()
            .and_then(|s| s.zones.get(id))
            .is_some_and(|s| s.retired.contains(&slot))
    }
}
