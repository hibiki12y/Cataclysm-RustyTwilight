//! Extra slots are siblings of the CLI checkpoint. Every write uses the
//! existing atomic save policy and every load validates the entire session.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use crt_core::MapLibrary;
use serde::Serialize;

use super::{Command, Input};
use crate::{
    checkpoint::{self, Autosave, Slot},
    controls::Session,
};

pub(crate) struct Storage<'a, 'b> {
    pub manual: &'b Slot<'a>,
    pub autosave: &'b mut Autosave<'a>,
    pub maps: Option<&'a MapLibrary>,
    pub load: Option<&'b Path>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Write,
    Read,
}

pub(crate) struct Slots {
    pub paths: [PathBuf; 4],
    pub active: usize,
    /// True only after a successful manual save or load, never a pending choice.
    pub manual_chosen: bool,
    pub selected: Option<usize>,
    pub pending: Option<Action>,
    /// Cached slot occupancy refreshed on startup, slot screen open, and I/O.
    pub used: [bool; 4],
}

impl Slots {
    pub fn new(path: &Path) -> Self {
        let paths = checkpoint::Slot::paths(path);
        let used = std::array::from_fn(|i| paths[i].exists());
        Self {
            paths,
            active: 0,
            manual_chosen: false,
            selected: None,
            pending: None,
            used,
        }
    }

    /// Initialize slots with `active` matching `load` when resuming one of
    /// the four manual slots. Resuming an autosave leaves `active = 0`.
    pub fn for_load(path: &Path, load: Option<&Path>) -> Self {
        let mut slots = Self::new(path);
        if let Some(load) = load {
            let load_canon = std::fs::canonicalize(load).ok();
            if let Some(index) = slots.paths.iter().position(|candidate| {
                candidate == load
                    || load_canon.as_ref().is_some_and(|lc| {
                        std::fs::canonicalize(candidate).ok().as_ref() == Some(lc)
                    })
            }) {
                slots.active = index;
            }
        }
        slots
    }

    fn refresh_used(&mut self) {
        self.used = std::array::from_fn(|i| self.paths[i].exists());
    }

    /// Path of the currently active save slot.
    pub fn active_path(&self) -> &Path {
        &self.paths[self.active]
    }

    pub fn select(&mut self, selected: Option<usize>) {
        if selected.is_some() {
            self.refresh_used();
        }
        self.selected = selected;
        self.pending = None;
    }

    /// The slot that many rows further down, starting again at the top.
    pub fn neighbor(&self, delta: i32) -> usize {
        let index = self.selected.unwrap_or(self.active) as i32;
        (index + delta).rem_euclid(self.paths.len() as i32) as usize
    }

    /// Keys of the slot screen. It covers the game, so no other key acts.
    pub(super) fn press(&self, key: Input) -> Option<Command> {
        let slot = |index: usize| Command::Slot {
            index: u8::try_from(index).ok(),
        };
        Some(match key {
            Input::Esc => Command::Back {},
            Input::Up => slot(self.neighbor(-1)),
            Input::Down => slot(self.neighbor(1)),
            Input::Char('p' | 'P') => Command::Save {},
            Input::Char('l' | 'L') => Command::Load {},
            Input::Char(ch @ '1'..='4') => slot(ch as usize - '1' as usize),
            Input::Enter => match self.pending? {
                Action::Write => Command::Save {},
                Action::Read => Command::Load {},
            },
            _ => return None,
        })
    }

