//! Localized HUD and clickable controls. Reuse the production session view
//! for modal content, including paging, filters and paused action details.

use std::{collections::HashMap, path::Path};

use anyhow::Result;
use sdl2::{
    pixels::Color,
    rect::Rect,
    render::{Texture, TextureCreator, WindowCanvas},
    ttf::{Font, Sdl2TtfContext},
    video::WindowContext,
};

use super::{atlas::Atlas, map_rect, Client, Command, Mode, Session, Viewport, TILESETS, ZOOMS};
use crate::view::{graphical::Panel, View};

pub(super) const WIDTH: u32 = 1280;
pub(super) const HEIGHT: u32 = 800;
pub(super) const AMBER: Color = Color::RGB(255, 185, 105);
pub(super) const AQUA: Color = Color::RGB(111, 218, 201);
pub(super) const WHITE: Color = Color::RGB(231, 237, 232);
pub(super) const RED: Color = Color::RGB(252, 118, 101);
pub(super) const MUTED: Color = Color::RGB(153, 174, 183);
pub(super) const LINE: Color = Color::RGB(54, 73, 81);
pub(super) const PANEL: Color = Color::RGB(25, 35, 41);
pub(super) const BUTTON: Color = Color::RGB(36, 50, 57);
pub(super) const RUST: Color = Color::RGB(250, 132, 75);

pub(super) fn map_mode(game: &Session) -> bool {
    !game.start_menu_visible()
        && game.stair_push.is_none()
        && matches!(
            game.mode,
            Mode::Move | Mode::Aim | Mode::Open | Mode::Close | Mode::Reach
        )
}

pub(super) fn scrollable(game: &Session) -> bool {
    if game.mode.item_list() {
        return game.menu.power.is_none() && !game.menu.aiming && !game.menu.deploying;
    }
    match game.mode {
        Mode::Character | Mode::Homestead => true,
        Mode::Crafting => game.mission.world.current_craft().is_none(),
        Mode::Powers | Mode::Tactics => true,
        Mode::Community => !game.community.field,
        Mode::Vehicle => game.vehicle.input != crate::controls::VehicleInput::Drive,
        _ => false,
    }
}

// Only the contiguous numbered list containing the selected cursor can
// receive clicks. Numeric detail lines and shortcut hints are not actions.
fn row_delta(lines: &[&str], row: usize, items: bool) -> Option<i32> {
    let selected = lines.iter().position(|line| line.starts_with("  > "))?;
    for line in &lines[row.min(selected)..=row.max(selected)] {
        let entry = line
            .strip_prefix("  > ")
            .or_else(|| line.strip_prefix("    "))?
            .trim_start();
        let number = if items {
            entry.strip_prefix('#')?
        } else {
            entry
        };
        number
            .split_ascii_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?;
    }
    Some(row as i32 - selected as i32)
}

pub(super) struct Display<'tex, 'ttf> {
    pub(super) canvas: WindowCanvas,
    creator: &'tex TextureCreator<WindowContext>,
    pub(super) atlas: Atlas<'tex>,
    pub(super) tileset: usize,
    pub(super) view: Option<Viewport>,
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

    fn header(&mut self, game: &Session, client: &Client, objective: &str) -> Result<()> {
        let tr = |ko, en| client.language.text(ko, en);
        self.fill(Rect::new(20, 17, 38, 30), RUST)?;
        for i in 0..3 {
            self.fill(Rect::new(20, 31 + i * 5, 38, 2), PANEL)?;
        }
        self.text(74, 15, 240, 2, "RUSTY TWILIGHT", WHITE)?;
        self.text(20, 48, 918, 1, objective.trim(), AMBER)?;
        if let Some(clock) = game.mission.clock() {
            let day = match client.language {
                super::Language::Ko => format!("{}일차", clock.day),
                super::Language::En => format!("DAY {:02}", clock.day),
            };
            self.text(
                397,
                15,
                240,
                1,
                &format!(
                    "{day}   {:02}:{:02}:{:02}",
                    clock.hour, clock.minute, clock.second
                ),
                AQUA,
            )?;
        }
        if let Some(seed) = game.mission.seed() {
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
            &format!("P {} ·{}", tr("저장", "Save"), client.slots.active + 1),
        )?;
        self.button(
            Rect::new(1063, 24, 90, 38),
            Command::Language,
            tr("F2  EN", "F2  한국어"),
        )?;
        self.button(
            Rect::new(1161, 24, 99, 38),
            Command::Settings,
            tr("F1  설정", "F1  Setup"),
        )
    }

