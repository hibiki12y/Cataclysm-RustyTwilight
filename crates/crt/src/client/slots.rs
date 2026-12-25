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
    pub selected: Option<usize>,
    pub pending: Option<Action>,
}

impl Slots {
    pub fn new(path: &Path) -> Self {
        let paths = std::array::from_fn(|i| {
            let mut name = path.as_os_str().to_owned();
            if i > 0 {
                name.push(format!(".slot{}", i + 1));
            }
            PathBuf::from(name)
        });
        Self {
            paths,
            active: 0,
            selected: None,
            pending: None,
        }
    }

    pub fn select(&mut self, selected: Option<usize>) {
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
    /// untouched. The CLI's explicit --save still owns its exit destination.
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
        if self.selected.is_some()
            && (action == Action::Read || path.try_exists()?)
            && self.pending != Some(action)
        {
            self.pending = Some(action);
            return Ok(false);
        }
        self.pending = None;
        storage.autosave.flush()?;
        match action {
            Action::Write => {
                Slot {
                    path,
                    data: storage.manual.data,
                    data_dir: storage.manual.data_dir,
                }
                .save(game)?;
            }
            Action::Read => {
                let saved = checkpoint::load(path)?;
                let approved = game
                    .mission
                    .compatibility
                    .as_ref()
                    .map_or(&[][..], |s| s.approved_scripts());
                let restored = checkpoint::restore_authorized(
                    saved,
                    storage.manual.data,
                    storage.maps,
                    approved,
                )?;
                storage.autosave.reset_interval(&restored);
                *game = restored;
            }
        }
        self.active = index;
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
}
