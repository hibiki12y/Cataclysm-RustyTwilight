//! SORT_ARMOR uses free cursor and body-part changes. Only final equipment
//! changes and swaps between two actual garments enter the replay.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{item_letter_allowed, Action, BodySite, Outcome, Side, World};

use crate::{
    controls::{
        panels::{Deed, Page, Step, NO_ROW},
        PanelMenu, Session,
    },
    view::{
        layers::sort::{self as view, Dialog},
        panels::{self, ListPanel},
        Language,
    },
};

use super::ID;

/// A body part (1..=12), moving a garment, then at most one question.
/// Ordinary list pages already save the exact row to restore on cancel.
const MOVING: u64 = 13;
const PARTS: usize = BodySite::ALL.len() + 1;

impl PanelMenu {
    fn layer_site(&self) -> Option<BodySite> {
        let key = self.pages.first()?.key;
        BodySite::ALL
            .get(usize::try_from(key.checked_sub(1)?).ok()?)
            .copied()
    }

    fn moving_layer(&self) -> Option<u64> {
        self.pages.iter().find(|p| p.key == MOVING).map(|p| p.row)
    }

    fn layer_dialog(&self) -> Option<(Dialog, u64)> {
        let page = self.pages.last()?;
        Some((Dialog::read(page.key)?, page.row))
    }

    fn stop_moving_layer(&mut self) {
        self.pages.retain(|page| page.key != MOVING);
    }

    pub(in crate::controls) fn valid_layers(&self, game: &Session) -> bool {
        if self.id != ID || !game.mission.scenario_world() {
            return true;
        }
        let world = &game.mission.world;
        let covers = |id| {
            world.worn_armor_ids().any(|item| item == id)
                && self
                    .layer_site()
                    .map_or(true, |site| world.site_cover(id, site).is_some())
        };
        let mut pages = self.pages.iter();
        if self.layer_site().is_some() && pages.next().map(|p| p.row) != Some(NO_ROW) {
            return false;
        }
        if let Some(id) = self.moving_layer() {
            if !covers(id) || pages.next().map(|p| p.key) != Some(MOVING) {
                return false;
            }
        }
        if let Some((kind, target)) = self.layer_dialog() {
            if pages.next().map(|p| p.key) != Some(kind as u64)
                || !(covers(target) || target == NO_ROW && !kind.question())
                || kind == Dialog::Side && world.shield_instance() != Some(target)
            {
                return false;
            }
        }
        self.cursor.is_none()
            && self.edit.as_ref().map_or(true, |edit| edit.is_filter())
            && pages.next().is_none()
    }
}

pub(super) fn list(game: &Session, menu: &PanelMenu, lang: Language) -> ListPanel {
    let world = &game.mission.world;
    match menu.layer_dialog() {
        Some((dialog, id)) => view::dialog(world, ID, dialog, id, lang),
        None => view::garments(
            world,
            ID,
            menu.layer_site(),
            menu.moving_layer().filter(|id| menu.row == Some(*id)),
            menu.row,
            lang,
        ),
    }
}

