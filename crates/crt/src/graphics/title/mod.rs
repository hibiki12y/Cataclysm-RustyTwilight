//! The title screen and play share a window, renderer, audio device and
//! manual slot paths. No save is written by browsing or by a failed launch.

mod paint;
mod selection;
#[cfg(test)]
pub(super) mod tests;
use super::{key_char, with_window, Storage, Window};
use crate::{
    checkpoint::{self, Autosave, Slot},
    client::{
        slots::Slots,
        tutorial::{first as first_tutorial, resume as resume_tutorial},
    },
    controls::Session,
    mission::tutorial::{self, Wish},
    translate::{Languages, Locale, LOCALES},
};
use anyhow::{Context, Result};
use crt_core::{mods::ModPlan, Catalog, MapLibrary};
use sdl2::{
    event::{Event, WindowEvent},
    keyboard::Keycode,
    mouse::MouseButton,
    rect::Rect,
};
use selection::{Creator, Draft, Field};
use std::path::Path;

#[derive(Default, Clone, Copy, Eq, PartialEq)]
enum Page {
    #[default]
    Home,
    Create,
    Continue,
    Language,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    New,
    Tutorial,
    Load,
    Back,
    Quit,
    Language,
    Speak(usize),
    Confirm,
    Focus(usize),
    Adjust(usize, i32),
    Digit(char),
}

#[derive(Default)]
struct Title {
    page: Page,
    index: usize,
    draft: Draft,
    creator: Option<Creator>,
    error: Option<String>,
    confirm_overwrite: bool,
    buttons: Vec<(Rect, Action)>,
    cursor: (i32, i32),
    /// The page and row that the language page returns to.
    previous: (Page, usize),
}

fn load_resume_powers(
    saved: &checkpoint::Checkpoint,
    data: &mut Catalog,
    data_dir: &Path,
    plan: Option<&ModPlan>,
) -> Result<()> {
    let root = plan.and_then(|p| p.root("MagicalNights"));
    saved.powers.load(data, data_dir, root)?;
    if saved
        .campaign_rules
        .is_some_and(|r| r >= crate::mission::CampaignRules::SpellTraining)
    {
        saved.powers.load_teachers(data, data_dir, root)?;
    }
    Ok(())
}

fn title_error(
    error: anyhow::Error,
    lang: crate::view::Language,
    fallback: (&str, &str),
) -> String {
    if let Some(crate::controls::panels::Said(msg)) =
        error.downcast_ref::<crate::controls::panels::Said>()
    {
        return msg.text(lang).into();
    }
    if let Some(notice) = error.downcast_ref::<crate::compat::Notice>() {
        return notice.text(lang).into();
    }
    if error.is::<crt_core::mods::ScriptsChanged>() {
        return lang
            .text(
                "저장한 뒤에 모드의 스크립트가 바뀌었습니다. 저장할 때와 같은 모드 파일이 필요합니다",
                "The mod scripts changed after this save was written. The original mod files are required.",
            )
            .into();
    }
    if let Some(block) = error.downcast_ref::<crt_core::TakedownBlock>() {
        return crate::view::takedown_block_text(*block, lang).to_owned();
    }
    if error.is::<crt_core::SaveFault>()
        || error.is::<crt_core::LimitExceeded>()
        || error.is::<crt_core::OptionMisfit>()
        || error.is::<crt_core::AbilityOutOfRange>()
    {
        return crate::compat::translate(error, lang).to_string();
    }
    lang.text(fallback.0, fallback.1).into()
}

/// Only preparation errors can return to the menu. Propagate errors from
/// play or the final save to the caller just like direct campaign launches.
///
/// The wish says how the player left the tutorial.
struct Played(Result<()>, Option<Wish>);

struct Paths<'a> {
    data: &'a Path,
    save: Option<&'a Path>,
    auto: Option<&'a Path>,
}

pub(crate) fn run(
    data: &Path,
    locale: Option<&'static Locale>,
    save: Option<&Path>,
    auto: Option<&Path>,
) -> Result<()> {
    let paths = Paths { data, save, auto };
    let manual = save.unwrap_or_else(|| Path::new("crt-save.json"));
    let languages = Languages::new(data, None);
    with_window(data, languages, locale, manual, |window| {
        Title::default().run(window, &paths)
    })
}