    /// A failed read leaves both the live session and the quick-save target
    /// untouched. A confirmed action selects the web exit checkpoint.
    pub fn apply<'a>(
        &mut self,
        action: Action,
        game: &mut Session<'a>,
        storage: &mut Storage<'a, '_>,
    ) -> Result<bool> {
        let index = self.selected.unwrap_or(self.active);
        let path = self.paths.get(index).context("invalid save slot")?;
        if path != storage.manual.path {
            storage.autosave.check_alternate(path, storage.load)?;
        }
        if action == Action::Read && !path.try_exists()? {
            self.used[index] = false;
            self.pending = None;
            anyhow::bail!("save slot is empty");
        }
        if self.selected.is_some()
            && (action == Action::Read || path.try_exists()?)
            && self.pending != Some(action)
        {
            self.used[index] = true;
            self.pending = Some(action);
            return Ok(false);
        }
        self.pending = None;
        storage.autosave.flush()?;
        match action {
            Action::Write => {
                let slot = Slot {
                    path,
                    data: storage.manual.data,
                    data_dir: storage.manual.data_dir,
                };
                if index == 0 {
                    storage.autosave.save_primary(&slot, game)?;
                } else {
                    storage.autosave.save_slot(&slot, game)?;
                }
            }
            Action::Read => {
                let saved = checkpoint::load(path)?;
                let tutorial = game.initial.tutorial().is_some();
                anyhow::ensure!(
                    saved.tutorial == tutorial,
                    "{} holds a {}. Choose another file",
                    path.display(),
                    if saved.tutorial {
                        "tutorial game"
                    } else {
                        "game that is not the tutorial"
                    }
                );
                let approved = game
                    .mission
                    .compatibility
                    .as_ref()
                    .map_or(&[][..], |s| s.approved_scripts());
                let export_dir = game.export_dir().map(Path::to_path_buf);
                let export_language = game.export_language();
                let data = storage.manual.data;
                let mut restored = match storage.maps.filter(|_| tutorial) {
                    Some(maps) => super::tutorial::resume(saved, data, maps)?
                        .context("this save is from the tutorial before the current one")?,
                    None => checkpoint::restore_authorized(saved, data, storage.maps, approved)?,
                };
                restored.set_export_dir(export_dir.as_deref());
                restored.set_export_language(export_language);
                storage.autosave.reset_interval(&restored);
                *game = restored;
            }
        }
        self.used[index] = true;
        self.active = index;
        self.manual_chosen = true;
        storage.autosave.set_active_slot(path);
        self.select(None);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verify a real write, a rejected read and a successful reload in one
    /// session. Restoring the clock must also restart the autosave interval.
    #[test]
    fn alternate_slots_preserve_the_live_session_and_autosave() {
        let root = std::env::temp_dir().join(format!("crt-graphics-slots-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let data = crate::tests::catalog();
        let path = root.join("manual");
        let manual = Slot {
            path: &path,
            data_dir: &root,
            data,
        };
        let mut slots = Slots::new(&path);
        let auto_path = slots.paths[3].clone();
        let mut game = Session::new(
            crate::mission::Start {
                seed: Some(42),
                survivor: Some(crt_core::Survivor::new(data)),
                ..Default::default()
            }
            .build(data, None)
            .unwrap(),
        );
        let mut autosave = Autosave::new(&manual, Some(&auto_path), None, &game).unwrap();
        let mut storage = Storage {
            manual: &manual,
            autosave: &mut autosave,
            maps: None,
            load: None,
        };
        slots.select(Some(3));
        assert!(slots.apply(Action::Write, &mut game, &mut storage).is_err());
        assert!(!auto_path.exists());
        game.replay("555").unwrap();
        let first = checkpoint::encode(data, &game).unwrap();
        slots.select(Some(1));
        assert!(slots.apply(Action::Write, &mut game, &mut storage).unwrap());
        assert_eq!(slots.active, 1);
        assert_eq!(std::fs::read(&slots.paths[1]).unwrap(), first);
        game.replay("5555").unwrap();
        let second = checkpoint::encode(data, &game).unwrap();
        slots.select(Some(2));
        std::fs::write(&slots.paths[2], b"unrelated").unwrap();
        assert!(!slots.apply(Action::Read, &mut game, &mut storage).unwrap());
        assert!(slots.apply(Action::Read, &mut game, &mut storage).is_err());
        assert_eq!(checkpoint::encode(data, &game).unwrap(), second);
        assert_eq!(slots.active, 1);
        slots.select(Some(1));
        assert!(!slots.apply(Action::Read, &mut game, &mut storage).unwrap());
        assert!(slots.apply(Action::Read, &mut game, &mut storage).unwrap());
        assert_eq!(checkpoint::encode(data, &game).unwrap(), first);
        game.replay(&"5".repeat(59)).unwrap();
        storage.autosave.after_input(&game).unwrap();
        assert!(!auto_path.exists());
        game.key('5').unwrap();
        storage.autosave.after_input(&game).unwrap();
        assert!(auto_path.is_file());
        drop(autosave);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Store a real Lua campaign, then try reading it in two sessions with
    /// identical data. Only the one started with explicit approval may load it.
    #[cfg(feature = "lua")]
    #[test]
    fn slot_selection_does_not_grant_script_permission() {
        use crate::{compat, mission::Start, view::Language};
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let options = compat::Options {
            mods: Some(vec!["speedydex".into()]),
            ..Default::default()
        };
        let plan = options
            .choose(&data_dir, None, Language::En)
            .unwrap()
            .plan
            .unwrap();
        let (data, maps) = plan.load_with_maps().unwrap();
        let start = |lua| {
            let mut mission = Start {
                campaign: true,
                seed: Some(42),
                survivor: Some(crt_core::Survivor::new(&data)),
                ..Default::default()
            }
            .prepare(&data, Some(&maps))
            .unwrap();
            let opts = compat::Options {
                lua,
                ..Default::default()
            };
            let setup = opts.setup(&data, Some(&plan), None).unwrap();
            compat::activate(
                &mut mission,
                &data,
                setup,
                opts.lua.as_deref().unwrap_or_default(),
            )
            .unwrap();
            mission.activate_start().unwrap();
            Session::new(mission)
        };
        let mut enabled = start(Some(vec!["speedydex".into()]));
        enabled.replay("d").unwrap();
        let root = std::env::temp_dir().join(format!("crt-gfx-lua-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("manual");
        let manual = Slot {
            path: &path,
            data: &data,
            data_dir: &data_dir,
        };
        let mut autosave = Autosave::new(&manual, None, None, &enabled).unwrap();
        let mut storage = Storage {
            manual: &manual,
            autosave: &mut autosave,
            maps: Some(&maps),
            load: None,
        };
        let mut slots = Slots::new(&path);
        slots.select(Some(1));
        assert!(slots
            .apply(Action::Write, &mut enabled, &mut storage)
            .unwrap());
        let original = checkpoint::encode(&data, &enabled).unwrap();
        let mut disabled = start(None);
        let before = checkpoint::encode(&data, &disabled).unwrap();
        slots.select(Some(1));
        assert!(!slots
            .apply(Action::Read, &mut disabled, &mut storage)
            .unwrap());
        let error = slots
            .apply(Action::Read, &mut disabled, &mut storage)
            .unwrap_err();
        assert!(format!("{error:#}").contains("explicit --lua-mods"));
        assert_eq!(checkpoint::encode(&data, &disabled).unwrap(), before);
        enabled.replay(".").unwrap();
        slots.select(Some(1));
        assert!(!slots
            .apply(Action::Read, &mut enabled, &mut storage)
            .unwrap());
        assert!(slots
            .apply(Action::Read, &mut enabled, &mut storage)
            .unwrap());
        assert_eq!(checkpoint::encode(&data, &enabled).unwrap(), original);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Slot suffixes preserve the full path including extensions. Re-selecting
    /// another row cancels confirmation so a click cannot overwrite that file.
    #[test]
    fn paths_and_confirmation_follow_the_selection() {
        let mut slots = Slots::new(Path::new("saves/캠페인.json"));
        assert_eq!(slots.paths[0], Path::new("saves/캠페인.json"));
        assert_eq!(slots.paths[3], Path::new("saves/캠페인.json.slot4"));
        slots.select(Some(0));
        slots.pending = Some(Action::Write);
        slots.select(Some(slots.neighbor(-1)));
        assert_eq!(slots.selected, Some(3));
        assert_eq!(slots.pending, None);
        slots.select(Some(slots.neighbor(1)));
        assert_eq!(slots.selected, Some(0));
    }

    /// What: `Slots::apply(Action::Read)` rejects cross-kind (`tutorial` vs
    /// non-tutorial) saves and preserves `Session::{export_dir, export_language}`.
    /// Why: `MEDIUM-2` prevents loading a tutorial slot into a campaign (or
    /// vice versa) and prevents diary/memorial export config from being wiped
    /// after any slot load.
    /// How: configure export dir & language on a campaign session, place a
    /// tutorial save in slot 2 and a campaign save in slot 1, assert slot 2
    /// fails leaving `game` unchanged, and assert slot 1 restores state while
    /// keeping `export_dir` and `export_language`.
    #[test]
    fn slot_load_rejects_tutorial_campaign_mismatch_and_preserves_export_settings() {
        use crate::view::Language;
        let root =
            std::env::temp_dir().join(format!("crt-slots-kind-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir(&root).unwrap();
        let (data, maps) = crate::client::tests::checkout();
        let path = root.join("manual");
        let manual = Slot {
            path: &path,
            data_dir: &root,
            data,
        };
        let mut game = Box::new(Session::new(
            crate::mission::Start {
                campaign: true,
                seed: Some(42),
                survivor: Some(crt_core::Survivor::new(data)),
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap(),
        ));
        game.set_export_dir(Some(&root));
        game.set_export_language(Language::En);

        let tutorial_bytes = {
            let tutorial_game = Box::new(crate::client::tutorial::first(data, maps).unwrap());
            checkpoint::encode(data, &tutorial_game).unwrap()
        };

        let mut slots = Slots::new(&path);
        let mut autosave = Autosave::new(&manual, None, None, &game).unwrap();
        let mut storage = Storage {
            manual: &manual,
            autosave: &mut autosave,
            maps: Some(maps),
            load: None,
        };

        // Write a campaign checkpoint to slot 1 and a tutorial checkpoint to slot 2.
        game.replay("55").unwrap();
        let campaign_bytes = checkpoint::encode(data, &game).unwrap();
        slots.select(Some(1));
        assert!(slots.apply(Action::Write, &mut game, &mut storage).unwrap());
        std::fs::write(&slots.paths[2], tutorial_bytes).unwrap();

        game.replay("555").unwrap();
        let before_mismatch = checkpoint::encode(data, &game).unwrap();

        // Loading tutorial slot 2 into non-tutorial session must fail.
        slots.select(Some(2));
        assert!(!slots.apply(Action::Read, &mut game, &mut storage).unwrap());
        let err = slots
            .apply(Action::Read, &mut game, &mut storage)
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("tutorial game"),
            "unexpected mismatch error: {err:#}"
        );
        assert_eq!(checkpoint::encode(data, &game).unwrap(), before_mismatch);
        assert_eq!(game.export_dir(), Some(root.as_path()));
        assert_eq!(game.export_language(), Language::En);

        // Loading matching campaign slot 1 succeeds and preserves export settings.
        slots.select(Some(1));
        assert!(!slots.apply(Action::Read, &mut game, &mut storage).unwrap());
        assert!(slots.apply(Action::Read, &mut game, &mut storage).unwrap());
        assert_eq!(checkpoint::encode(data, &game).unwrap(), campaign_bytes);
        assert_eq!(game.export_dir(), Some(root.as_path()));
        assert_eq!(game.export_language(), Language::En);

        drop(autosave);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// What: reading an empty save slot fails immediately without setting `pending`.
    /// Why: players should not be asked to confirm discarding progress for a slot
    /// that has no save file on disk.
    /// How: point `Slots` at an empty temp dir, select slot 1, call `apply(Read)`,
    /// and assert an immediate error with `pending == None` and `active == 0`.
    #[test]
    fn empty_slot_read_fails_immediately_without_pending() {
        let root = std::env::temp_dir().join(format!("crt-slots-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir(&root).unwrap();
        let data = crate::tests::catalog();
        let path = root.join("manual");
        let manual = Slot {
            path: &path,
            data_dir: &root,
            data,
        };
        let mut slots = Slots::new(&path);
        let mut game = Session::new(
            crate::mission::Start {
                seed: Some(42),
                survivor: Some(crt_core::Survivor::new(data)),
                ..Default::default()
            }
            .build(data, None)
            .unwrap(),
        );
        let mut autosave = Autosave::new(&manual, None, None, &game).unwrap();
        let mut storage = Storage {
            manual: &manual,
            autosave: &mut autosave,
            maps: None,
            load: None,
        };
        slots.select(Some(1));
        let err = slots
            .apply(Action::Read, &mut game, &mut storage)
            .unwrap_err();
        assert!(format!("{err:#}").contains("empty"), "got: {err:#}");
        assert_eq!(slots.pending, None);
        assert_eq!(slots.active, 0);
        drop(autosave);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// What: switching active slots by either loading slot 2 or saving to an
    /// empty slot 2 redirects normal exit saving to slot 2, leaving slot 1 and
    /// its backup untouched; `for_load` also activates the resumed manual slot
    /// while leaving an autosave on slot 0.
    /// Why: covers `#295` (SDL/direct exit saves to active slot) and `#320`.
    /// How: exercise both `Action::Read` and empty `Action::Write` on slot 2,
    /// call `Autosave::save_exit_slot`, and verify exact file bytes on disk.
    #[test]
    fn switching_slots_redirects_exit_save_and_for_load_sets_active() {
        let root =
            std::env::temp_dir().join(format!("crt-slots-exit-switch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let data = crate::tests::catalog();
        let path = root.join("trip.json");
        let bak_path = root.join("trip.json.bak");
        let auto_path = root.join("auto.json");
        let manual = Slot {
            path: &path,
            data_dir: &data_dir,
            data,
        };
        let mut game_s1 = Session::new(
            crate::mission::Start {
                seed: Some(42),
                survivor: Some(crt_core::Survivor::new(data)),
                ..Default::default()
            }
            .build(data, None)
            .unwrap(),
        );
        manual.save(&game_s1).unwrap();
        let s1_prev = std::fs::read(&path).unwrap();
        game_s1.replay(".").unwrap();
        manual.save(&game_s1).unwrap();
        let s1_bytes = std::fs::read(&path).unwrap();
        let s1_bak = std::fs::read(&bak_path).unwrap();
        assert_eq!(s1_bak, s1_prev);

        // Case 1: load existing slot 2, advance one turn, exit-save writes slot 2 only.
        let mut slots = Slots::for_load(&path, Some(&path));
        assert_eq!(slots.active, 0);
        let mut game_s2 = Session::new(
            crate::mission::Start {
                seed: Some(77),
                survivor: Some(crt_core::Survivor::new(data)),
                ..Default::default()
            }
            .build(data, None)
            .unwrap(),
        );
        game_s2.replay("..").unwrap();
        std::fs::write(&slots.paths[1], checkpoint::encode(data, &game_s2).unwrap()).unwrap();

        let mut autosave = Autosave::new(&manual, None, Some(&path), &game_s1).unwrap();
        let mut storage = Storage {
            manual: &manual,
            autosave: &mut autosave,
            maps: None,
            load: Some(&path),
        };
        slots.select(Some(1));
        assert!(!slots
            .apply(Action::Read, &mut game_s1, &mut storage)
            .unwrap());
        assert!(slots
            .apply(Action::Read, &mut game_s1, &mut storage)
            .unwrap());
        assert_eq!(slots.active, 1);
        game_s1.replay(".").unwrap();
        let expected_s2 = checkpoint::encode(data, &game_s1).unwrap();
        let active = storage.autosave.active_slot().unwrap_or(manual.path);
        assert_eq!(active, slots.paths[1].as_path());
        storage
            .autosave
            .save_exit_slot(&manual, active, storage.load, &game_s1)
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), s1_bytes);
        assert_eq!(std::fs::read(&bak_path).unwrap(), s1_bak);
        assert_eq!(std::fs::read(&slots.paths[1]).unwrap(), expected_s2);

        // Case 2: save into empty slot 2, advance one turn, exit-save writes slot 2 only.
        std::fs::remove_file(&slots.paths[1]).unwrap();
        let mut live = Session::new(
            crate::mission::Start {
                seed: Some(42),
                survivor: Some(crt_core::Survivor::new(data)),
                ..Default::default()
            }
            .build(data, None)
            .unwrap(),
        );
        live.replay(".").unwrap();
        let mut autosave2 = Autosave::new(&manual, None, Some(&path), &live).unwrap();
        let mut storage2 = Storage {
            manual: &manual,
            autosave: &mut autosave2,
            maps: None,
            load: Some(&path),
        };
        let mut slots2 = Slots::new(&path);
        assert!(!slots2.used[1]);
        slots2.select(Some(1));
        assert!(slots2
            .apply(Action::Write, &mut live, &mut storage2)
            .unwrap());
        assert!(slots2.used[1]);
        live.replay(".").unwrap();
        let expected_empty_s2 = checkpoint::encode(data, &live).unwrap();
        let active2 = storage2.autosave.active_slot().unwrap_or(manual.path);
        assert_eq!(active2, slots2.paths[1].as_path());
        storage2
            .autosave
            .save_exit_slot(&manual, active2, storage2.load, &live)
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), s1_bytes);
        assert_eq!(std::fs::read(&bak_path).unwrap(), s1_bak);
        assert_eq!(std::fs::read(&slots2.paths[1]).unwrap(), expected_empty_s2);

        // `for_load` selects matching manual slot (including non-canonical form)
        // and leaves autosave at slot 0.
        let non_canon = root.join(".").join("trip.json.slot2");
        assert_eq!(Slots::for_load(&path, Some(&non_canon)).active, 1);
        assert_eq!(Slots::for_load(&path, Some(&auto_path)).active, 0);
        assert!(!Slots::for_load(&path, Some(&auto_path)).manual_chosen);

        drop(autosave2);
        drop(autosave);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
