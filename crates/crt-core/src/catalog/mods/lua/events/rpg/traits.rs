//! A trait is permanent until the whole set is reset. Keep the requirements
//! at selection time so a later class change cannot invalidate the save.
use super::{bindings::Player, checked, RpgProgress, World, SOUL_MOVES};
use anyhow::{ensure, Context, Result};
use mlua::{Lua, Table};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    id: String,
    level: u8,
    class: Option<String>,
    assigned: [u8; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scaling: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    class_origin: Option<super::classes::ClassOrigin>,
}

pub(super) fn no_fraction(n: &u8) -> bool {
    *n == 0
}

impl RpgProgress {
    pub fn selected_traits(&self) -> impl Iterator<Item = &str> + Clone {
        self.traits.iter().flatten().map(|s| s.id.as_str())
    }
    pub fn has_rpg_trait(&self, id: &str) -> bool {
        self.selected_traits().any(|t| t == id)
    }

    pub(super) fn validate_traits(&self, lua: &Lua, world: &World) -> Result<()> {
        ensure!(
            self.health_fraction == 0
                || (self.health_fraction < 100
                    && (self.level_scaling.is_some() || self.health_fraction % 2 == 0)
                    && self.traits.is_some()
                    && self.level >= 5
                    && world.elapsed_moves() >= 300 * u64::from(crate::MOVES_PER_TURN)),
            "invalid RPG health remainder"
        );
        let Some(items) = self.traits.as_ref() else {
            return Ok(());
        };
        ensure!(
            self.trait_rules.is_some() && items.len() <= usize::from(self.slots),
            "invalid RPG trait count"
        );
        let defs: Table = checked(lua.named_registry_value("crt.rpg.defs"))?;
        let mut ids = BTreeSet::new();
        let mut previous = [0; 4];
        let mut level = 0;
        for (n, item) in items.iter().enumerate() {
            ensure!(
                ids.insert(&item.id)
                    && item.id.starts_with("RPG_TRAIT_")
                    && item.scaling.is_some() == self.level_scaling.is_some()
                    && world
                        .map()
                        .catalog()
                        .mutation(&item.id)
                        .is_some_and(|m| m.rpg_label.is_some())
                    && (level..=self.level).contains(&item.level)
                    && n <= usize::from(item.level / 5)
                    && item.assigned.iter().all(|&v| v <= 20)
                    && item.assigned.iter().copied().sum::<u8>() <= item.level / 2
                    && (0..4).all(|i| (previous[i]..=self.assigned[i]).contains(&item.assigned[i])),
                "invalid RPG trait history"
            );
            let row: Table = checked(defs.raw_get(item.id.as_str()))?;
            ensure!(
                checked(row.raw_get::<_, String>("type"))? == "trait",
                "invalid RPG trait"
            );
            let mut then = self.clone();
            then.level = item.level;
            then.assigned = item.assigned;
            then.class.clone_from(&item.class);
            then.class_origin = item.class_origin;
            then.level_scaling = item.scaling;
            then.validate_class(lua, world)?;
            ensure!(
                then.requirements_met(lua, world, &item.id, item.class.as_deref())?,
                "ineligible RPG trait"
            );
            previous = item.assigned;
            level = item.level;
        }
        Ok(())
    }

    pub(super) fn select_trait(
        &mut self,
        lua: &Lua,
        world: &World,
        i: usize,
        player: &Player,
    ) -> Result<()> {
        let count = player.labels.len();
        ensure!(
            self.traits.is_some() && count > 0 && i <= count + 1,
            "invalid RPG trait choice"
        );
        let reset = i == count && self.selected_traits().next().is_some();
        ensure!(
            reset == player.abandoned && player.removed.is_none(),
            "unexpected RPG reset"
        );
        if reset {
            let selected = self.traits.as_mut().expect("enabled");
            ensure!(
                player.removed_traits.len() == selected.len()
                    && selected
                        .iter()
                        .all(|s| player.removed_traits.contains(&s.id)),
                "invalid RPG trait removal"
            );
            selected.clear();
            self.damaged_soul_until = Some(
                world
                    .elapsed_moves()
                    .checked_add(SOUL_MOVES)
                    .context("RPG effect overflow")?,
            );
        } else if let Some(id) = player.labels.keys().nth(i) {
            if self.selected_traits().count() < usize::from(self.slots)
                && !self.has_rpg_trait(id)
                && self.requirements_met(lua, world, id, self.class.as_deref())?
            {
                let new = Selection {
                    id: id.clone(),
                    level: self.level,
                    class: self.class.clone(),
                    assigned: self.assigned,
                    scaling: self.level_scaling,
                    class_origin: self.class_origin,
                };
                self.traits.as_mut().expect("enabled").push(new);
            }
        }
        self.check_projection(player)
    }
}