impl Session<'_> {
    fn close_layer_dialog(&mut self) {
        self.panel.row = self
            .panel
            .pages
            .pop()
            .map(|p| p.row)
            .filter(|&id| id != NO_ROW);
        self.panel.filter.clear();
    }

    /// Moving up from the first row wraps to the last. While carrying a
    /// piece, swap those two rows, leaving unrelated layers in place.
    pub(in crate::controls) fn layer_key(&mut self, key: char) -> Result<()> {
        if key == '\u{1b}' {
            if self.panel.layer_dialog().is_some() {
                self.close_layer_dialog();
            } else {
                self.cancel();
            }
            return Ok(());
        }
        let ids = panels::visible(self);
        let Some(row) = panels::chosen_id(self.panel.row, &ids) else {
            return Ok(());
        };
        if key == 's' {
            return self.pick(ID, row, '.');
        }
        let down = key == 'j';
        if self.panel.layer_dialog().is_none() {
            if self.panel.moving_layer() == Some(row) {
                return self.pick(ID, row, if down { 'o' } else { 'i' });
            }
            // A touch may have selected another garment between arrow keys.
            self.panel.stop_moving_layer();
        }
        self.panel.row = Some(neighbor(&ids, row, down)?);
        Ok(())
    }

    pub(in crate::controls) fn layer_action(&mut self, row: u64, action: char) -> Result<()> {
        if let Some((dialog, parent)) = self.panel.layer_dialog() {
            if action == 'n' {
                self.close_layer_dialog();
                return Ok(());
            }
            let deed = match dialog {
                Dialog::Wear if action == '.' => Deed::Act('e'),
                Dialog::WearHere if action == '.' => with_target("wear_here", parent),
                Dialog::Remove | Dialog::Side | Dialog::Letters
                    if action == 'y' && row == parent =>
                {
                    Deed::Act(match dialog {
                        Dialog::Remove => 'x',
                        Dialog::Side => 'c',
                        _ => 'a',
                    })
                }
                _ => bail!("choose an armor action"),
            };
            let previous = if matches!(dialog, Dialog::Wear | Dialog::WearHere) {
                Some(row)
            } else {
                let order = self.mission.world.armor_order();
                let index = order
                    .iter()
                    .position(|&id| id == parent)
                    .context("missing armor")?;
                order[..index].iter().rev().copied().find(|&id| {
                    self.panel.layer_site().map_or(true, |site| {
                        self.mission.world.site_cover(id, site).is_some()
                    })
                })
            };
            self.perform(&super::PANEL, row, deed)?;
            if self.panel().is_some() {
                self.close_layer_dialog();
                self.panel.stop_moving_layer();
                if dialog != Dialog::Letters && dialog != Dialog::Side {
                    self.panel.row = previous;
                }
                if self
                    .panel
                    .row
                    .is_some_and(|id| !panels::visible(self).contains(&id))
                {
                    self.panel.row = None;
                }
            }
            return Ok(());
        }
        match action {
            't' | 'b' => {
                let tab = self.panel.layer_site().map_or(0, |site| site as usize + 1);
                let next = (tab + if action == 't' { 1 } else { PARTS - 1 }) % PARTS;
                self.panel.pages.clear();
                if next != 0 {
                    self.panel.pages.push(Page {
                        key: next as u64,
                        row: NO_ROW,
                    });
                }
                self.panel.row = None;
                self.panel.filter.clear();
            }
            '.' => {
                ensure!(row != NO_ROW, "select a worn item");
                let moving = self.panel.moving_layer();
                self.panel.stop_moving_layer();
                if moving != Some(row) {
                    self.panel.pages.push(Page { key: MOVING, row });
                }
                self.panel.row = Some(row);
            }
            'i' | 'o' => {
                ensure!(
                    self.panel.moving_layer() == Some(row) && self.panel.row == Some(row),
                    "select the armor to move"
                );
                let target = neighbor(&panels::visible(self), row, action == 'o')?;
                if row != target {
                    self.choose(ID, row, with_target("swap", target))?;
                }
            }
            'z' | 'v' => {
                self.choose(ID, row, Deed::Act(action))?;
            }
            _ => {
                let dialog = match action {
                    'u' => Dialog::Remove,
                    'c' => Dialog::Side,
                    'a' => Dialog::Letters,
                    'e' => Dialog::Wear,
                    'f' => Dialog::WearHere,
                    'g' => Dialog::Help,
                    _ => bail!("unknown armor action"),
                };
                let parent = if row == NO_ROW {
                    panels::selected(self).unwrap_or(NO_ROW)
                } else {
                    row
                };
                ensure!(!dialog.question() || parent != NO_ROW, "select a worn item");
                self.panel.pages.push(Page {
                    key: dialog as u64,
                    row: parent,
                });
                self.panel.row = None;
                self.panel.filter.clear();
            }
        }
        Ok(())
    }
}

fn with_target(field: &str, target: u64) -> Deed {
    Deed::Text {
        field: field.into(),
        text: target.to_string(),
    }
}

fn neighbor(ids: &[u64], row: u64, down: bool) -> Result<u64> {
    let index = ids
        .iter()
        .position(|&id| id == row)
        .context("no such layer")?;
    Ok(ids[(index + if down { 1 } else { ids.len() - 1 }) % ids.len()])
}

