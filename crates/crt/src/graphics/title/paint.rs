//! One 1280 by 800 logical canvas keeps the clickable rectangles aligned
//! with the text at every window size supported by the game.

use super::super::draw::{Display, AMBER, AQUA, BUTTON, LINE, MUTED, PANEL, RED, RUST, WHITE};
use super::{Action, Field, Page, Title, Window};
use crate::translate::LOCALES;
use anyhow::Result;
use sdl2::{pixels::Color, rect::Rect};

const SKY: Color = Color::RGB(13, 23, 30);
const INK: Color = Color::RGB(12, 19, 25);
const HOVER: Color = Color::RGB(46, 69, 76);

/// Rasterize a stepped skyline over the sunset using only solid SDL spans.
fn sunset(d: &mut Display) -> Result<()> {
    for y in 0..95 {
        let level = y as u8;
        d.fill(
            Rect::new(580, 120 + y * 5, 632, 5),
            Color::RGB(32 + level * 2, 51 + level / 2, 67 + level / 4),
        )?;
    }
    for y in -24i32..=24 {
        let w = ((24 * 24 - y * y) as f32).sqrt() as i32;
        d.fill(
            Rect::new(1008 - w * 4, 343 + y * 4, (w * 8 + 1) as u32, 4),
            AMBER,
        )?;
    }
    for (z, color) in [
        Color::RGB(122, 77, 74),
        Color::RGB(63, 60, 69),
        Color::RGB(29, 42, 50),
    ]
    .into_iter()
    .enumerate()
    {
        for n in 0..158i32 {
            let x = n as f32 * 0.07 + z as f32 * 1.8;
            let height =
                385 + z as i32 * 48 + ((x.sin() * 34. + (x * 2.8).cos() * 13.) as i32 / 4) * 4;
            d.fill(
                Rect::new(580 + n * 4, height, 4, (595 - height) as u32),
                color,
            )?;
        }
    }
    for i in 0..20 {
        let x = 580 + i * 32;
        let y = 500 + ((i * 19 + 5) % 9) * 8;
        let w = if i == 19 { 24 } else { 32 };
        d.fill(Rect::new(x, y, w, (595 - y) as u32), INK)?;
        if i % 5 == 1 {
            d.fill(Rect::new(x + 12, y - 18, 4, 18), INK)?;
        }
        if i % 3 != 1 {
            d.fill(Rect::new(x + 8, y + 12, 6, 6), RUST)?;
        }
    }
    for n in 0..56i32 {
        let y = 302 + n * 4;
        let w = n / 3;
        for x in [758 - w, 758 + w] {
            d.fill(Rect::new(x, y, 4, 4), INK)?;
        }
        if n % 10 == 0 {
            d.fill(Rect::new(754 - w, y, (w * 2 + 12) as u32, 4), INK)?;
        }
    }
    d.fill(Rect::new(758, 277, 4, 29), INK)?;
    d.fill(Rect::new(756, 271, 8, 8), RUST)?;
    Ok(())
}

fn background(d: &mut Display) -> Result<()> {
    d.canvas.set_draw_color(SKY);
    d.canvas.clear();
    d.fill(Rect::new(0, 0, 1280, 6), RUST)?;
    d.fill(Rect::new(48, 90, 1184, 1), LINE)?;
    d.fill(Rect::new(48, 704, 1184, 1), LINE)
}

impl Title {
    fn button(
        &mut self,
        d: &mut Display,
        r: Rect,
        label: &str,
        action: Action,
        selected: bool,
    ) -> Result<()> {
        self.buttons.push((r, action));
        let hover = r.contains_point(self.cursor);
        d.fill(r, if hover || selected { HOVER } else { BUTTON })?;
        d.border(
            r,
            if selected {
                AQUA
            } else if hover {
                AMBER
            } else {
                LINE
            },
        )?;
        if selected {
            d.fill(Rect::new(r.x(), r.y(), 4, r.height()), AQUA)?;
        }
        d.center(
            Rect::new(r.x() + 8, r.y(), r.width() - 16, r.height()),
            1,
            label,
            if selected { AQUA } else { WHITE },
        )
    }

