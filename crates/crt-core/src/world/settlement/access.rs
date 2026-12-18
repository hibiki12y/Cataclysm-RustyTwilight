//! BN's iexamine::cardreader and doors::open_locked_door_rows. A deactivated
//! turret disappears without counting as a combat kill or dropping loot.
use super::World;
use crate::{overmap::Overmap, Direction, Monster, MonsterAttitude, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use std::collections::HashSet;

fn controlled(m: &Monster<'_>) -> bool {
    m.definition
        .is_some_and(|d| d.flags.contains("ID_CARD_DESPAWN"))
}

impl World<'_> {
    /// Swipe one carried lab ID. A swipe at an already unlocked entrance still
    /// disarms nearby hostile turrets, but only newly unlocked doors cost a card.
    pub fn use_science_id(&mut self, reader: Point) -> Result<usize> {
        ensure!(
            self.work_square(reader)?.terrain.id == "t_card_science",
            "not a science card reader"
        );
        let data = self.map.catalog();
        let card = data
            .item_kind("id_science")
            .context("missing science card type")?;
        ensure!(self.count(card) > 0, "no science ID card");
        let closed = data
            .terrain("t_door_metal_c")
            .context("missing metal door")?;
        let mut pending = Vec::new();
        for y in reader.y.saturating_sub(3)..=reader.y.saturating_add(3) {
            for x in reader.x.saturating_sub(3)..=reader.x.saturating_add(3) {
                pending.push(Point { x, y });
            }
        }
        let mut trial = self.clone();
        let mut visited = HashSet::new();
        let mut opened = 0;
        while let Some(p) = pending.pop() {
            if !visited.insert(p) {
                continue;
            }
            let Some(mut cell) = trial
                .map
                .at(p)
                .filter(|c| c.terrain.id == "t_door_metal_locked")
            else {
                continue;
            };
            cell.terrain = closed;
            trial.edit_site(p, cell);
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
        if opened > 0 {
            ensure!(trial.consume(card), "no unequipped science ID card");
        }
        let mut retired = Vec::new();
        trial.zombies.retain(|m| {
            if Overmap::sector_of(m.position) == Overmap::sector_of(reader)
                && controlled(m)
                && m.attitude(trial.player) == MonsterAttitude::Attack
            {
                retired.push(m.spawn_index);
                false
            } else {
                true
            }
        });
        trial.site_mut().retired.extend(retired);
        trial.work(trial.elapsed_cost(MOVES_PER_TURN))?;
        *self = trial;
        Ok(opened)
    }

    pub(in crate::world) fn retired_turrets(
        &self,
        id: &str,
        generated: &[Monster<'_>],
    ) -> Result<usize> {
        let Some(site) = self.settlement.as_ref().and_then(|s| s.zones.get(id)) else {
            return Ok(0);
        };
        ensure!(
            site.retired
                .iter()
                .all(|&i| generated.get(i).is_some_and(controlled)),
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
