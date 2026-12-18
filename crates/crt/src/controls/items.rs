//! The two lists share their selection logic. Only the final physical id and
//! quantity enter the action history, independent of filtering and scrolling.

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Action, ItemInstance, World};
use serde::{Deserialize, Serialize};

use super::{direction_for_key, step_key, Mode, Session};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Id,
    Name,
    Weight,
    Volume,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ItemMenu {
    pub sort: Sort,
    pub filter: String,
    pub editing: bool,
    pub id: Option<u64>,
    // Moving the cursor selects a row, typing starts a fresh item number.
    typing_id: bool,
    pub count: Option<u16>,
    pub aiming: bool,
}

impl ItemMenu {
    pub fn valid(&self, mode: Mode) -> bool {
        if !mode.item_list() {
            return *self == Self::default();
        }
        self.filter.len() <= 64
            && self
                .filter
                .chars()
                .all(|ch| ch == ' ' || ch.is_ascii_graphic())
            && (mode == Mode::Carried || (!self.aiming && self.count.is_none()))
            && !(self.editing && self.aiming)
    }

    pub fn rows(&self, world: &World, mode: Mode) -> Vec<ItemInstance> {
        let mut items: Vec<_> = world
            .instances()
            .filter(|it| {
                let available = match it.position {
                    None => mode == Mode::Carried,
                    Some(pos) => mode == Mode::Nearby && world.can_access_items(pos),
                };
                available
                    && (self.filter.is_empty()
                        || world
                            .item_id(it.kind)
                            .to_ascii_lowercase()
                            .contains(&self.filter)
                        || world.item_definition(it.kind).is_some_and(|def| {
                            def.name.to_ascii_lowercase().contains(&self.filter)
                        }))
            })
            .collect();
        match self.sort {
            Sort::Id => {}
            Sort::Name => {
                items.sort_by_key(|it| world.item_definition(it.kind).map(|def| &def.name))
            }
            Sort::Weight => items.sort_by_key(|it| std::cmp::Reverse(world.dimensions(*it).0)),
            Sort::Volume => items.sort_by_key(|it| std::cmp::Reverse(world.dimensions(*it).1)),
        }
        items
    }

    pub fn index(&self, rows: &[ItemInstance]) -> Option<usize> {
        match self.id {
            None => (!rows.is_empty()).then_some(0),
            Some(id) => rows.iter().position(|it| it.id == id),
        }
    }
}

impl Session<'_> {
    pub fn cancel(&mut self) {
        self.mode = Mode::Move;
        self.menu = ItemMenu::default();
        self.notice = None;
    }

    pub(super) fn item_key(&mut self, key: char) -> Result<()> {
        let carried = self.mode == Mode::Carried;
        if matches!((self.mode, key), (Mode::Carried, ';') | (Mode::Nearby, ',')) {
            self.cancel();
            return Ok(());
        }
        if self.menu.editing {
            match key {
                '.' | '/' => self.menu.editing = false,
                '\u{8}' => {
                    self.menu.filter.pop();
                }
                ch if (ch == ' ' || ch.is_ascii_graphic()) && self.menu.filter.len() < 64 => {
                    self.menu.filter.push(ch)
                }
                _ => bail!("invalid item search"),
            }
            return Ok(());
        }
        let world = &self.mission.world;
        let rows = self.menu.rows(world, self.mode);
        let index = self.menu.index(&rows);
        let selected = || {
            index
                .map(|i| rows[i])
                .context("no matching item in this list")
        };
        if self.menu.aiming {
            let direction = direction_for_key(key).context("expected a drop direction")?;
            let position = world.player().neighbor(direction).context("outside map")?;
            let it = selected()?;
            let count = self.menu.count.unwrap_or(it.count);
            self.act(
                step_key(direction),
                Action::Drop {
                    id: it.id,
                    count,
                    position,
                },
            );
            return Ok(());
        }
        match key {
            'w' | 'k' | 's' | 'j' => {
                if !rows.is_empty() {
                    let i = match index {
                        None => 0,
                        Some(i) if matches!(key, 'w' | 'k') => (i + rows.len() - 1) % rows.len(),
                        Some(i) => (i + 1) % rows.len(),
                    };
                    self.menu.id = Some(rows[i].id);
                    self.menu.typing_id = false;
                    self.menu.count = None;
                }
            }
            't' => {
                self.menu.sort = match self.menu.sort {
                    Sort::Id => Sort::Name,
                    Sort::Name => Sort::Weight,
                    Sort::Weight => Sort::Volume,
                    Sort::Volume => Sort::Id,
                };
            }
            '/' => {
                self.menu = ItemMenu {
                    sort: self.menu.sort,
                    editing: true,
                    ..Default::default()
                };
            }
            '0'..='9' => {
                let digit = u64::from(key as u8 - b'0');
                if let Some(n) = self.menu.count {
                    let n =
                        u16::try_from(u64::from(n) * 10 + digit).context("quantity too large")?;
                    self.menu.count = Some(n);
                } else {
                    let prefix = if self.menu.typing_id {
                        self.menu.id.unwrap_or(0)
                    } else {
                        0
                    };
                    let id = prefix
                        .checked_mul(10)
                        .and_then(|id| id.checked_add(digit))
                        .context("item number too large")?;
                    self.menu.id = Some(id);
                    self.menu.typing_id = true;
                }
            }
            '\u{8}' => {
                if self.menu.count.take().is_none() {
                    self.menu.id = self.menu.id.map(|id| id / 10).filter(|&id| id > 0);
                }
            }
            '*' | '+' | '-' if carried => {
                let it = selected()?;
                // Bind the quantity to the highlighted item before a sort can
                // change which item occupies the implicit first row.
                self.menu.id = Some(it.id);
                let n = self.menu.count.unwrap_or(it.count);
                self.menu.count = Some(match key {
                    '*' => 0,
                    '+' => n.saturating_add(1).clamp(1, it.count),
                    _ => n.saturating_sub(1).clamp(1, it.count),
                });
            }
            'e' if carried && self.mission.survival => {
                let id = selected()?.id;
                ensure!(
                    world.gear_change(id) != crt_core::Outcome::Blocked,
                    "item cannot be equipped"
                );
                self.act(key, Action::ToggleInstance(id));
            }
            '.' if !carried => self.act(key, Action::Pickup(selected()?.id)),
            '.' | 'd' if carried => {
                let it = selected()?;
                let count = self.menu.count.unwrap_or(it.count);
                ensure!((1..=it.count).contains(&count), "invalid drop quantity");
                if key == 'd' {
                    self.menu.aiming = true;
                } else {
                    self.act(
                        key,
                        Action::Drop {
                            id: it.id,
                            count,
                            position: world.player(),
                        },
                    );
                }
            }
            _ => bail!("expected an item selection or the menu key to cancel"),
        }
        Ok(())
    }
}