impl Title {
    fn count(&self) -> usize {
        match self.page {
            Page::Home => 4,
            Page::Create => Field::ALL.len(),
            Page::Continue => 4,
            Page::Language => LOCALES.len(),
        }
    }
    fn focus(&self, delta: i32) -> Action {
        Action::Focus((self.index as i32 + delta).rem_euclid(self.count() as i32) as usize)
    }

    fn event(&mut self, event: Event) -> Option<Action> {
        use Action::*;
        match event {
            Event::Quit { .. }
            | Event::Window {
                win_event: WindowEvent::Close,
                ..
            } => Some(Quit),
            Event::MouseMotion { x, y, .. } => {
                self.cursor = (x, y);
                None
            }
            Event::MouseButtonDown {
                mouse_btn: MouseButton::Right,
                ..
            } => Some(Back),
            Event::MouseButtonDown {
                mouse_btn: MouseButton::Left,
                x,
                y,
                ..
            } => self
                .buttons
                .iter()
                .rev()
                .find_map(|(r, a)| r.contains_point((x, y)).then_some(*a)),
            Event::MouseWheel { y, .. } if y != 0 => Some(if self.page == Page::Create {
                Adjust(self.index, y.signum())
            } else {
                self.focus(-y.signum())
            }),
            Event::KeyDown {
                keycode: Some(k),
                keymod,
                repeat,
                ..
            } => {
                let create = self.page == Page::Create;
                if repeat
                    && !matches!(
                        k,
                        Keycode::UP
                            | Keycode::DOWN
                            | Keycode::LEFT
                            | Keycode::RIGHT
                            | Keycode::BACKSPACE
                    )
                {
                    return None;
                }
                match k {
                    Keycode::F2 => Some(Language),
                    Keycode::ESCAPE => Some(Back),
                    Keycode::Q => Some(Quit),
                    Keycode::N if self.page == Page::Home => Some(New),
                    Keycode::T if self.page == Page::Home => Some(Tutorial),
                    Keycode::L | Keycode::F3 if self.page == Page::Home => Some(Load),
                    Keycode::UP => Some(self.focus(-1)),
                    Keycode::DOWN | Keycode::TAB => Some(self.focus(1)),
                    Keycode::LEFT if create => Some(Adjust(self.index, -1)),
                    Keycode::RIGHT if create => Some(Adjust(self.index, 1)),
                    Keycode::PAGEUP if create => Some(Adjust(self.index, -10)),
                    Keycode::PAGEDOWN if create => Some(Adjust(self.index, 10)),
                    Keycode::RETURN | Keycode::KP_ENTER if self.page == Page::Language => {
                        Some(Speak(self.index))
                    }
                    Keycode::RETURN | Keycode::KP_ENTER => Some(Confirm),
                    _ => match key_char(k, keymod)? {
                        c @ ('0'..='9' | '\u{8}') if create && self.index == 0 => Some(Digit(c)),
                        c @ '1'..='4' if self.page == Page::Continue => {
                            Some(Focus(c as usize - '1' as usize))
                        }
                        _ => None,
                    },
                }
            }
            _ => None,
        }
    }

    /// What an action does to the menu itself. None means that it is done.
    /// `current` is the row of the language that is in use.
    fn begin(&mut self, mut action: Action, current: usize) -> Option<Action> {
        use Action::*;
        if self.page == Page::Home && action == Confirm {
            action = [New, Tutorial, Load, Quit][self.index];
        }
        self.error = None;
        if action != Confirm {
            self.confirm_overwrite = false;
        }
        // The language page leaves the draft as it is, also a typed seed.
        if !matches!(action, Digit(_) | Language) && self.page != Page::Language {
            self.draft.editing = false;
        }
        let open = self.page == Page::Language;
        match action {
            Language if !open => {
                self.previous = (self.page, self.index);
                self.page = Page::Language;
                self.index = current;
                None
            }
            Language | Back if open => {
                (self.page, self.index) = self.previous;
                None
            }
            Speak(_) if open => {
                (self.page, self.index) = self.previous;
                Some(action)
            }
            _ => Some(action),
        }
    }