    pub(super) fn busy(&self, w: &mut Window) -> Result<()> {
        let d = &mut w.display;
        d.fill(Rect::new(0, 0, 1280, 800), Color::RGBA(5, 11, 16, 180))?;
        d.fill(Rect::new(378, 339, 524, 121), PANEL)?;
        d.fill(Rect::new(378, 339, 524, 4), RUST)?;
        d.center(
            Rect::new(386, 342, 508, 117),
            2,
            w.client
                .language
                .text("세계를 불러오는 중…", "Loading world…"),
            AMBER,
        )?;
        d.canvas.present();
        Ok(())
    }

    pub(super) fn draw(&mut self, w: &mut Window) -> Result<()> {
        self.buttons.clear();
        let lang = w.client.language;
        let tr = |ko, en| lang.text(ko, en);
        let d = &mut w.display;
        background(d)?;
        d.text(48, 33, 338, 2, "CATACLYSM", RUST)?;
        d.text(
            278,
            35,
            501,
            1,
            match self.page {
                Page::Home => tr("메인 메뉴", "Main menu"),
                Page::Create => tr("새 생존자", "New survivor"),
                Page::Continue => tr("저장 슬롯", "Save slots"),
                Page::Language => tr("표시언어", "Language"),
            },
            MUTED,
        )?;
        self.button(
            d,
            Rect::new(1042, 23, 190, 50),
            tr("F2   언어", "F2   Language"),
            Action::Language,
            false,
        )?;
        match self.page {
            Page::Language => {
                for (i, locale) in LOCALES.iter().enumerate() {
                    self.button(
                        d,
                        Rect::new(136, 124 + 42 * i as i32, 1008, 36),
                        locale.name,
                        Action::Speak(i),
                        self.index == i,
                    )?;
                }
            }
            Page::Home => {
                sunset(d)?;
                d.center(Rect::new(48, 160, 486, 100), 3, "RUSTY TWILIGHT", WHITE)?;
                d.text(70, 258, 445, 1, tr("녹슨 황혼", "SURVIVAL CAMPAIGN"), AMBER)?;
                for (i, (label, action)) in [
                    (tr("N    새 캠페인", "N    New campaign"), Action::New),
                    (tr("T    튜토리얼", "T    Tutorial"), Action::Tutorial),
                    (tr("L    계속하기", "L    Continue"), Action::Load),
                    (tr("Q    종료", "Q    Quit"), Action::Quit),
                ]
                .into_iter()
                .enumerate()
                {
                    self.button(
                        d,
                        Rect::new(70, 332 + i as i32 * 70, 436, 56),
                        label,
                        action,
                        self.index == i,
                    )?;
                }
                d.text(
                    70,
                    618,
                    390,
                    0,
                    concat!("CRT    v", env!("CARGO_PKG_VERSION")),
                    MUTED,
                )?;
            }
            Page::Continue => {
                d.text(
                    136,
                    124,
                    900,
                    2,
                    tr("계속할 저장 파일을 선택하세요", "Choose a saved game"),
                    AMBER,
                )?;
                for (i, path) in w.client.slots.paths.iter().enumerate() {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let status = if path.is_file() {
                        tr("저장됨", "Saved")
                    } else {
                        tr("비어 있음", "Empty")
                    };
                    self.button(
                        d,
                        Rect::new(136, 200 + i as i32 * 86, 1008, 68),
                        &format!("{}     {name}      {status}", i + 1),
                        Action::Focus(i),
                        self.index == i,
                    )?;
                }
                self.button(
                    d,
                    Rect::new(136, 590, 268, 62),
                    tr("Esc   돌아가기", "Esc   Back"),
                    Action::Back,
                    false,
                )?;
                self.button(
                    d,
                    Rect::new(812, 590, 332, 62),
                    tr("Enter   불러오기", "Enter   Continue"),
                    Action::Confirm,
                    true,
                )?;
            }
            Page::Create => {
                for (i, field) in Field::ALL.into_iter().enumerate() {
                    let y = 117 + 57 * i as i32;
                    let selected = i == self.index;
                    let value =
                        self.draft
                            .value(self.creator.as_ref().expect("creator"), field, lang);
                    d.text(
                        48,
                        y + 10,
                        185,
                        1,
                        field.label(lang),
                        if selected { AQUA } else { MUTED },
                    )?;
                    self.button(
                        d,
                        Rect::new(236, y, 54, 50),
                        "‹",
                        Action::Adjust(i, -1),
                        false,
                    )?;
                    self.button(
                        d,
                        Rect::new(297, y, 385, 50),
                        &value,
                        Action::Focus(i),
                        selected,
                    )?;
                    self.button(
                        d,
                        Rect::new(689, y, 54, 50),
                        "›",
                        Action::Adjust(i, 1),
                        false,
                    )?;
                }
                let creator = self.creator.as_ref().expect("creator");
                d.fill(Rect::new(772, 118, 460, 465), PANEL)?;
                d.fill(Rect::new(772, 118, 5, 465), RUST)?;
                match self.draft.preview(creator) {
                    Ok(p) => {
                        d.text(798, 139, 414, 2, &p.title, AMBER)?;
                        d.text(
                            798,
                            184,
                            414,
                            1,
                            &format!(
                                "{}  {}    {}  {}",
                                tr("나이", "Age"),
                                p.age,
                                tr("남은 포인트", "Points left"),
                                p.points.skills
                            ),
                            WHITE,
                        )?;
                        d.text(
                            798,
                            224,
                            414,
                            0,
                            &format!("{}  /  {}", p.scenario, p.profession),
                            MUTED,
                        )?;
                        d.fill(Rect::new(798, 268, 403, 1), LINE)?;
                        d.text(
                            798,
                            282,
                            408,
                            1,
                            &format!("{}    {}", tr("시작 장비", "Starting gear"), p.items.len()),
                            AQUA,
                        )?;
                        for (i, item) in p.items.iter().take(7).enumerate() {
                            let y = 324 + 34 * i as i32;
                            let dst = Rect::new(797, y, 32, 32);
                            if !d.atlas.draw(&mut d.canvas, &item.id, dst, 0, 0)? {
                                d.center(dst, 1, "·", MUTED)?;
                            }
                            let name = creator
                                .data
                                .item_definition(&item.id)
                                .map_or(item.id.as_str(), |def| def.name.as_str());
                            d.text(845, y, 354, 1, &format!("{name} ×{}", item.count), WHITE)?;
                        }
                    }
                    Err(e) => {
                        d.text(
                            798,
                            149,
                            404,
                            2,
                            tr("설정을 조정하세요", "Adjust setup"),
                            RED,
                        )?;
                        d.text(798, 212, 398, 1, &e.to_string(), WHITE)?;
                        d.text(
                            798,
                            269,
                            398,
                            0,
                            tr(
                                "구매 레벨 또는 포인트 규칙을 확인하세요.",
                                "Check skill levels and point rules.",
                            ),
                            MUTED,
                        )?;
                    }
                }
                self.button(
                    d,
                    Rect::new(772, 603, 192, 62),
                    tr("Esc  뒤로", "Esc  Back"),
                    Action::Back,
                    false,
                )?;
                self.button(
                    d,
                    Rect::new(976, 603, 256, 62),
                    if self.confirm_overwrite {
                        tr("Enter  덮어쓰기", "Enter  Replace")
                    } else {
                        tr("Enter  시작", "Enter  Start")
                    },
                    Action::Confirm,
                    true,
                )?;
            }
        }
        let hint = match self.page {
            Page::Home => tr(
                "↑ ↓ 선택     Enter 실행     F2 언어",
                "↑ ↓ Select     Enter choose     F2 language",
            ),
            Page::Create => tr(
                "↑ ↓ 항목    ← → 선택    시드 숫자 입력    PgUp / PgDn 10칸    Enter 시작",
                "↑ ↓ Field    ← → Choose    Type seed digits    PgUp / PgDn jump    Enter start",
            ),
            Page::Continue => tr(
                "1–4 슬롯 선택    Enter 계속하기    Esc 뒤로",
                "1–4 Select slot    Enter load    Esc back",
            ),
            Page::Language => tr(
                "↑ ↓ 선택     Enter 실행     Esc 뒤로",
                "↑ ↓ Select     Enter choose     Esc back",
            ),
        };
        let warning = tr(
            "기존 저장 파일을 교체합니다. Enter로 확인하세요.",
            "Replace the existing save? Press Enter to confirm.",
        );
        let status = self.error.as_deref().unwrap_or(if self.confirm_overwrite {
            warning
        } else {
            hint
        });
        d.text(
            48,
            729,
            1184,
            1,
            status,
            if self.error.is_some() || self.confirm_overwrite {
                RED
            } else {
                MUTED
            },
        )?;
        d.canvas.present();
        Ok(())
    }
}
