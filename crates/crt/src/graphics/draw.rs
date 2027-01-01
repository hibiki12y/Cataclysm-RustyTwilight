//! Localized HUD and clickable controls. Everything on them comes from the
//! snapshot, the look of this picture and the settings of the window.

use std::{collections::HashMap, path::Path};

use anyhow::Result;
use sdl2::{
    pixels::Color,
    rect::Rect,
    render::{Texture, TextureCreator, WindowCanvas},
    ttf::{Font, Sdl2TtfContext},
    video::WindowContext,
};

use super::{
    atlas::Atlas, map_rect, terrain::Look, Client, Command, Mode, Viewport, TILESETS, ZOOMS,
};
use crate::client::{
    slots::Action,
    status::{Route, SlotState},
    Command as Request,
};
use crate::translate::LOCALES;
use crate::view::{
    actions::key_name,
    graphical::heading,
    marks::Tone,
    question::Prompt,
    screen::{plain, Line},
    snapshot::{Gauge, Pace, Snapshot},
    tutorial::GoalPanel,
};

pub(super) const WIDTH: u32 = 1280;
pub(super) const HEIGHT: u32 = 800;
pub(super) const AMBER: Color = Color::RGB(255, 185, 105);
pub(super) const AQUA: Color = Color::RGB(111, 218, 201);
pub(super) const WHITE: Color = Color::RGB(231, 237, 232);
pub(super) const RED: Color = Color::RGB(252, 118, 101);
pub(super) const MUTED: Color = Color::RGB(153, 174, 183);
const BLUE: Color = Color::RGB(120, 170, 255);
pub(super) const LINE: Color = Color::RGB(54, 73, 81);
pub(super) const PANEL: Color = Color::RGB(25, 35, 41);
pub(super) const BUTTON: Color = Color::RGB(36, 50, 57);
pub(super) const RUST: Color = Color::RGB(250, 132, 75);

/// The buttons over the map: smaller, larger, centre and kind of camera.
/// They hide the squares below them from the mouse.
pub(super) fn map_buttons() -> [Rect; 4] {
    [(35, 41), (81, 41), (127, 103), (235, 117)].map(|(x, width)| Rect::new(x, 99, width, 32))
}

impl From<Tone> for Color {
    fn from(tone: Tone) -> Self {
        match tone {
            Tone::Plain => WHITE,
            Tone::Good => AQUA,
            Tone::Warn => AMBER,
            Tone::Danger => RED,
            Tone::Muted => MUTED,
            Tone::Info => BLUE,
        }
    }
}

pub(super) struct Display<'tex, 'ttf> {
    pub(super) canvas: WindowCanvas,
    creator: &'tex TextureCreator<WindowContext>,
    pub(super) atlas: Atlas<'tex>,
    pub(super) tileset: usize,
    pub(super) view: Option<Viewport>,
    /// Columns and rows of the map that was drawn last.
    pub(super) size: (u16, u16),
    pub(super) buttons: Vec<(Rect, Command)>,
    fonts: [Font<'ttf, 'static>; 4],
    cache: HashMap<(usize, String), Texture<'tex>>,
    mouse: (i32, i32),
}

impl<'tex, 'ttf> Display<'tex, 'ttf> {
    pub(super) fn new(
        canvas: WindowCanvas,
        creator: &'tex TextureCreator<WindowContext>,
        ttf: &'ttf Sdl2TtfContext,
        root: &Path,
        tileset: usize,
    ) -> Result<Self> {
        let font = root.join("data/font/unifont.ttf");
        let fonts = [
            ttf.load_font(&font, 16).map_err(anyhow::Error::msg)?,
            ttf.load_font(&font, 20).map_err(anyhow::Error::msg)?,
            ttf.load_font(&font, 28).map_err(anyhow::Error::msg)?,
            ttf.load_font(&font, 64).map_err(anyhow::Error::msg)?,
        ];
        let atlas = Atlas::load(creator, &root.join("gfx").join(TILESETS[tileset]))?;
        Ok(Self {
            canvas,
            creator,
            atlas,
            tileset,
            buttons: Vec::new(),
            view: None,
            size: (0, 0),
            fonts,
            cache: HashMap::new(),
            mouse: (-1, -1),
        })
    }

    pub(super) fn set_tiles(&mut self, root: &Path, index: usize) -> Result<()> {
        self.atlas = Atlas::load(self.creator, &root.join("gfx").join(TILESETS[index]))?;
        self.tileset = index;
        Ok(())
    }

    pub(super) fn fill(&mut self, r: Rect, color: Color) -> Result<()> {
        self.canvas.set_draw_color(color);
        self.canvas.fill_rect(r).map_err(anyhow::Error::msg)
    }