    /// Turn to the page that makes a survivor, or say why it cannot open.
    fn create(&mut self, window: &mut Window, paths: &Paths) -> Result<()> {
        if self.creator.is_none() {
            self.busy(window)?;
            match Creator::load(paths.data) {
                Ok(c) => {
                    self.draft.normalize(&c);
                    self.creator = Some(c);
                }
                Err(e) => {
                    eprintln!("character data load error: {e:#}");
                    let text = window.client.language.text(
                        "캐릭터 데이터를 불러올 수 없습니다.",
                        "Cannot load character data.",
                    );
                    self.error = Some(text.into());
                    return Ok(());
                }
            }
        }
        self.page = Page::Create;
        self.index = 0;
        Ok(())
    }

    /// Whoever has no save yet finds the cursor on the tutorial.
    fn greet(&mut self, slots: &Slots, paths: &Paths) {
        let learned = tutorial::save_path(paths.save);
        let mut known = slots.paths.iter().chain([&learned]);
        if !known.any(|path| path.exists()) {
            self.index = 1;
        }
    }

    fn run(&mut self, window: &mut Window, paths: &Paths) -> Result<()> {
        use Action::*;
        self.greet(&window.client.slots, paths);
        loop {
            self.draw(window)?;
            let Some(action) = self.event(window.events.wait_event()) else {
                continue;
            };
            let current = window.client.language.locale().index();
            let Some(action) = self.begin(action, current) else {
                continue;
            };
            match action {
                Quit => break,
                Back if self.page == Page::Home => break,
                Back => {
                    self.page = Page::Home;
                    self.index = 0;
                }
                Speak(i) => {
                    window.client.speak(i);
                    window.client.persist();
                    self.error = window.client.error.take();
                }
                Language => unreachable!("begin turns the page"),
                New => self.create(window, paths)?,
                Tutorial => {
                    self.busy(window)?;
                    match self.tutorial(window, paths) {
                        Ok(Played(Ok(()), Some(wish))) => {
                            self.index = 0;
                            if wish == Wish::Create {
                                self.draft.options = tutorial::suggestion();
                                self.create(window, paths)?;
                            }
                        }
                        Ok(Played(exit, _)) => return exit,
                        Err(e) => {
                            eprintln!("{e:#}");
                            self.error = Some(e.to_string());
                        }
                    }
                }
                Load => {
                    self.page = Page::Continue;
                    self.index = window.client.slots.active;
                }
                Focus(i) => self.index = i,
                Adjust(i, d) => {
                    self.index = i;
                    self.draft
                        .change(self.creator.as_ref().expect("creation"), Field::ALL[i], d);
                }
                Digit(ch) => self.draft.digit(ch),
                Confirm => {
                    if self.page == Page::Create
                        && !self.confirm_overwrite
                        && paths.save.is_some_and(|p| p.exists())
                    {
                        self.confirm_overwrite = true;
                        continue;
                    }
                    self.busy(window)?;
                    let result = if self.page == Page::Create {
                        self.start(window, paths)
                    } else {
                        self.resume(window, paths)
                    };
                    match result {
                        Ok(Played(exit, _)) => return exit,
                        Err(e) => {
                            self.confirm_overwrite = false;
                            eprintln!("{e:#}");
                            let fallback = if self.page == Page::Create {
                                ("새 게임을 시작할 수 없습니다.", "Cannot start a new game.")
                            } else {
                                (
                                    "저장 파일을 불러올 수 없습니다.",
                                    "Cannot load the save file.",
                                )
                            };
                            self.error = Some(title_error(e, window.client.language, fallback));
                        }
                    }
                }
            }
            if let Some(audio) = &window.client.audio {
                audio.cue(&window.client.prefs, self.error.is_none());
            }
        }
        Ok(())
    }

    fn start(&self, window: &mut Window, paths: &Paths) -> Result<Played> {
        let creator = self.creator.as_ref().context("No character data")?;
        let game = creator.session(&self.draft)?;
        window.client.slots.active = 0;
        window.campaign(paths, game, &creator.data, creator.maps(), None, false)
    }

