//! The browser sends a complete HTML field. Match the displayed editor and
//! old value first, then leave submission to the same Enter as a typed edit.
use super::{Mode, Session};
use crate::view::screen::unprintable;
use anyhow::{bail, ensure, Context, Result};

#[cfg(test)]
mod tests;

pub(super) fn replace(game: &mut Session, editor: &str, previous: &str, text: &str) -> Result<()> {
    ensure!(!text.contains(unprintable), "invalid text");
    match game.mode {
        Mode::Panel => {
            let menu = game.panel().context("no open panel")?;
            let edit = game.text_field().context("no active editor")?;
            ensure!(
                editor == edit.editor(menu, game) && edit.text == previous,
                "changed panel editor"
            );
            game.replace_panel_text(text)
        }
        Mode::Community => {
            game.community
                .replace_trade_query(&game.mission.world, editor, previous, text)
        }
        Mode::Crafting
            if editor == "crafting" && game.crafting.browsing() && game.crafting.editing =>
        {
            ensure!(
                previous == game.crafting.filter && text.len() <= 64,
                "invalid recipe filter"
            );
            text.clone_into(&mut game.crafting.filter);
            Ok(())
        }
        Mode::Homestead
            if editor == "homestead" && game.homestead.browsing() && game.homestead.editing =>
        {
            ensure!(
                previous == game.homestead.filter && text.chars().count() <= 100,
                "invalid construction filter"
            );
            text.clone_into(&mut game.homestead.filter);
            Ok(())
        }
        Mode::Nearby | Mode::Carried => {
            ensure!(
                game.item_filter_editor().as_deref() == Some(editor)
                    && previous == game.menu.filter
                    && text.len() <= 64,
                "invalid item filter"
            );
            text.clone_into(&mut game.menu.filter);
            Ok(())
        }
        _ => bail!("no matching editor"),
    }
}
