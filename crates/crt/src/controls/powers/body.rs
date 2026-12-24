//! The rows of the Abilities page for `BARBS`, which is aimed like a spell, and
//! `SLIMESPAWNER`. The rules are in `world::mutations::powers::spawn`.

use anyhow::{ensure, Context, Result};
use crt_core::{Point, World};

use super::{PowersMenu, PowersPage, TacticsMenu};

impl PowersMenu {
    /// The body power under the cursor. They follow the switched mutations.
    pub(crate) fn body_row(self, world: &World) -> Option<&'static str> {
        if self.page != PowersPage::Abilities {
            return None;
        }
        let switched = world.mutation_powers().count();
        world.split_powers().nth(self.index.checked_sub(switched)?)
    }

    /// What the quills can be aimed at, or `None` for every other row.
    pub(crate) fn barb_targets(self, world: &World) -> Option<Vec<Point>> {
        (self.body_row(world)? == "BARBS").then(|| {
            TacticsMenu::visible(world)
                .into_iter()
                .map(|m| m.position)
                .filter(|&p| world.barbs_reach(p))
                .collect()
        })
    }

    /// The creature or square that the quills are aimed at.
    pub(crate) fn barb_target(self, world: &World) -> Option<Point> {
        let targets = self.barb_targets(world)?;
        self.aim.or_else(|| targets.get(self.target).copied())
    }

    pub(super) fn barbs_ground(self, world: &World, p: Point) -> bool {
        self.body_row(world) == Some("BARBS")
            && !self.typing
            && self.target == 0
            && world.barbs_reach(p)
    }

    /// Use the body power `id` and add the keys that chose its target.
    pub(super) fn use_body(self, world: &mut World, id: &str, command: &mut String) -> Result<()> {
        ensure!(
            world.body_power_ready(id),
            "too hungry or thirsty for this power"
        );
        if id == "SLIMESPAWNER" {
            world.spawn_slime()?;
            return Ok(());
        }
        let target = self.barb_target(world).context("no target")?;
        if let Some(p) = self.aim {
            let origin = world.player();
            let across = if p.x < origin.x { "h" } else { "l" };
            command.push_str(&across.repeat(usize::from(p.x.abs_diff(origin.x))));
            let along = if p.y < origin.y { "u" } else { "n" };
            command.push_str(&along.repeat(usize::from(p.y.abs_diff(origin.y))));
        } else {
            command.push_str(&";".repeat(self.target));
        }
        world.fire_barbs(target)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
