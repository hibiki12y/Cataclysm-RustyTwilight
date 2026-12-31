//! BN keeps these input modes with the survivor. Record the chosen action,
//! not the search or the local travel heuristic, in the command history.
use anyhow::{ensure, Context, Result};
use crt_core::{gates, Direction, StepWarning};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use super::{attack, safe_mode, Deed, Message, Mode, Session, Tone};
use crate::{
    client::walk::Walk,
    controls::{
        direction_for_key,
        interrupt::{Distraction, Interruption, Task},
        options::SoundDisplay,
        CraftMenu,
    },
    map_notes::auto::AutoNotes,
    mission::Mission,
};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ScenarioControls {
    /// V priorities are private display preferences, independent of a live
    /// item's id and of the category or distance sort currently on screen.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) nearby_high: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) nearby_low: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) auto_travel: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) manual_combat: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) last_recipe: Option<(String, u16)>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) favorite_recipes: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) favorite_builds: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) hidden_recipes: BTreeSet<String>,
    /// Known recipes that the cursor passed. The others are marked as new.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) read_recipes: BTreeSet<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) recent_recipes: Vec<String>,
    /// The distractions that the manager turned off.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) ignored_distractions: BTreeSet<Distraction>,
    /// SOUND_DISPLAY_TYPE of the options window.
    #[serde(skip_serializing_if = "SoundDisplay::is_default")]
    pub(crate) sound_display: SoundDisplay,
    /// AUTO_NOTES and the options below it.
    #[serde(skip_serializing_if = "AutoNotes::is_default")]
    pub(crate) auto_notes: AutoNotes,
    /// The switches of the overmap.
    #[serde(skip_serializing_if = "MapView::is_default")]
    pub(crate) map_view: MapView,
    /// The BN ids of the texts on items that the survivor has read.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) lore: BTreeSet<String>,
    /// The question of the last wait that something stopped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) interrupted: Option<Interruption>,
}

/// What the overmap shows (`uistate.overmap_show_*`). Each starts as in BN.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct MapView {
    /// No mission, route or note over the terrain.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) bare: bool,
    /// The signs for the use of the land in place of the terrain.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) land_use: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) no_cities: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) no_trails: bool,
    /// Hide monster horde markers (`H`, default ON matching BN `overmap_show_hordes`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) no_hordes: bool,
    /// Show visible weather overlay (`w`, default OFF matching BN `overmap_visible_weather`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) show_weather: bool,
}

impl MapView {
    fn is_default(&self) -> bool {
        self == &Self::default()
    }

    /// Turn over the switch of this BN key. False when it is no switch.
    pub(crate) fn toggle(&mut self, key: char) -> bool {
        let switch = match key {
            'O' => &mut self.bare,
            'A' => &mut self.land_use,
            'C' => &mut self.no_cities,
            'T' => &mut self.no_trails,
            'H' => &mut self.no_hordes,
            'w' => &mut self.show_weather,
            _ => return false,
        };
        *switch = !*switch;
        true
    }
}

impl ScenarioControls {
    pub(crate) fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub(in crate::controls) fn remember_recipe(&mut self, id: String, batch: u16) {
        self.recent_recipes.retain(|previous| *previous != id);
        self.recent_recipes.insert(0, id.clone());
        self.recent_recipes.truncate(20);
        self.last_recipe = Some((id, batch));
    }