    pub(super) fn border(&mut self, r: Rect, color: Color) -> Result<()> {
        self.canvas.set_draw_color(color);
        self.canvas.draw_rect(r).map_err(anyhow::Error::msg)
    }

    // Cache the white glyph run once and tint it per draw. Limiting the
    // cache also bounds memory consumption when typing changing search terms.
    fn label(
        &mut self,
        r: Rect,
        size: usize,
        text: &str,
        color: Color,
        center: bool,
    ) -> Result<()> {
        if text.trim().is_empty() {
            return Ok(());
        }
        if self.cache.len() >= 512 {
            self.cache.clear();
        }
        let key = (size, text.to_owned());
        let texture = match self.cache.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let surface = self.fonts[size].render(text).blended(Color::WHITE)?;
                entry.insert(self.creator.create_texture_from_surface(&surface)?)
            }
        };
        texture.set_color_mod(color.r, color.g, color.b);
        let query = texture.query();
        let width = query.width.min(r.width());
        let height = query.height.min(r.height());
        let x = if center {
            r.center().x - (width / 2) as i32
        } else {
            r.x()
        };
        let y = r.center().y - (height / 2) as i32;
        self.canvas
            .copy(texture, None, Rect::new(x, y, width, height))
            .map_err(anyhow::Error::msg)
    }

    pub(super) fn center(&mut self, r: Rect, size: usize, text: &str, color: Color) -> Result<()> {
        self.label(r, size, text, color, true)
    }

    pub(super) fn text(
        &mut self,
        x: i32,
        y: i32,
        max_width: u32,
        size: usize,
        text: &str,
        color: Color,
    ) -> Result<()> {
        self.label(Rect::new(x, y, max_width, 32), size, text, color, false)
    }

    fn button(&mut self, r: Rect, cmd: Command, label: &str) -> Result<()> {
        let hover = r.contains_point(self.mouse);
        self.buttons.push((r, cmd));
        self.fill(
            r,
            if hover {
                Color::RGB(54, 78, 82)
            } else {
                BUTTON
            },
        )?;
        self.border(r, if hover { AQUA } else { LINE })?;
        let inner = Rect::new(r.x() + 6, r.y(), r.width() - 12, r.height());
        self.center(inner, 0, label, if hover { AQUA } else { WHITE })
    }

    fn header(&mut self, client: &Client, shown: &Snapshot, objective: &str) -> Result<()> {
        let tr = |ko, en| client.language.text(ko, en);
        self.fill(Rect::new(20, 17, 38, 30), RUST)?;
        for i in 0..3 {
            self.fill(Rect::new(20, 31 + i * 5, 38, 2), PANEL)?;
        }
        self.text(74, 15, 240, 2, "RUSTY TWILIGHT", WHITE)?;
        self.text(20, 48, 918, 1, objective.trim(), AMBER)?;
        let season_label = |season: crt_core::Season| match (season, client.language.korean()) {
            (crt_core::Season::Spring, true) => "봄",
            (crt_core::Season::Summer, true) => "여름",
            (crt_core::Season::Autumn, true) => "가을",
            (crt_core::Season::Winter, true) => "겨울",
            (crt_core::Season::Spring, false) => "Spr",
            (crt_core::Season::Summer, false) => "Sum",
            (crt_core::Season::Autumn, false) => "Aut",
            (crt_core::Season::Winter, false) => "Win",
        };
        if let Some(clock) = shown.hud.clock {
            let day = if client.language.korean() {
                format!(
                    "{}년차 {} {}일",
                    clock.year,
                    season_label(clock.season),
                    clock.day
                )
            } else {
                format!(
                    "Y{} {} D{:02}",
                    clock.year,
                    season_label(clock.season),
                    clock.day
                )
            };
            self.text(
                397,
                15,
                260,
                1,
                &format!(
                    "{day}   {:02}:{:02}:{:02}",
                    clock.hour, clock.minute, clock.second
                ),
                AQUA,
            )?;
        } else if let Some(approx) = &shown.hud.approx_clock {
            let day = if client.language.korean() {
                format!(
                    "{}년차 {} {}일",
                    approx.year,
                    season_label(approx.season),
                    approx.day
                )
            } else {
                format!(
                    "Y{} {} D{:02}",
                    approx.year,
                    season_label(approx.season),
                    approx.day
                )
            };
            self.text(397, 15, 260, 1, &format!("{day}   {}", approx.label), AQUA)?;
        }
        if let Some(seed) = shown.hud.seed {
            self.text(
                666,
                15,
                165,
                0,
                &format!("{}  {seed}", tr("시드", "SEED")),
                MUTED,
            )?;
        }
        self.button(
            Rect::new(843, 12, 95, 30),
            Command::Slots,
            tr("F3  슬롯", "F3  Slots"),
        )?;
        self.button(
            Rect::new(960, 24, 95, 38),
            Command::Save,
            &format!(
                "P {} ·{}",
                tr("저장", "Save"),
                shown.status.slots.active + 1
            ),
        )?;
        self.button(
            Rect::new(1063, 24, 90, 38),
            Command::Language,
            tr("F2  언어", "F2  Lang"),
        )?;
        self.button(
            Rect::new(1161, 24, 99, 38),
            Command::Settings,
            tr("F1  설정", "F1  Setup"),
        )
    }

    fn gauge(&mut self, y: i32, label: &str, gauge: Gauge, color: Color) -> Result<()> {
        let Gauge { value, max } = gauge;
        self.text(978, y, 102, 1, label, WHITE)?;
        self.text(1114, y, 132, 0, &format!("{value} / {max}"), color)?;
        self.fill(Rect::new(978, y + 33, 264, 7), LINE)?;
        let width = (264 * u64::from(value.min(max)) / u64::from(max.max(1))) as u32;
        if width > 0 {
            self.fill(Rect::new(978, y + 33, width, 7), color)?;
        }
        Ok(())
    }

    fn sidebar(&mut self, client: &Client, shown: &Snapshot, look: &Look) -> Result<()> {
        let tr = |ko, en| client.language.text(ko, en);
        let hud = &shown.hud;
        let player = shown.scene.player.at;
        self.fill(Rect::new(960, 86, 300, 600), PANEL)?;
        self.fill(Rect::new(960, 86, 4, 34), RUST)?;
        self.text(978, 87, 117, 1, tr("생존자", "SURVIVOR"), AMBER)?;
        self.text(
            1122,
            87,
            118,
            0,
            &format!("X{}  Y{}", player.x, player.y),
            MUTED,
        )?;
        self.gauge(
            131,
            tr("생명력", "Health"),
            hud.health,
            if hud.health.value <= 25 { RED } else { AQUA },
        )?;
        if let Some(stamina) = hud.stamina {
            self.gauge(181, tr("지구력", "Stamina"), stamina, AMBER)?;
        }
        let walk = |pace, speed: u32| format!("{pace}     {}  {speed}", tr("속도", "Speed"));
        let pace = match hud.pace {
            Pace::Passenger { speed: 0, .. } => {
                tr("동승 중   $B 하차", "Passenger   $B exit").into()
            }
            Pace::Passenger { speed, .. } => format!(
                "{} {speed:+}   $B",
                tr("동승 중   속도", "Passenger   speed")
            ),
            Pace::Driving {
                heading: facing,
                speed,
                engine,
                charge,
            } => {
                let engine = if engine {
                    tr("시동 켬", "Engine on")
                } else {
                    tr("시동 끔", "Engine off")
                };
                format!("{} {speed:+}   {engine}   {charge} kJ", heading(facing))
            }
            Pace::Running { speed } => walk(tr("달리기", "Running"), speed),
            Pace::Walking { speed } => walk(tr("걷기", "Walking"), speed),
        };
        let (pace_y, needs_y) = if let Some(mana) = hud.mana {
            self.text(
                978,
                221,
                264,
                0,
                &format!("{}    {} / {}", tr("마나", "Mana"), mana.value, mana.max),
                BLUE,
            )?;
            (245, 269)
        } else {
            (230, 260)
        };
        self.text(978, pace_y, 264, 0, &pace, WHITE)?;
        if let Some(n) = hud.needs {
            for (i, (title, value)) in [
                (tr("허기", "Hunger"), n.hunger),
                (tr("갈증", "Thirst"), n.thirst),
                (tr("피로", "Fatigue"), n.fatigue),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 978 + i as i32 * 90;
                self.text(x, needs_y, 85, 0, title, MUTED)?;
                self.text(x, needs_y + 24, 85, 1, &value.to_string(), WHITE)?;
            }
        }
        self.fill(Rect::new(978, 326, 264, 1), LINE)?;
        self.text(
            978,
            336,
            258,
            0,
            &format!(
                "{}    {}, {}",
                tr("살펴보기", "INSPECT"),
                look.at.x,
                look.at.y
            ),
            AQUA,
        )?;
        self.text(978, 362, 264, 1, &look.text, WHITE)?;
        self.fill(Rect::new(978, 404, 264, 1), LINE)?;
        self.text(978, 412, 264, 0, tr("행동", "ACTIONS"), MUTED)?;
        let items = &shown.actions;
        let pages = items.len().div_ceil(10).max(1);
        let page = client.page % pages;
        if pages > 1 {
            self.button(
                Rect::new(1109, 410, 135, 32),
                Command::Actions,
                &format!("F4 {} {}/{}", tr("더 보기", "More"), page + 1, pages),
            )?;
        }
        for (i, item) in items.iter().skip(page * 10).take(10).enumerate() {
            let slot = i as i32;
            // Only the keys of the map can be reassigned.
            let own = matches!(item.pick, Request::Key { .. } | Request::Choose { .. })
                && (shown.mode != Mode::Move || !shown.map);
            let shortcut = item
                .key
                .map(|key| if own { key } else { client.prefs.shortcut(key) });
            let label = match shortcut {
                Some('\u{8}') => format!("←  {}", item.label),
                Some(key) => format!("{}  {}", key_name(key, items), item.label),
                None => item.label.clone(),
            };
            self.button(
                Rect::new(976 + slot % 2 * 138, 450 + slot / 2 * 45, 130, 37),
                Command::Send(item.pick.clone()),
                &label,
            )?;
        }
        Ok(())
    }

    fn modal(&mut self, client: &Client, shown: &Snapshot) -> Result<()> {
        let tr = |ko, en| client.language.text(ko, en);
        self.fill(map_rect(), PANEL)?;
        // An empty last row takes no room.
        let rows = match shown.screen.body.as_slice() {
            [rest @ .., last] if last.line.is_empty() => rest,
            rows => rows,
        };
        let step = (535 / rows.len().max(1) as i32).min(26);
        for (i, row) in rows.iter().enumerate() {
            let y = 94 + i as i32 * step;
            let selected = row.selected;
            let color = if i == 0 {
                AMBER
            } else if selected {
                AQUA
            } else if i + 2 >= rows.len() {
                MUTED
            } else {
                WHITE
            };
            let area = Rect::new(31, y, 902, step as u32);
            let entry = row.pick.is_some();
            if let Some(pick) = &row.pick {
                self.buttons.push((area, Command::Send(pick.clone())));
            }
            if selected || entry && area.contains_point(self.mouse) {
                self.fill(area, BUTTON)?;
                if selected {
                    self.fill(Rect::new(31, y, 3, step as u32), AQUA)?;
                }
            }
            self.label(
                Rect::new(42, y, 884, step as u32),
                1,
                plain(&row.line).trim_end(),
                color,
                false,
            )?;
        }
        for (i, item) in shown.navigation.iter().enumerate() {
            let label = match item.key {
                Some(key) => format!("{} {}", key.to_ascii_uppercase(), item.label),
                None => item.label.clone(),
            };
            self.button(
                Rect::new(36 + i as i32 * 125, 638, 116, 35),
                Command::Send(item.pick.clone()),
                &label,
            )?;
        }
        self.button(
            Rect::new(797, 638, 131, 35),
            Command::Back,
            tr("Esc  돌아가기", "Esc  Back"),
        )
    }

    /// The main menu over the dimmed game. A frame marks the cursor.
    fn main_menu(&mut self, client: &Client, cursor: usize) -> Result<()> {
        let tr = |ko, en| client.language.text(ko, en);
        self.buttons.clear();
        self.fill(Rect::new(0, 0, WIDTH, HEIGHT), Color::RGBA(5, 11, 15, 205))?;
        self.fill(Rect::new(440, 200, 400, 420), PANEL)?;
        self.border(Rect::new(440, 200, 400, 420), LINE)?;
        self.fill(Rect::new(440, 200, 400, 4), RUST)?;
        self.text(476, 224, 328, 2, tr("메인 메뉴", "Main menu"), AMBER)?;
        for (index, entry) in super::main_menu(client.language).into_iter().enumerate() {
            let area = Rect::new(476, 276 + index as i32 * 54, 328, 44);
            self.button(area, entry.pick, entry.label)?;
            if index == cursor {
                self.border(area, AMBER)?;
            }
        }
        self.button(
            Rect::new(528, 562, 224, 38),
            Command::Back,
            tr("Esc  닫기", "Esc  Close"),
        )
    }

    /// How to do the goal of now, on a strip at the top of the map.
    fn goals(&mut self, goals: &GoalPanel) -> Result<()> {
        let advice = goals.advice();
        let lines = advice
            .lines()
            .flat_map(|line| crate::view::panels::wrap(line, 96));
        let lines: Vec<_> = lines.take(5).collect();
        let height = 16 + lines.len() as u32 * 22;
        self.fill(Rect::new(20, 84, 800, height), Color::RGBA(5, 11, 15, 205))?;
        self.fill(Rect::new(20, 84, 4, height), RUST)?;
        for (i, line) in lines.iter().enumerate() {
            self.text(36, 92 + i as i32 * 22, 772, 0, line, WHITE)?;
        }
        Ok(())
    }

    /// The question over the dimmed game. Its answers are the only buttons.
    fn question(&mut self, prompt: &Prompt) -> Result<()> {
        self.buttons.clear();
        self.fill(Rect::new(0, 0, WIDTH, HEIGHT), Color::RGBA(5, 11, 15, 205))?;
        self.fill(Rect::new(340, 270, 600, 250), PANEL)?;
        self.border(Rect::new(340, 270, 600, 250), LINE)?;
        self.fill(Rect::new(340, 270, 600, 4), RUST)?;
        self.text(376, 296, 528, 2, &prompt.title, AMBER)?;
        self.text(376, 344, 528, 1, &prompt.detail, WHITE)?;
        for (index, answer) in prompt.answers.iter().enumerate() {
            let area = Rect::new([376, 652][index], 398, 252, 50);
            let key = answer.key.map_or(' ', |key| key.to_ascii_uppercase());
            self.button(
                area,
                Command::Send(answer.pick.clone()),
                &format!("{key}  {}", answer.label),
            )?;
            if prompt.chosen == Some(index) {
                self.border(area, AQUA)?;
            }
        }
        self.text(376, 468, 528, 0, prompt.hint, MUTED)
    }

    /// The files keep their names in the window. The snapshot has no path.
    fn slots(&mut self, client: &Client, state: &SlotState, selected: usize) -> Result<()> {
        let tr = |ko, en| client.language.text(ko, en);
        self.buttons.clear();
        self.fill(Rect::new(0, 0, WIDTH, HEIGHT), Color::RGBA(5, 11, 15, 205))?;
        self.fill(Rect::new(230, 121, 820, 558), PANEL)?;
        self.fill(Rect::new(230, 121, 820, 4), RUST)?;
        self.text(270, 151, 480, 2, tr("저장 슬롯", "Save slots"), AMBER)?;
        self.button(
            Rect::new(867, 150, 144, 38),
            Command::Back,
            tr("Esc  돌아가기", "Esc  Back"),
        )?;
        self.text(
            270,
            196,
            741,
            0,
            tr(
                "1–4 선택    저장 또는 불러온 슬롯이 P 빠른 저장 대상이 됩니다.",
                "Select 1–4. Saving or loading a slot makes it the P quick-save destination.",
            ),
            WHITE,
        )?;
        let used = state.used.unwrap_or_default();
        for (index, path) in client.slots.paths.iter().enumerate() {
            let y = 247 + index as i32 * 64;
            let area = Rect::new(270, y, 741, 53);
            let active = if index == state.active { " P" } else { "" };
            let title = path.file_name().unwrap_or_default().to_string_lossy();
            let status = if used[index] {
                tr("저장됨", "Saved")
            } else {
                tr("비어 있음", "Empty")
            };
            self.buttons.push((area, Command::Select(index)));
            self.fill(area, BUTTON)?;
            if selected == index || area.contains_point(self.mouse) {
                self.border(area, if selected == index { AQUA } else { MUTED })?;
            }
            self.text(290, y + 10, 72, 1, &format!("{}{active}", index + 1), AQUA)?;
            self.text(367, y + 10, 510, 1, &title, WHITE)?;
            self.text(898, y + 10, 92, 0, status, MUTED)?;
        }
        let note = match state.pending {
            Some(Action::Write) => tr(
                "기존 저장을 덮어씁니다. Enter로 확인하세요.",
                "Overwrite this save? Press Enter to confirm.",
            ),
            Some(Action::Read) => tr(
                "저장하지 않은 진행이 사라집니다. Enter로 확인하세요.",
                "Discard unsaved progress? Press Enter to load.",
            ),
            None => tr(
                "시작 시 --save를 지정하면 종료할 때 1번에도 저장됩니다.",
                "With --save, quitting also writes slot 1.",
            ),
        };
        self.text(
            270,
            508,
            741,
            0,
            client.error.as_deref().unwrap_or(note),
            if client.error.is_some() { RED } else { AMBER },
        )?;
        self.button(
            Rect::new(270, 568, 354, 55),
            Command::Save,
            tr("P  저장", "P  Save"),
        )?;
        self.button(
            Rect::new(657, 568, 354, 55),
            Command::Load,
            tr("L  불러오기", "L  Load"),
        )?;
        Ok(())
    }

    /// The 13 languages over the game, the settings or the slots. Nothing
    /// below it can be clicked.
    fn languages(&mut self, client: &Client, cursor: usize) -> Result<()> {
        let tr = |ko, en| client.language.text(ko, en);
        self.buttons.clear();
        self.fill(Rect::new(0, 0, WIDTH, HEIGHT), Color::RGBA(5, 11, 15, 195))?;
        let panel = Rect::new(340, 110, 600, 580);
        self.fill(panel, PANEL)?;
        self.border(panel, LINE)?;
        self.fill(Rect::new(340, 110, 600, 4), RUST)?;
        self.text(376, 136, 528, 2, tr("표시언어", "Language"), AMBER)?;
        let current = client.language.locale().index();
        for (i, locale) in LOCALES.iter().enumerate() {
            let x = 376 + (i / 7) as i32 * 276;
            let area = Rect::new(x, 190 + (i % 7) as i32 * 58, 252, 46);
            self.button(area, Command::Speak(i), locale.name)?;
            if i == current {
                self.border(area, AQUA)?;
                self.fill(Rect::new(x, area.y(), 4, area.height()), AQUA)?;
            } else if i == cursor {
                self.border(area, AMBER)?;
            }
        }
        let code = client.language.locale().id;
        let files = client.language.has_files();
        let line = match code {
            "en_US" => "",
            "ko_KR" if files => "",
            "ko_KR" => "번역 파일이 없어 일부 이름은 영어로 나옵니다.",
            _ if files => "Screen text is in English.",
            _ => "No translation file. Names stay in English.",
        };
        self.text(376, 610, 528, 0, line, MUTED)?;
        self.button(
            Rect::new(528, 640, 224, 38),
            Command::Back,
            tr("Esc  닫기", "Esc  Close"),
        )
    }

    fn settings(&mut self, client: &Client) -> Result<()> {
        let tr = |ko, en| client.language.text(ko, en);
        let on = |v| if v { tr("켬", "On") } else { tr("끔", "Off") };
        let prefs = &client.prefs;
        self.buttons.clear();
        self.fill(Rect::new(0, 0, WIDTH, HEIGHT), Color::RGBA(5, 11, 15, 195))?;
        self.fill(Rect::new(260, 70, 760, 660), PANEL)?;
        self.border(Rect::new(260, 70, 760, 660), LINE)?;
        self.fill(Rect::new(260, 70, 760, 4), RUST)?;
        self.text(302, 94, 500, 2, tr("환경 설정", "Settings"), AMBER)?;
        self.button(
            Rect::new(841, 95, 138, 36),
            Command::Back,
            tr("Esc  돌아가기", "Esc  Back"),
        )?;
        self.text(302, 151, 300, 1, tr("화면과 조작", "DISPLAY"), AQUA)?;
        self.text(
            654,
            151,
            325,
            1,
            tr("오디오와 카메라", "AUDIO & CAMERA"),
            AQUA,
        )?;
        self.button(
            Rect::new(302, 194, 320, 42),
            Command::Tiles,
            &format!(
                "F6  {}  {}/{}",
                if self.atlas.projection == super::Projection::Isometric {
                    tr("HitButton 등각", "HitButton iso")
                } else {
                    TILESETS[prefs.tiles]
                },
                prefs.tiles + 1,
                TILESETS.len()
            ),
        )?;
        self.button(Rect::new(302, 249, 80, 42), Command::Zoom(-1), "-")?;
        self.center(
            Rect::new(382, 249, 160, 42),
            0,
            &format!("{} {} px", tr("타일", "Tiles"), ZOOMS[prefs.zoom]),
            WHITE,
        )?;
        self.button(Rect::new(542, 249, 80, 42), Command::Zoom(1), "+")?;
        self.button(
            Rect::new(302, 304, 320, 42),
            Command::Motion,
            &format!(
                "{}  {}",
                tr("카메라 애니메이션", "Camera animation"),
                on(prefs.animate)
            ),
        )?;
        self.button(
            Rect::new(302, 359, 320, 42),
            Command::Language,
            &format!(
                "{}: {}",
                tr("F2  언어", "F2  Language"),
                client.language.locale().name
            ),
        )?;
        self.button(
            Rect::new(654, 194, 325, 42),
            Command::Sounds,
            &format!("{}  {}", tr("효과음", "Effects"), on(prefs.sounds)),
        )?;
        self.button(
            Rect::new(654, 249, 325, 42),
            Command::Music,
            &format!("{}  {}", tr("음악", "Music"), on(prefs.music)),
        )?;
        self.button(Rect::new(654, 304, 80, 42), Command::Volume(-10), "-")?;
        self.center(
            Rect::new(734, 304, 165, 42),
            0,
            &format!("{} {}%", tr("음량", "Volume"), prefs.volume),
            WHITE,
        )?;
        self.button(Rect::new(899, 304, 80, 42), Command::Volume(10), "+")?;
        self.button(
            Rect::new(654, 359, 325, 42),
            Command::ToggleCamera,
            if prefs.fixed_camera {
                tr("F5  카메라 고정", "F5  Fixed camera")
            } else {
                tr("F5  카메라 추적", "F5  Follow camera")
            },
        )?;
        if client.audio.is_none() {
            self.text(
                654,
                399,
                325,
                0,
                tr("오디오 장치 없음", "Audio unavailable"),
                RED,
            )?;
        }
        self.fill(Rect::new(302, 427, 677, 1), LINE)?;
        self.text(
            302,
            445,
            630,
            1,
            tr("이동과 행동 단축키", "MOVEMENT & ACTION KEYS"),
            AQUA,
        )?;
        for (i, name) in [
            tr("북쪽", "North"),
            tr("서쪽", "West"),
            tr("남쪽", "South"),
            tr("동쪽", "East"),
            tr("장비", "Gear"),
            tr("주변", "Nearby"),
            tr("제작", "Craft"),
            tr("이웃", "Community"),
            tr("차량", "Vehicle"),
            tr("지역 지도", "Overmap"),
            tr("소지품", "Inventory"),
            tr("휴식", "Rest"),
        ]
        .into_iter()
        .zip(prefs.bindings())
        .enumerate()
        {
            let (name, bound) = name;
            let key = if client.binding == Some(i) {
                "…".into()
            } else {
                bound.to_ascii_uppercase().to_string()
            };
            self.button(
                Rect::new(302 + i as i32 % 4 * 173, 481 + i as i32 / 4 * 43, 158, 37),
                Command::Rebind(i),
                &format!("{name}   {key}"),
            )?;
        }
        let hint = if client.binding.is_some() {
            tr(
                "영문자나 기호를 누르세요. P, Q, R, 마침표 제외. Esc 취소",
                "Letter or symbol except P, Q, R and period. Esc cancels.",
            )
        } else {
            tr(
                "바꿀 동작을 클릭하세요. 이미 지정한 키는 서로 바뀝니다.",
                "Click a control to reassign it. Occupied keys are swapped.",
            )
        };
        self.text(302, 608, 677, 0, hint, WHITE)?;
        self.button(
            Rect::new(302, 653, 206, 41),
            Command::Defaults,
            tr("기본값 복원", "Restore defaults"),
        )?;
        if let Some(error) = &client.error {
            self.text(522, 657, 456, 0, error, RED)?;
        }
        Ok(())
    }

    pub(super) fn draw(&mut self, client: &Client, shown: &Snapshot, look: &Look) -> Result<()> {
        self.buttons.clear();
        self.view = None;
        let route = shown.status.route.as_ref();
        self.mouse = client.cursor;
        self.canvas.set_draw_color(Color::RGB(14, 21, 26));
        self.canvas.clear();
        let (screen, hud) = (&shown.screen, &shown.hud);
        // The start menu has neither line. Its first rows take their place.
        let row = |index: usize| screen.body.get(index).map(|row| &row.line);
        let heading = |line: Option<&Line>| line.map(|l| plain(l)).unwrap_or_default();
        self.header(
            client,
            shown,
            &heading(screen.objective.as_ref().or_else(|| row(0))),
        )?;
        let tr = |ko, en| client.language.text(ko, en);
        if shown.map {
            self.terrain(client, shown, look.view)?;
            let [smaller, larger, center, camera] = map_buttons();
            self.button(smaller, Command::Zoom(-1), "-")?;
            self.button(larger, Command::Zoom(1), "+")?;
            self.button(center, Command::Center, tr("Home 중앙", "Home Center"))?;
            self.button(
                camera,
                Command::ToggleCamera,
                if client.prefs.fixed_camera {
                    tr("F5 고정", "F5 Fixed")
                } else {
                    tr("F5 추적", "F5 Follow")
                },
            )?;
            if let Some(goals) = &shown.goals {
                self.goals(goals)?;
            }
        } else {
            self.modal(client, shown)?;
        }
        self.border(map_rect(), LINE)?;
        self.sidebar(client, shown, look)?;
        self.fill(Rect::new(20, 701, 1240, 81), PANEL)?;
        self.fill(Rect::new(20, 701, 4, 81), AQUA)?;
        let notice = heading(screen.notice.as_ref().or_else(|| row(1)));
        let notice = notice.trim();
        let footer = if shown.map {
            shown
                .flames
                .as_deref()
                .or(shown.trap.as_deref())
                .filter(|_| shown.mode == Mode::Move)
                .or(shown.vehicle.as_deref())
                .or(hud.message.as_deref())
                .unwrap_or_default()
                .trim()
        } else {
            ""
        };
        let status = client
            .error
            .as_deref()
            .unwrap_or(if hud.reported || footer.is_empty() {
                notice
            } else {
                footer
            });
        self.text(
            40,
            704,
            if route.is_some() { 580 } else { 1200 },
            1,
            status,
            if client.error.is_some() { RED } else { WHITE },
        )?;
        let hint = if route.is_some() {
            tr(
                "경로를 다시 클릭하거나 Enter로 출발    우클릭 또는 Esc로 중지",
                "Click destination again or press Enter to go    Right-click or Esc to stop",
            )
        } else if shown.editing {
            tr(
                "입력 중    Enter 입력 끝    Backspace 한 글자 삭제    Esc 취소",
                "Editing    Enter finish    Backspace erase    Esc cancel",
            )
        } else if !shown.map {
            tr(
                "Esc 돌아가기    F1 설정    F2 언어    P 저장    Q 종료",
                "Esc back    F1 settings    F2 language    P save    Q quit",
            )
        } else if shown.mode == Mode::Move
            && matches!(hud.pace, Pace::Passenger { walks: true, .. })
        {
            tr(
                "방향키 걷기    . 대기    O/C 문    $ 차량    P 저장    Q 종료",
                "Arrows walk    . wait    O/C door    $ controls    P save    Q quit",
            )
        } else if shown.mode == Mode::Move && matches!(hud.pace, Pace::Passenger { .. }) {
            tr(
                "본인 클릭 또는 $ 차량    $B 하차    P 저장    Q 종료",
                "Click yourself or $ for controls    $B exit    P save    Q quit",
            )
        } else if shown.mode == Mode::Move && matches!(hud.pace, Pace::Driving { .. }) {
            tr("↑ 가속    ↓ 감속·후진    ← → 조향    5 제동    . 관성 주행    $ 차량    P 저장    Q 종료", "Up accelerate    Down reverse    Left/Right steer    5 brake    . coast    $ controls    P save    Q quit")
        } else if shown.mode == Mode::Panel {
            tr("방향키·클릭 커서 이동    커서 클릭 또는 Enter 선택    Esc 취소", "Arrows or click move the cursor    Click the cursor or press Enter to choose    Esc cancel")
        } else if shown.scene.focus.is_some() {
            tr("클릭으로 조준   조준점 클릭 또는 Enter로 발사·투척   + 집중   Esc 취소","Click to aim    Click reticle or press Enter to fire or throw    + steady    Esc cancel")
        } else if shown.mode == Mode::Move && !hud.finished {
            if hud.traps {
                tr("먼 칸 클릭 경로 보기   이웃·차량 클릭 조작   물품·함정 우클릭   휠 확대   F4 더 보기", "Click far tile for route    Click neighbor or vehicle    Right-click items or traps    Wheel zoom    F4 more")
            } else {
                tr("먼 칸 클릭 경로 보기   이웃·차량 클릭 조작   물품 우클릭   휠 확대   F4 더 보기", "Click far tile for route    Click neighbor or vehicle    Right-click items    Wheel zoom    F4 more")
            }
        } else if let Some(detail) = hud.event.as_deref().filter(|line| !line.trim().is_empty()) {
            detail
        } else if !notice.is_empty() && !hud.reported {
            notice
        } else {
            tr("방향키 이동    왼쪽 클릭 이동    휠 확대    O/C 문 열기·닫기    . 대기    Q 종료","Arrows to move    Click a neighbor to step    Wheel to zoom    O/C doors    . wait    Q quit")
        };
        self.text(
            40,
            741,
            if route.is_some() { 580 } else { 1200 },
            0,
            hint,
            MUTED,
        )?;
        if let Some(Route {
            target,
            steps,
            moving,
            ..
        }) = route
        {
            self.fill(Rect::new(645, 705, 603, 69), PANEL)?;
            self.text(
                660,
                722,
                296,
                1,
                &format!(
                    "{} {},{} · {} {}",
                    tr("목표", "To"),
                    target.x,
                    target.y,
                    steps.len(),
                    tr("행동", "actions")
                ),
                AQUA,
            )?;
            if !moving {
                self.button(
                    Rect::new(969, 718, 127, 41),
                    Command::Walk,
                    tr("이동 시작", "Walk"),
                )?;
            }
            self.button(
                Rect::new(1105, 718, 135, 41),
                Command::Stop,
                tr("Esc 중지", "Esc Stop"),
            )?;
        }
        let slots = &shown.status.slots;
        if let Some(index) = slots.selected {
            self.slots(client, slots, index)?;
        } else if client.settings {
            self.settings(client)?;
        }
        if let Some(cursor) = client.menu {
            self.main_menu(client, cursor)?;
        }
        if let Some(cursor) = client.tongue {
            self.languages(client, cursor)?;
        }
        if let Some(prompt) = &shown.question {
            self.question(prompt)?;
        }
        self.canvas.present();
        Ok(())
    }
}
