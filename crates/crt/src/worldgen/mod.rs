//! A new world by the choice of the player: the flags of the command line
//! and the pages of the terminal. The rules are in [`crt_core::setup`].

mod canvas;
mod flags;
mod line;
mod pages;

use std::{
    collections::hash_map::RandomState,
    env,
    hash::BuildHasher,
    io::{self, IsTerminal},
    path::Path,
};

use anyhow::Result;
use crt_core::setup::WorldSetup;

use crate::{
    compat::{self, Notice},
    terminal,
    translate::Languages,
    view::Language,
};

pub use flags::{describe, Flags};
pub use pages::{Pages, Step};

/// Let the player make the world in the terminal, and tell the loader which
/// mods it needs. None if the player gave the world up. The language is the
/// last one of the pages.
pub(crate) fn ask(
    mods: &mut compat::Options,
    mut setup: WorldSetup,
    data_dir: &Path,
    language: Language,
    languages: Languages,
) -> Result<Option<(WorldSetup, Language)>> {
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        return Err(Notice::new(
            "--new-world에는 터미널이 필요합니다. --world-option과 --mods로도 고를 수 있습니다",
            "--new-world needs a terminal. Use --world-option and --mods without one",
        )
        .into());
    }
    let index = mods.installed(data_dir, language)?;
    setup.mods = mods.mods.clone().unwrap_or_default();
    let mut pages = Pages::new(&index, setup, language, || RandomState::new().hash_one(()));
    let color = env::var_os("NO_COLOR").is_none();
    if !terminal::create(&mut pages, languages, color)? {
        return Ok(None);
    }
    let language = pages.language();
    let mut setup = pages.setup();
    let chosen = std::mem::take(&mut setup.mods);
    mods.obsolete |= chosen.iter().any(|id| index.entries()[id].obsolete);
    // The core alone is the game without a list of mods.
    let core_only = matches!(chosen.as_slice(), [id] if index.entries()[id].core);
    let plain = core_only && mods.root.is_none() && mods.lua.is_none() && !mods.obsolete;
    mods.mods = (!plain).then_some(chosen);
    Ok(Some((setup, language)))
}