    pub(crate) fn validate(&self, mission: &Mission) -> Result<()> {
        // A BN import can save a wait question and the manager settings,
        // but cannot use the other controls of a scenario character.
        if !mission.scenario_world() && !self.is_empty() {
            let wait = Self {
                ignored_distractions: self.ignored_distractions.clone(),
                interrupted: self
                    .interrupted
                    .as_ref()
                    .filter(|q| {
                        q.kind == Distraction::Alert || q.timed_danger() || q.task == Task::Stash
                    })
                    .cloned(),
                sound_display: self.sound_display,
                ..Self::default()
            };
            ensure!(
                crate::controls::interrupt::imported_waits(mission) && self == &wait,
                "scenario controls on a legacy map"
            );
        }
        ensure!(
            !self.ignored_distractions.contains(&Distraction::Alert),
            "alarms cannot be disabled in the distractions manager"
        );
        ensure!(
            self.sound_display.is_default() && self.auto_notes.is_default()
                || mission.world.in_wave(gates::UI_WORLD_OPTIONS),
            "the options window needs newer rules"
        );
        ensure!(
            (!self.map_view.no_hordes && !self.map_view.show_weather)
                || mission.world.in_wave(gates::UI_OVERMAP_OVERLAYS),
            "overmap overlays need newer rules"
        );
        ensure!(
            self.auto_notes.switched.iter().all(|id| mission
                .world
                .map()
                .catalog()
                .extra_label(id)
                .is_some()),
            "unknown map extra in the automatic notes"
        );
        ensure!(
            self.lore
                .iter()
                .all(|id| mission.world.map().catalog().snippet(id).is_some()),
            "unknown text among the lore"
        );
        ensure!(
            !self.manual_combat || mission.world.martial_selection_enabled(),
            "manual techniques unavailable"
        );
        ensure!(
            [&self.nearby_high, &self.nearby_low]
                .into_iter()
                .all(|query| crate::controls::look::Priority::valid_query(query)),
            "invalid nearby priority"
        );
        ensure!(
            self.recent_recipes.len() <= 20
                && self.recent_recipes.iter().collect::<BTreeSet<_>>().len()
                    == self.recent_recipes.len()
                && self
                    .favorite_recipes
                    .iter()
                    .chain(&self.hidden_recipes)
                    .chain(&self.read_recipes)
                    .chain(&self.recent_recipes)
                    .all(|id| mission
                        .recipes()
                        .and_then(|catalog| catalog.get(id))
                        .is_some()),
            "invalid recipe preferences"
        );
        ensure!(
            crate::controls::homestead::browser::valid_favorites(mission, &self.favorite_builds),
            "invalid construction favorites"
        );
        ensure!(
            self.interrupted
                .as_ref()
                .map_or(true, |stopped| stopped.valid(&mission.world)),
            "invalid interrupted wait"
        );
        ensure!(
            self.interrupted
                .as_ref()
                .is_some_and(|q| q.task == Task::Sleep)
                == mission.world.sleep_danger(),
            "inconsistent sleep warning"
        );
        if let Some((recipe, batch)) = &self.last_recipe {
            ensure!(
                *batch > 0 && mission.recipes().and_then(|r| r.get(recipe)).is_some(),
                "invalid previous craft"
            );
        }
        Ok(())
    }
}