    /// The tutorial has slots of its own, beside those of the campaigns. Its
    /// progress is always kept. The wish says how the player left it.
    fn tutorial(&self, window: &mut Window, paths: &Paths) -> Result<Played> {
        let (data, maps) = crate::compat::start_maps(paths.data, None)?;
        let path = tutorial::save_path(paths.save);
        let saved = path.try_exists()?.then(|| checkpoint::load(&path));
        let saved = saved.transpose()?;
        let resuming = saved.is_some();
        let game = saved.map(|saved| resume_tutorial(saved, &data, &maps));
        let game = match game.transpose()?.flatten() {
            Some(game) => game,
            None => {
                if path.with_file_name(tutorial::FIRST_SAVE).exists() {
                    tutorial::tell_new(window.client.language);
                }
                first_tutorial(&data, &maps)?
            }
        };
        let slots = std::mem::replace(&mut window.client.slots, Slots::new(&path));
        let paths = Paths {
            data: paths.data,
            save: Some(path.as_path()),
            auto: None,
        };
        let played = window.campaign(&paths, game, &data, &maps, None, resuming);
        window.client.slots = slots;
        played
    }

    fn resume(&self, window: &mut Window, paths: &Paths) -> Result<Played> {
        let path = &window.client.slots.paths[self.index];
        let lang = window.client.language;
        let saved = checkpoint::load(path).map_err(|err| {
            let notice = if path.exists() {
                crate::controls::panels::Said(crate::messages::Message::new(
                    crate::view::marks::Tone::Danger,
                    "저장 파일 또는 백업을 불러올 수 없습니다.",
                    "Cannot read the save or its backup.",
                ))
            } else {
                crate::controls::panels::Said(crate::messages::Message::new(
                    crate::view::marks::Tone::Warn,
                    "빈 슬롯입니다. 다른 저장 파일을 선택하세요.",
                    "Empty slot. Choose a saved game.",
                ))
            };
            err.context(notice)
        })?;
        let options = crate::compat::Options::default();
        // A saved title slot can select its JSON layers. Lua campaigns
        // require a direct launch with the same explicit script approval.
        let plan = options.choose(paths.data, Some(&saved), lang)?.plan;
        if plan.is_some() {
            let root = options.directory(paths.data)?;
            for output in window
                .client
                .slots
                .paths
                .iter()
                .map(|p| p.as_path())
                .chain(paths.auto)
            {
                checkpoint::protect_inputs(output, None, Some(&root))?;
            }
        }
        let (mut data, maps) = crate::compat::start_maps(paths.data, plan.as_ref())?;
        options.add_artifacts(&mut data, Some(&saved))?;
        load_resume_powers(&saved, &mut data, paths.data, plan.as_ref())?;
        crate::mod_notice::print(&data, &[], lang);
        let data = saved.world_catalog(&data)?.unwrap_or(data);
        let game = checkpoint::restore_authorized(saved, &data, Some(&maps), &[])?;
        window.client.slots.active = self.index;
        window.campaign(paths, game, &data, &maps, plan.as_ref(), true)
    }
}

impl Window<'_, '_, '_> {
    fn campaign<'a>(
        &mut self,
        paths: &Paths,
        game: Session<'a>,
        data: &'a Catalog,
        maps: &'a MapLibrary,
        plan: Option<&ModPlan>,
        resuming: bool,
    ) -> Result<Played> {
        let manual = self.client.slots.paths[self.client.slots.active].clone();
        let mut game = game;
        let slot = Slot {
            path: &manual,
            data_dir: paths.data,
            data,
        };
        let load = resuming.then_some(manual.as_path());
        if paths.save.is_some() {
            slot.check()?;
        }
        let mut autosave = Autosave::new(&slot, paths.auto, load, &game)?;
        if self.client.slots.active != 0 {
            autosave.check_alternate(&manual, load)?;
        }
        let mut storage = Storage {
            manual: &slot,
            autosave: &mut autosave,
            maps: Some(maps),
            load,
        };
        // Nothing after this returns to the title, so the names of the mods
        // never show there.
        self.client.languages.set_mods(plan);
        let locale = self.client.language.locale();
        let (language, notices) = self.client.languages.open(locale);
        self.client.language = language;
        self.client.error = super::notice_line(&notices, language).or(self.client.error.take());
        let exit = self.play(&mut game, &mut storage).and_then(|()| {
            if game.mission.phase == crate::mission::Phase::Dead {
                return Ok(());
            }
            if paths.save.is_some() {
                autosave.save_exit_slot(&slot, self.client.slots.active_path(), load, &game)?;
            }
            autosave.save(&game)
        });
        Ok(Played(exit, game.course.and_then(|course| course.wish)))
    }
}