    fn gauge(&mut self, y: i32, label: &str, value: u32, max: u32, color: Color) -> Result<()> {
        self.text(978, y, 102, 1, label, WHITE)?;
        self.text(1114, y, 132, 0, &format!("{value} / {max}"), color)?;
        self.fill(Rect::new(978, y + 33, 264, 7), LINE)?;
        let width = (264 * u64::from(value.min(max)) / u64::from(max.max(1))) as u32;
        if width > 0 {
            self.fill(Rect::new(978, y + 33, width, 7), color)?;
        }
        Ok(())
    }

    fn sidebar(&mut self, game: &Session, client: &Client) -> Result<()> {
        let tr = |ko, en| client.language.text(ko, en);
        let mission = &game.mission;
        let world = &mission.world;
        let player = world.player();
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
            world.hp().into(),
            crt_core::PLAYER_MAX_HP.into(),
            if world.hp() <= 25 { RED } else { AQUA },
        )?;
        if let Some(survivor) = world.survivor() {
            self.gauge(
                181,
                tr("지구력", "Stamina"),
                survivor.stamina,
                world.stamina_max(),
                AMBER,
            )?;
        }
        let pace = if world.passenger_only() {
            tr("동승 중   $B 하차", "Passenger   $B exit").into()
        } else if let Some(v) = world.boarded_vehicle() {
            let engine = if v.engine_on {
                tr("시동 켬", "Engine on")
            } else {
                tr("시동 끔", "Engine off")
            };
            format!(
                "{} {:+}   {engine}   {} kJ",
                crate::view::graphical::heading(v.facing),
                v.speed,
                v.charge()
            )
        } else {
            let pace = if world.is_running() {
                tr("달리기", "Running")
            } else {
                tr("걷기", "Walking")
            };
            format!("{pace}     {}  {}", tr("속도", "Speed"), world.speed())
        };
        self.text(978, 230, 264, 0, &pace, WHITE)?;
        if let Some(n) = world.needs() {
            for (i, (title, value)) in [
                (tr("허기", "Hunger"), n.hunger),
                (tr("갈증", "Thirst"), n.thirst),
                (tr("피로", "Fatigue"), n.fatigue),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 978 + i as i32 * 90;
                self.text(x, 260, 85, 0, title, MUTED)?;
                self.text(x, 284, 85, 1, &value.to_string(), WHITE)?;
            }
        }
        self.fill(Rect::new(978, 326, 264, 1), LINE)?;
        let hover = self.map_tile(game, client.cursor).filter(|_| {
            map_mode(game)
                && !client.settings
                && client.slots.selected.is_none()
                && !self
                    .buttons
                    .iter()
                    .any(|(r, _)| r.contains_point(client.cursor))
        });
        let pos = hover.unwrap_or(player);
        self.text(
            978,
            336,
            258,
            0,
            &format!("{}    {}, {}", tr("살펴보기", "INSPECT"), pos.x, pos.y),
            AQUA,
        )?;
        let info = View {
            language: client.language,
            color: false,
        }
        .inspect(mission, pos);
        self.text(978, 362, 264, 1, &info, WHITE)?;
        self.fill(Rect::new(978, 404, 264, 1), LINE)?;
        self.text(978, 412, 264, 0, tr("행동", "ACTIONS"), MUTED)?;
        let (contextual, items) = client.language.actions(game);
        let pages = items.len().div_ceil(10).max(1);
        let page = client.page % pages;
        if pages > 1 {
            self.button(
                Rect::new(1109, 410, 135, 32),
                Command::Actions,
                &format!("F4 {} {}/{}", tr("더 보기", "More"), page + 1, pages),
            )?;
        }
        for (i, (key, title)) in items.into_iter().skip(page * 10).take(10).enumerate() {
            let slot = i as i32;
            let shortcut = if contextual
                && (game.mode != Mode::Move
                    || game.start_menu_visible()
                    || game.stair_push.is_some())
            {
                key
            } else {
                client.prefs.shortcut(key)
            };
            let shortcut = if shortcut == '\u{8}' { '←' } else { shortcut };
            self.button(
                Rect::new(976 + slot % 2 * 138, 450 + slot / 2 * 45, 130, 37),
                if contextual {
                    Command::Key(key)
                } else {
                    Command::Open(key)
                },
                &format!("{}  {title}", shortcut.to_ascii_uppercase()),
            )?;
        }
        Ok(())
    }

    fn modal(&mut self, game: &Session, client: &Client, lines: &[&str]) -> Result<()> {
        let tr = |ko, en| client.language.text(ko, en);
        self.fill(map_rect(), PANEL)?;
        let start = if game.start_menu_visible() { 1 } else { 3 };
        let rows = lines.get(start..).unwrap_or_default();
        let step = (535 / rows.len().max(1) as i32).min(26);
        for (i, line) in rows.iter().enumerate() {
            let y = 94 + i as i32 * step;
            let selected = line.trim_start().starts_with(['>', '▶']);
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
            let entry = if game.editing() {
                None
            } else if game.start_menu_visible()
                || game.mode == Mode::Rest
                || game.mode == Mode::Treat
            {
                line.trim_start()
                    .trim_start_matches('>')
                    .split_ascii_whitespace()
                    .next()
                    .filter(|s| s.len() == 1)
                    .and_then(|s| s.chars().next())
                    .filter(|ch| match game.mode {
                        _ if game.start_menu_visible() => ch.is_ascii_digit(),
                        Mode::Rest => game.wait_moves(*ch).is_some(),
                        Mode::Treat => matches!(ch, '1'..='6'),
                        _ => false,
                    })
                    .map(Command::Key)
            } else if scrollable(game) {
                row_delta(rows, i, game.mode.item_list()).map(Command::Scroll)
            } else {
                None
            };
            if let Some(cmd) = entry {
                self.buttons.push((area, cmd));
            }
            if selected || entry.is_some() && area.contains_point(self.mouse) {
                self.fill(area, BUTTON)?;
                if selected {
                    self.fill(Rect::new(31, y, 3, step as u32), AQUA)?;
                }
            }
            self.label(
                Rect::new(42, y, 884, step as u32),
                1,
                line.trim_end(),
                color,
                false,
            )?;
        }
        let mut commands = Vec::new();
        let empty_transfer = game.empty_vehicle_transfer();
        let confirming_claim = game.mode == Mode::Community
            && game.community.input == crate::controls::CommunityInput::ClaimVictory;
        if !game.editing() && !game.conversation_prompt() {
            if confirming_claim {
                commands.push(('m', tr("취소", "Cancel")));
            } else if matches!(
                game.mode,
                Mode::Combat
                    | Mode::Character
                    | Mode::Community
                    | Mode::Powers
                    | Mode::Tactics
                    | Mode::Vehicle
            ) || (game.mode == Mode::Crafting && scrollable(game))
            {
                commands.extend([('[', tr("이전", "Prev")), (']', tr("다음", "Next"))]);
            }
            if scrollable(game) && !empty_transfer {
                commands.extend([('k', tr("위", "Up")), ('j', tr("아래", "Down"))]);
            }
            if scrollable(game)
                && (game.mode.item_list() || matches!(game.mode, Mode::Crafting | Mode::Homestead))
            {
                commands.push(('/', tr("검색", "Filter")));
            }
        }
        if game.mode.item_list()
            || !game.conversation_prompt()
                && matches!(
                    game.mode,
                    Mode::Crafting
                        | Mode::Homestead
                        | Mode::Community
                        | Mode::Vehicle
                        | Mode::Powers
                        | Mode::Tactics
                )
        {
            if game.mode == Mode::Crafting && game.mission.world.current_craft().is_some() {
                commands.push(('>', tr("계속", "Resume")));
            } else {
                let label = match game.mode {
                    Mode::Carried
                        if !game.editing()
                            && game.menu.power.is_none()
                            && game.menu.pour_from.is_none() =>
                    {
                        tr("내려놓기", "Drop")
                    }
                    Mode::Nearby if !game.editing() && game.menu.pour_from.is_none() => {
                        tr("줍기", "Pick up")
                    }
                    Mode::Crafting if !game.editing() => tr("제작", "Craft"),
                    Mode::Community if confirming_claim => tr("허위 보고", "Tell lie"),
                    Mode::Vehicle if game.vehicle.input == crate::controls::VehicleInput::Drive => {
                        tr("관성 주행", "Coast")
                    }
                    _ => tr("확인", "Confirm"),
                };
                let cannot_coast = game.mode == Mode::Vehicle
                    && game.vehicle.input == crate::controls::VehicleInput::Drive
                    && (game.mission.world.boarded_vehicle().is_none()
                        || game.mission.world.passenger_only());
                if !game.menu.aiming && !game.menu.deploying && !cannot_coast && !empty_transfer {
                    commands.push(('.', label));
                }
            }
        }
        for (i, (key, title)) in commands.into_iter().enumerate() {
            self.button(
                Rect::new(36 + i as i32 * 125, 638, 116, 35),
                Command::Key(key),
                &format!("{} {title}", key.to_ascii_uppercase()),
            )?;
        }
        self.button(
            Rect::new(797, 638, 131, 35),
            Command::Back,
            tr("Esc  돌아가기", "Esc  Back"),
        )
    }

    fn slots(&mut self, client: &Client, selected: usize) -> Result<()> {
        use super::slots::Action;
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
        for (index, path) in client.slots.paths.iter().enumerate() {
            let y = 247 + index as i32 * 64;
            let area = Rect::new(270, y, 741, 53);
            let active = if index == client.slots.active {
                " P"
            } else {
                ""
            };
            let title = path.file_name().unwrap_or_default().to_string_lossy();
            let status = if path.exists() {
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
        let note = match client.slots.pending {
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
            tr("F2  English", "F2  한국어"),
        )?;
        self.button(
            Rect::new(654, 194, 325, 42),
            Command::Sounds,
            &format!("{}  {}", tr("효과음", "Effects"), on(prefs.sounds)),
        )?;
        self.button(
            Rect::new(654, 249, 325, 42),
            Command::Music,
            &format!("{}  {}", tr("배경 음악", "Music"), on(prefs.music)),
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
            tr("북", "North"),
            tr("서", "West"),
            tr("남", "South"),
            tr("동", "East"),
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

    pub(super) fn draw(&mut self, game: &Session, client: &Client, panel: &Panel) -> Result<()> {
        self.buttons.clear();
        self.view = None;
        self.mouse = client.cursor;
        self.canvas.set_draw_color(Color::RGB(14, 21, 26));
        self.canvas.clear();
        let lines = panel.text.lines().collect::<Vec<_>>();
        self.header(game, client, lines.get(1).copied().unwrap_or_default())?;
        let tr = |ko, en| client.language.text(ko, en);
        if map_mode(game) {
            self.terrain(game, client, &panel.route)?;
            self.button(Rect::new(35, 99, 41, 32), Command::Zoom(-1), "-")?;
            self.button(Rect::new(81, 99, 41, 32), Command::Zoom(1), "+")?;
            self.button(
                Rect::new(127, 99, 103, 32),
                Command::Center,
                tr("Home 중앙", "Home Center"),
            )?;
            self.button(
                Rect::new(235, 99, 117, 32),
                Command::ToggleCamera,
                if client.prefs.fixed_camera {
                    tr("F5 고정", "F5 Fixed")
                } else {
                    tr("F5 추적", "F5 Follow")
                },
            )?;
        } else {
            self.modal(game, client, &lines)?;
        }
        self.border(map_rect(), LINE)?;
        self.sidebar(game, client)?;
        self.fill(Rect::new(20, 701, 1240, 81), PANEL)?;
        self.fill(Rect::new(20, 701, 4, 81), AQUA)?;
        let notice = lines.get(2).copied().unwrap_or_default().trim();
        let footer = if map_mode(game) {
            panel
                .flames
                .as_deref()
                .or(panel.trap.as_deref())
                .filter(|_| game.mode == Mode::Move)
                .or(panel.vehicle.as_deref())
                .or_else(|| lines.get(4).copied())
                .unwrap_or_default()
                .trim()
        } else {
            ""
        };
        let status =
            client
                .error
                .as_deref()
                .unwrap_or(if game.notice.is_some() || footer.is_empty() {
                    notice
                } else {
                    footer
                });
        self.text(
            40,
            704,
            if client.walk.is_some() { 580 } else { 1200 },
            1,
            status,
            if client.error.is_some() { RED } else { WHITE },
        )?;
        let hint = if client.walk.is_some() {
            tr(
                "경로를 다시 클릭하거나 Enter로 출발    우클릭 또는 Esc로 중지",
                "Click destination again or press Enter to go    Right-click or Esc to stop",
            )
        } else if game.editing() {
            tr(
                "입력 중    Enter 입력 끝    Backspace 한 글자 삭제    Esc 취소",
                "Editing    Enter finish    Backspace erase    Esc cancel",
            )
        } else if !map_mode(game) {
            tr(
                "Esc 돌아가기    F1 설정    F2 언어    P 저장    Q 종료",
                "Esc back    F1 settings    F2 language    P save    Q quit",
            )
        } else if game.mode == Mode::Move && game.mission.world.passenger_only() {
            tr(
                "본인 클릭 또는 $ 차량    $B 하차    P 저장    Q 종료",
                "Click yourself or $ for controls    $B exit    P save    Q quit",
            )
        } else if game.mode == Mode::Move && game.mission.world.boarded_vehicle().is_some() {
            tr("↑ 가속    ↓ 감속·후진    ← → 조향    5 제동    . 관성 주행    $ 차량    P 저장    Q 종료", "Up accelerate    Down reverse    Left/Right steer    5 brake    . coast    $ controls    P save    Q quit")
        } else if game.aim.is_some() {
            tr("클릭으로 조준   조준점 클릭 또는 Enter로 발사·투척   + 집중   Esc 취소","Click to aim    Click reticle or press Enter to fire or throw    + steady    Esc cancel")
        } else if game.mode == Mode::Move && !game.mission.phase.finished() {
            if game.mission.world.traps_enabled() {
                tr("먼 칸 클릭 경로 보기   이웃·차량 클릭 조작   물품·함정 우클릭   휠 확대   F4 더 보기", "Click far tile for route    Click neighbor or vehicle    Right-click items or traps    Wheel zoom    F4 more")
            } else {
                tr("먼 칸 클릭 경로 보기   이웃·차량 클릭 조작   물품 우클릭   휠 확대   F4 더 보기", "Click far tile for route    Click neighbor or vehicle    Right-click items    Wheel zoom    F4 more")
            }
        } else if let Some(detail) = lines.get(3).filter(|line| !line.trim().is_empty()) {
            detail
        } else if !notice.is_empty() && game.notice.is_none() {
            notice
        } else {
            tr("방향키 이동    왼쪽 클릭 이동    휠 확대    O/C 문 열기·닫기    . 대기    Q 종료","Arrows to move    Click a neighbor to step    Wheel to zoom    O/C doors    . wait    Q quit")
        };
        self.text(
            40,
            741,
            if client.walk.is_some() { 580 } else { 1200 },
            0,
            hint,
            MUTED,
        )?;
        if let Some(walk) = &client.walk {
            self.fill(Rect::new(645, 705, 603, 69), PANEL)?;
            self.text(
                660,
                722,
                296,
                1,
                &format!(
                    "{} {},{} · {} {}",
                    tr("목표", "To"),
                    walk.target.x,
                    walk.target.y,
                    walk.steps.len(),
                    tr("행동", "actions")
                ),
                AQUA,
            )?;
            if walk.due.is_none() {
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
        if let Some(index) = client.slots.selected {
            self.slots(client, index)?;
        } else if client.settings {
            self.settings(client)?;
        }
        self.canvas.present();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both translated lists have the same cursor column. A click may only
    /// target a row in the selected block, never a detail or quantity line.
    #[test]
    fn hit_testing_stops_at_the_list_boundary() {
        let items = [
            "  소지품",
            "    #73   과일",
            "  > #2   가방",
            "    #101   물",
            "  ────",
            "    #6   세부",
        ];
        assert_eq!(row_delta(&items, 1, true), Some(-1));
        assert_eq!(row_delta(&items, 3, true), Some(1));
        assert_eq!(row_delta(&items, 5, true), None);
        assert_eq!(row_delta(&items, 0, true), None);
        let recipes = ["  >    8   axe", "       9   board", "  10 units"];
        assert_eq!(row_delta(&recipes, 1, false), Some(1));
        assert_eq!(row_delta(&recipes, 2, false), None);
    }
}