impl Session<'_> {
    pub(super) fn ignore_enemy(&mut self, allow: bool) -> Result<()> {
        if self.safe_mode.threat(&self.mission).is_none()
            || allow && self.safe_mode.rules.is_empty()
        {
            if allow {
                return self.open_panel(safe_mode::PANEL.id);
            }
            self.tell(Message::new(
                Tone::Plain,
                "무시할 적이 없습니다.",
                "No enemy to ignore.",
            ));
            return Ok(());
        }
        let key = if allow {
            safe_mode::ALLOW_SEEN
        } else {
            safe_mode::IGNORE_SEEN
        };
        self.perform(&safe_mode::PANEL, 0, Deed::Act(key))?;
        Ok(())
    }

    pub(super) fn toggle_travel(&mut self) -> Result<()> {
        let setting = &mut self.scenario_controls.auto_travel;
        *setting = !*setting;
        let (ko, en) = if *setting {
            ("자동 이동모드 켜짐!", "Auto travel mode ON!")
        } else {
            ("자동 이동모드 꺼짐!", "Auto travel mode OFF!")
        };
        self.observe_message(Message::new(Tone::Info, ko, en));
        Ok(())
    }

    pub(super) fn toggle_combat(&mut self) -> Result<()> {
        ensure!(
            self.mission.world.martial_selection_enabled(),
            "manual techniques unavailable"
        );
        let setting = &mut self.scenario_controls.manual_combat;
        *setting = !*setting;
        let (ko, en) = if *setting {
            ("수동 전투 모드 켜짐!", "Manual combat mode ON!")
        } else {
            ("수동 전투 모드 꺼짐!", "Manual combat mode OFF!")
        };
        self.observe_message(Message::new(Tone::Info, ko, en));
        Ok(())
    }

    /// BN looks ahead by one submap (SEEX) and uses just the first step of
    /// the best route. Unknown cells cannot steer us around an unseen wall.
    fn travel_key(&self, dir: Direction) -> Option<char> {
        let mut targets = [self.mission.world.player(); 12];
        let mut here = self.mission.world.player();
        for target in &mut targets {
            let Some(next) = here.neighbor(dir) else {
                break;
            };
            if self.mission.world.map().at(next).is_none() {
                break;
            }
            *target = next;
            here = next;
        }
        targets
            .into_iter()
            .rev()
            .find_map(|to| Walk::plan(self, to)?.next(self))
    }

    /// Only direct client input gets steering and the manual technique prompt.
    /// A replay, a route stride and Tab autoattack already have a resolved step.
    pub(crate) fn scenario_step(&mut self, key: char) -> Result<Option<char>> {
        let input = &self.scenario_controls;
        if self.mode != Mode::Move
            || !(input.auto_travel || input.manual_combat)
            || self.mission.phase.finished()
            || self.start_menu_visible()
            || self.autodriving().is_some()
            || self.stair_push.is_some()
            || self.stair_one_way.is_some()
            || self.theft.is_some()
            || self.mission.world.arrest_question().is_some()
            || self.mission.world.animal_work().is_some()
            || self.mission.world.pet_stash_activity().is_some()
            || self.mission.world.boarded_vehicle().is_some()
        {
            return Ok(Some(key));
        }
        let Some(dir) = direction_for_key(key) else {
            return Ok(Some(key));
        };
        let world = &self.mission.world;
        if attack::target(world, dir) {
            if input.manual_combat
                && self.safe_mode.threat(&self.mission).is_none()
                && self.prompt_attack(dir)?
            {
                return Ok(None);
            }
        } else if input.auto_travel {
            if let Some(step) = self.travel_key(dir) {
                return Ok(Some(step));
            }
            if let Some(reason) = Walk::steering_stop(self, dir) {
                self.tell(Message::new(
                    Tone::Plain,
                    reason.text(true),
                    reason.text(false),
                ));
                return Ok(None);
            }
        }
        Ok(Some(key))
    }

    /// The way of a step that BN may ask about. Safe mode stops the step
    /// earlier, and prompts and menus use the same keys for other things.
    pub(in crate::controls) fn cautious_step(&self, key: char) -> Option<Direction> {
        let world = &self.mission.world;
        if self.mode != Mode::Move
            || !self.mission.scenario_world()
            || self.mission.phase.finished()
            || self.start_menu_visible()
            || self.autodriving().is_some()
            || self.stair_push.is_some()
            || self.stair_one_way.is_some()
            || self.theft.is_some()
            || world.arrest_question().is_some()
            || world.animal_work().is_some()
            || world.pet_stash_activity().is_some()
        {
            return None;
        }
        let dir = direction_for_key(key)?;
        self.safe_mode
            .threat(&self.mission)
            .is_none()
            .then_some(dir)
    }

    /// What BN asks before the step of this key, also past the edge of the
    /// area. Only a square in sight can tell its danger.
    pub(crate) fn step_warning(&self, key: char) -> Option<StepWarning<'_>> {
        let dir = self.cautious_step(key)?;
        self.mission
            .world
            .step_warning(dir)
            .or_else(|| self.edge_step_warning(dir))
    }

    pub(super) fn recraft(&mut self) -> Result<()> {
        let Some((recipe, batch)) = &self.scenario_controls.last_recipe else {
            self.tell(Message::new(
                Tone::Plain,
                "다시 제작할 물건이 없습니다.",
                "Nothing to re-craft.",
            ));
            return Ok(());
        };
        let batch = *batch;
        ensure!(
            self.mission.world.current_craft().is_none(),
            "finish the current craft first"
        );
        let index = CraftMenu::default()
            .rows(&self.mission)
            .iter()
            .position(|r| &r.id == recipe)
            .context("the previous recipe is not available")?;
        self.begin_craft()?;
        self.crafting.index = index;
        self.crafting.batch = batch;
        let result = self.craft_key('.');
        if result.is_err() {
            self.cancel();
        }
        result?;
        self.settle()?;
        Ok(())
    }
}
