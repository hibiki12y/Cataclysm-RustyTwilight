//! World options that the player changes during a game, as on the page of the
//! current world in `options_manager::show`. They lie above the options that
//! the world began with. Only options with a rule in CRT are here.

use super::{bn_save::NativeOptions, features::subsystem::Subsystem, gates, World};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

/// An option of the current world with an effect at any time of a game.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorldSetting {
    /// ROT_RATE in hundredths, up to 10000.
    Rot,
    /// CONSTRUCTION_SCALING in percent, up to 1000.
    Construction,
    /// CRAFTING_SPEED_MULT in percent, up to 1000.
    Crafting,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(in crate::world) struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    rot: Option<u16>,
    /// The highest rate of any time of this game, once the rate has changed.
    /// It bounds the age of the food and of the bodies in a save.
    #[serde(skip_serializing_if = "Option::is_none")]
    most_rot: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    construction: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    crafting: Option<u16>,
}

impl Subsystem for Settings {
    fn wave() -> u16 {
        gates::UI_WORLD_OPTIONS
    }

    fn validate(&self, world: &World<'_>, initial: &World<'_>) -> Result<()> {
        let began = initial.world_options().rot;
        ensure!(*self != Self::default(), "empty world options");
        ensure!(
            world.world_options().valid() && world.fastest_rot_options().valid(),
            "invalid world options"
        );
        ensure!(
            self.rot.is_some() == self.most_rot.is_some()
                && self.most_rot >= self.rot
                && self.most_rot.map_or(true, |most| most >= began)
                && (self.rot.is_none() || world.food_temperature_enabled()),
            "invalid spoilage option"
        );
        Ok(())
    }
}

/// Options that a new world has had since its start. `None` keeps the rule
/// that CRT has without the option.
impl World<'_> {
    pub(in crate::world) fn asked_int(&self, name: &str) -> Option<i64> {
        self.start_options().asked_int(name, self.asks_mods())
    }

    pub(in crate::world) fn asked_bool(&self, name: &str) -> Option<bool> {
        self.start_options().asked_bool(name, self.asks_mods())
    }

    fn start_options(&self) -> &crate::GameOptions {
        self.map.catalog().options()
    }

    fn asks_mods(&self) -> bool {
        self.in_wave(gates::UI_WORLD_SETUP)
    }
}

impl World<'_> {
    /// The options of the world now: those that it began with and the
    /// changes of the player.
    pub(in crate::world) fn world_options(&self) -> NativeOptions {
        let mut options = self.first_world_options();
        if let Some(settings) = self.changed_settings() {
            options.rot = settings.rot.unwrap_or(options.rot);
            options.construction = settings.construction.unwrap_or(options.construction);
            options.crafting = settings.crafting.unwrap_or(options.crafting);
        }
        options
    }

    /// The options with the fastest spoilage that this world has ever had.
    pub(in crate::world) fn fastest_rot_options(&self) -> NativeOptions {
        let mut options = self.world_options();
        if let Some(most) = self.changed_settings().and_then(|s| s.most_rot) {
            options.rot = most;
        }
        options
    }

    fn changed_settings(&self) -> Option<&Settings> {
        self.features
            .settings
            .as_deref()
            .filter(|_| self.in_wave(gates::UI_WORLD_OPTIONS))
    }

    /// The value of an option, or None where the player cannot change it: in
    /// a game with older rules, and while a building of the old duration goes
    /// on.
    pub fn world_setting(&self, setting: WorldSetting) -> Option<u16> {
        let options = self.world_options();
        let (value, open) = match setting {
            WorldSetting::Rot => (options.rot, self.food_temperature_enabled()),
            WorldSetting::Construction => (options.construction, self.current_build().is_none()),
            WorldSetting::Crafting => (options.crafting, true),
        };
        (open && self.in_wave(gates::UI_WORLD_OPTIONS)).then_some(value)
    }

    pub fn set_world_setting(&mut self, setting: WorldSetting, value: u16) -> Result<()> {
        let Some(now) = self.world_setting(setting) else {
            anyhow::bail!("this world option cannot change now");
        };
        if now == value {
            return Ok(());
        }
        let mut next = self
            .features
            .settings
            .as_deref()
            .cloned()
            .unwrap_or_default();
        match setting {
            WorldSetting::Rot => {
                next.most_rot = next.most_rot.max(Some(now.max(value)));
                next.rot = Some(value);
            }
            WorldSetting::Construction => next.construction = Some(value),
            WorldSetting::Crafting => next.crafting = Some(value),
        }
        let before = self.features.settings.replace(Box::new(next));
        if !self.world_options().valid() {
            self.features.settings = before;
            anyhow::bail!("the value of a world option is too high");
        }
        Ok(())
    }
}