/// Apply a permutation using the existing physical moves. This also drops
/// the saved order when the permutation puts everything back in place.
fn reorder(world: &mut World, order: &[u64]) -> Result<Step> {
    let mut before = world.armor_order();
    let mut changed = false;
    for (index, &id) in order.iter().enumerate() {
        let old = before
            .iter()
            .position(|&item| item == id)
            .context("missing armor")?;
        for at in (index..old).rev() {
            ensure!(world.move_armor(id, false), "cannot move armor");
            before.swap(at, at + 1);
            changed = true;
        }
    }
    Ok(if changed { Step::Changed } else { Step::Free })
}

fn assign_letters(world: &mut World) -> Result<Step> {
    ensure!(
        world.item_letters_enabled(),
        "inventory letters are disabled"
    );
    let mut letters = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ!\"#&()+.:;=@[\\]^_{|}"
        .chars()
        .rev()
        .filter(|&letter| item_letter_allowed(letter));
    let mut changed = false;
    for id in world.armor_order().into_iter().rev() {
        let Some(letter) =
            letters.find(|&letter| world.lettered_item(letter).map_or(true, |old| old == id))
        else {
            break;
        };
        if world.item_letter(id) != Some(letter) {
            world.set_item_letter(id, Some(letter))?;
            changed = true;
        }
    }
    Ok(if changed { Step::Changed } else { Step::Free })
}

/// Recheck equipment and both physical ids without consulting the menu.
/// A replay arrives without any open page or preceding cursor movement.
pub(super) fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    let mut order = world.armor_order();
    let position = |id| {
        order
            .iter()
            .position(|&item| item == id)
            .context("select a worn item")
    };
    match deed {
        Deed::Act('z') if row == NO_ROW => {
            order.sort_by_key(|&id| {
                world
                    .instance(id)
                    .and_then(|it| world.armor_profile(it.kind))
                    .map(|p| p.layer)
            });
            reorder(world, &order)
        }
        Deed::Text { field, text } if field == "swap" => {
            let other = text.parse::<u64>()?;
            let (from, to) = (position(row)?, position(other)?);
            order.swap(from, to);
            reorder(world, &order)
        }
        Deed::Act('a') => {
            position(row)?;
            assign_letters(world)
        }
        Deed::Act('v') => {
            position(row)?;
            let hidden = view::hidden(world, row);
            world.update_item_state(row, |state| {
                if hidden {
                    state.vars.remove(view::HIDDEN);
                } else {
                    state.vars.insert(view::HIDDEN.into(), "1".into());
                }
            })?;
            Ok(Step::Changed)
        }
        Deed::Act('c') => {
            ensure!(world.shield_instance() == Some(row), "select a sided item");
            let side = match world.shield_side().context("missing shield")? {
                Side::Left => Side::Right,
                Side::Right => Side::Left,
            };
            game.mission.apply(Action::SetShieldSide(row, side));
            ensure!(
                matches!(game.mission.last, Some((Outcome::ShieldSide(_), _))),
                "cannot switch sides"
            );
            Ok(Step::Changed)
        }
        Deed::Act('x') => {
            position(row)?;
            ensure!(
                matches!(world.gear_change(row), Outcome::Removed(_)),
                "cannot remove this item"
            );
            game.mission.apply(Action::ToggleInstance(row));
            ensure!(
                matches!(game.mission.last, Some((Outcome::Removed(_), _))),
                "cannot remove this item"
            );
            Ok(Step::Changed)
        }
        Deed::Act('e') | Deed::Text { .. } => {
            let at = if let Deed::Text { field, text } = deed {
                ensure!(field == "wear_here", "unknown armor action");
                let id = text.parse::<u64>()?;
                if id != NO_ROW {
                    position(id)?;
                }
                Some(id)
            } else {
                None
            };
            ensure!(view::wearable(world, row), "select something to wear");
            game.mission.apply(Action::ToggleInstance(row));
            ensure!(
                matches!(game.mission.last, Some((Outcome::Worn(_), _))),
                "cannot wear this item"
            );
            if let Some(anchor) = at.filter(|&id| id != NO_ROW) {
                let world = &mut game.mission.world;
                let mut after = world.armor_order();
                after.retain(|&item| item != row);
                if let Some(index) = after.iter().position(|&item| item == anchor) {
                    after.insert(index, row);
                    reorder(world, &after)?;
                }
            }
            Ok(Step::Changed)
        }
        _ => bail!("unknown armor action"),
    }
}
