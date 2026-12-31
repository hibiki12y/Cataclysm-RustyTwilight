//! `--world-name`, `--world-option` and `--list-world-options`.

use std::{collections::BTreeSet, ffi::OsString};

use anyhow::{Context, Result};
use crt_core::{
    setup::{world_options, OptionKind, WorldOption, WorldSetup},
    GameOptions,
};

use crate::{compat::Notice, view::Language};

/// The world that the command line asks for.
#[derive(Default)]
pub struct Flags {
    pub setup: WorldSetup,
    named: BTreeSet<String>,
}

impl Flags {
    pub fn is_empty(&self) -> bool {
        self.setup.is_default() && self.named.is_empty()
    }

    pub fn name(&mut self, value: Option<OsString>) -> Result<()> {
        let name = value
            .and_then(|s| s.into_string().ok())
            .context("--world-name requires a name")?;
        if self.setup.name.replace(name).is_some() {
            return Err(Notice::new(
                "--world-name은 한 번만 지정할 수 있습니다",
                "--world-name can only be used once",
            )
            .into());
        }
        self.setup.clone().checked()?;
        Ok(())
    }

    /// `NAME=VALUE`. An option at its default is no choice, but naming it
    /// twice is still a mistake.
    pub fn option(&mut self, value: Option<OsString>) -> Result<()> {
        let text = value
            .and_then(|s| s.into_string().ok())
            .context("--world-option requires NAME=VALUE")?;
        let (name, value) = text
            .split_once('=')
            .context("--world-option requires NAME=VALUE")?;
        self.setup.set_option(name.trim(), value)?;
        if !self.named.insert(name.trim().to_owned()) {
            return Err(Notice::new(
                format!("월드 설정 {name}을(를) 두 번 지정했습니다"),
                format!("the world option {name} is set twice"),
            )
            .into());
        }
        Ok(())
    }
}

/// The values that an option takes, such as `0..16` or `any|multi_pool`.
pub fn range(option: &WorldOption) -> String {
    match option.kind {
        OptionKind::Bool => "true|false".into(),
        OptionKind::Int { min, max, percent } => {
            let unit = if percent { "%" } else { "" };
            format!("{min}..{max}{unit}")
        }
        OptionKind::Float { min, max, .. } => format!("{min}..{max}"),
        OptionKind::Choice => {
            let ids: Vec<_> = option.choices.iter().map(|choice| choice.id).collect();
            ids.join("|")
        }
    }
}

/// One line for each option: its id, the values, the default and the name.
/// An option that a mod sets names the mod.
pub fn describe(under: &GameOptions, language: Language) -> Vec<String> {
    let line = |option: WorldOption| {
        let name = language.text(&option.name.ko, &option.name.en);
        let values = range(&option);
        let fix = option.fixed.as_ref().map(|fix| {
            let by = fix.mod_id.as_deref().unwrap_or("bn");
            format!("\t[{by}: {}]", fix.value)
        });
        let fix = fix.unwrap_or_default();
        format!("{}={}\t{values}\t{name}{fix}", option.id, option.default)
    };
    world_options(under).into_iter().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The flags hold what the player typed: a value becomes part of the
    /// setup, a default does not, and mistakes name the option in both
    /// languages. Parse some good and bad arguments.
    #[test]
    fn world_flags_check_their_values() {
        let mut flags = Flags::default();
        flags.name(Some("Blue Lake".into())).unwrap();
        flags.option(Some("CITY_SIZE=12".into())).unwrap();
        flags.option(Some("ROT_RATE = 1.0".into())).unwrap();
        let setup = flags.setup.clone().checked().unwrap();
        assert_eq!(setup.name.as_deref(), Some("Blue Lake"));
        assert_eq!(setup.options.keys().collect::<Vec<_>>(), ["CITY_SIZE"]);
        assert!(flags.name(Some("Other".into())).is_err());
        for bad in ["CITY_SIZE=3", "CITY_SIZE", "NOPE=1", "BLACK_ROAD=2"] {
            assert!(flags.option(Some(bad.into())).is_err(), "{bad}");
        }
        assert!(Flags::default().name(Some("a\nb".into())).is_err());
    }

    /// The list is the only help for the option names, so every line must
    /// have a value that the flag takes again.
    #[test]
    fn the_list_shows_values_that_the_flag_takes() {
        let list = describe(&GameOptions::default(), Language::default());
        assert!(list.len() > 60);
        for line in list {
            let default = line.split('\t').next().unwrap();
            Flags::default().option(Some(default.into())).unwrap();
        }
    }
}
