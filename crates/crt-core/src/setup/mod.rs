//! What a player chooses for a new world, as in BN's world generation: the
//! mods, the world options and the name.
//!
//! A client shows [`world_options`] and [`mod_entries`], keeps the choice in
//! a [`WorldSetup`] and starts the game on [`Catalog::for_world`]. The catalog
//! carries the options, so every rule reads them where it reads those of the
//! mods, and a save holds what [`Catalog::world_setup`] gives.

mod mods;
mod names;
mod options;
mod pace;
mod start;
#[cfg(test)]
mod tests;

use std::{collections::BTreeMap, fmt};

use serde::{Deserialize, Serialize};

pub use mods::{
    add_mod, check_mods, mod_entries, move_mod, remove_mod, ModEntry, ModTab, Move, MAX_MODS,
};
pub use names::random_world_name;
pub(crate) use options::fits;
pub use options::{world_options, OptionChoice, OptionFix, OptionGroup, OptionKind, WorldOption};
pub(crate) use pace::Pace;
pub use start::{Asked, Beginning};

use crate::{Catalog, OptionValue};

/// BN's world name field takes this many characters.
pub const MAX_WORLD_NAME: usize = 32;
/// Names that BN keeps for itself.
const RESERVED: [&str; 3] = ["save", "TUTORIAL", "DEFENSE"];

/// A text for the player in both languages. Refusals are errors of this type.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Bilingual {
    pub ko: String,
    pub en: String,
}

impl Bilingual {
    pub fn new(ko: impl Into<String>, en: impl Into<String>) -> Self {
        Self {
            ko: ko.into(),
            en: en.into(),
        }
    }
}

impl fmt::Display for Bilingual {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.en)
    }
}

impl std::error::Error for Bilingual {}

/// The choice of a player for a new world. The default is the game without
/// any choice.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct WorldSetup {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The mods in the order in which they load, the core first. Empty for
    /// the mods that the client loads without a choice.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<String>,
    /// Values by BN's option names. An option that is not here has its default.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, OptionValue>,
}

impl WorldSetup {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Refuse what the client must not trust: an unusable name, unknown
    /// options, wrong types and values out of range. The result leaves out
    /// each option at its default, so equal worlds have equal setups. The
    /// mods need [`check_mods`], because only their directory knows them.
    pub fn checked(mut self) -> Result<Self, Bilingual> {
        if let Some(name) = &self.name {
            check_name(name)?;
        }
        mods::check_ids(&self.mods)?;
        self.options = options::checked(self.options)?;
        Ok(self)
    }

    /// Set an option from text such as `12`, `0.5`, `true` or `always`.
    pub fn set_option(&mut self, name: &str, text: &str) -> Result<(), Bilingual> {
        let value = options::parse(name, text)?;
        self.options.insert(name.to_owned(), value);
        Ok(())
    }
}

/// BN's worldfactory::valid_worldname and the bounds of its name field.
fn check_name(name: &str) -> Result<(), Bilingual> {
    if name.is_empty() {
        return Err(Bilingual::new(
            "월드 이름이 비어 있습니다",
            "The world name is empty.",
        ));
    }
    if name.chars().count() > MAX_WORLD_NAME {
        return Err(Bilingual::new(
            format!("월드 이름은 {MAX_WORLD_NAME}자를 넘을 수 없습니다"),
            format!("A world name has at most {MAX_WORLD_NAME} characters."),
        ));
    }
    if name.trim() != name {
        return Err(Bilingual::new(
            "월드 이름은 공백으로 시작하거나 끝날 수 없습니다",
            "A world name cannot start or end with a space.",
        ));
    }
    if name.chars().any(invisible) {
        return Err(Bilingual::new(
            "월드 이름에 보이지 않는 문자가 있습니다",
            "The world name holds an invisible character.",
        ));
    }
    if RESERVED.contains(&name) {
        return Err(Bilingual::new(
            format!("{name}은(는) 게임이 쓰는 이름입니다. 다른 이름을 고르세요"),
            format!("{name} is a reserved name. Choose another one."),
        ));
    }
    Ok(())
}

/// Control characters, and those that turn or hide the text around them.
fn invisible(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
        )
}

/// A name or an id of the caller in a message, short and without surprises.
fn quoted(text: &str) -> String {
    let short: String = text.chars().take(64).collect();
    format!("{short:?}")
}

impl Catalog {
    /// The same data with the options that a player chose for a new world.
    /// This is cheap: worlds share everything but their options. A game must
    /// keep one catalog from its start to its end.
    ///
    /// An option that the loaded mods fix stays as they set it and drops out
    /// of [`Catalog::world_setup`]. The mods of the setup must be loaded
    /// already.
    pub fn for_world(&self, setup: &WorldSetup) -> Result<Self, Bilingual> {
        let mut setup = setup.clone().checked()?;
        if let Some(id) = setup.mods.iter().find(|id| !self.has_mod(id)) {
            return Err(Bilingual::new(
                format!("모드 {id}을(를) 불러오지 않았습니다"),
                format!("The mod {id} is not loaded."),
            ));
        }
        // The client keeps the mods beside their fingerprint.
        setup.mods.clear();
        let fixed = self.options();
        setup.options.retain(|name, _| fixed.fixed(name).is_none());
        let choices = setup.options.iter().filter_map(|(name, value)| {
            let default = options::default(name)?;
            Some((name.as_str(), value.clone(), default))
        });
        let options = self.options().chosen(choices);
        Ok(self.with_world(options, setup))
    }
}
