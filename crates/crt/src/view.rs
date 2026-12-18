//! A terminal frame is also a complete, color-free snapshot for non-interactive use.

use std::fmt::Display;

use crt_core::{Cell, Direction, Outcome, Point, MOVES_PER_TURN};

use crate::controls::{Mode, Session};
use crate::mission::{Mission, Phase};

const RUST: u8 = 209;
const AMBER: u8 = 221;
const MINT: u8 = 115;
const WATER: u8 = 81;
const PALE: u8 = 252;
const DIM: u8 = 243;

pub const MIN_COLS: u16 = 56;
pub const MIN_ROWS: u16 = 21;

#[derive(Clone, Copy, Debug, Default)]
pub enum Language {
    #[default]
    Ko,
    En,
}

impl Language {
    pub fn text<'a>(self, ko: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::Ko => ko,
            Self::En => en,
        }
    }
}

pub struct View {
    pub language: Language,
    pub color: bool,
}

fn seconds(moves: u64) -> String {
    let rate = u64::from(MOVES_PER_TURN);
    format!("{}.{:02}", moves / rate, moves % rate)
}

impl View {
    fn paint(&self, color: u8, text: impl Display) -> String {
        if self.color {
            format!("\x1b[38;5;{color}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    fn tile(&self, game: &Mission, pos: Point, cell: Cell) -> String {
        let player = game.world.player();
        if pos == player {
            return self.paint(AMBER, '@');
        }
        if pos == game.battery && game.phase == Phase::FindBattery {
            return self.paint(AMBER, '*');
        }
        if pos == game.relay {
            return self.paint(MINT, '>');
        }
        // BN uses '#' for both a bench and a wall. Give the bench a distinct map key.
        let symbol = match cell.furniture {
            Some(f) if f.id == "f_bench" => '=',
            Some(f) => f.symbol,
            None => game
                .world
                .map()
                .terrain_symbol(pos)
                .unwrap_or(cell.terrain.symbol),
        };
        let color = if !game.world.map().sees(player, pos) {
            DIM
        } else {
            match symbol {
                '~' | '"' => WATER,
                '+' | '\'' | 'X' | '=' => RUST,
                '.' => 248,
                _ => PALE,
            }
        };
        self.paint(color, symbol)
    }

    fn objective(&self, phase: Phase) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let (color, text) = match phase {
            Phase::FindBattery => (
                AMBER,
                tr(
                    "* 배터리를 찾아 > 중계기로 가져가세요.",
                    "Take the * battery to the > relay.",
                ),
            ),
            Phase::ReachRelay => (
                MINT,
                tr(
                    "배터리를 챙겼습니다. > 중계기로 이동하세요.",
                    "Battery secured. Reach the > relay.",
                ),
            ),
            Phase::Transmitted => (
                MINT,
                tr(
                    "송신 성공! 구조대가 신호를 받았습니다.",
                    "Signal sent! The rescue crew heard you.",
                ),
            ),
            Phase::TimedOut => (
                RUST,
                tr(
                    "시간 초과. 중계기의 전원이 꺼졌습니다.",
                    "Time expired. The relay went dark.",
                ),
            ),
        };
        self.paint(color, text)
    }

    fn sidebar(&self, game: &Mission) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let remaining = game.remaining();
        let bars = (remaining * 16).div_ceil(game.limit) as usize;
        let time_color = if bars <= 4 { RUST } else { MINT };
        let point = game.world.player();
        vec![
            self.paint(RUST, tr("황혼 중계소", "THE LAST SIGNAL")),
            format!("{}  {} s", tr("남은 시간", "Time left"), seconds(remaining)),
            self.paint(
                time_color,
                format!("[{}{}]", "=".repeat(bars), " ".repeat(16 - bars)),
            ),
            String::new(),
            format!(
                "{}  {} ({}, {})",
                self.paint(AMBER, '@'),
                tr("생존자", "You"),
                point.x,
                point.y
            ),
            format!("{}  {}", self.paint(AMBER, '*'), tr("배터리", "Battery")),
            format!("{}  {}", self.paint(MINT, '>'), tr("중계기", "Relay")),
            String::new(),
            tr("+  닫힌 문", "+  Closed door").into(),
            tr("'  열린 문", "'  Open door").into(),
            tr("\"  창문", "\"  Window").into(),
            tr("X  상자", "X  Crate").into(),
            tr("=  벤치", "=  Bench").into(),
            tr("~  얕은 물", "~  Shallow water").into(),
        ]
    }

    fn message(&self, session: &Session) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        if game.phase.finished() {
            return format!(
                "{}  {} s",
                tr("소요 시간", "Elapsed"),
                seconds(game.world.elapsed_moves())
            );
        }
        match session.mode {
            Mode::Open => {
                return tr(
                    "열 방향을 선택하세요.  Esc 취소",
                    "Open in which direction?  Esc cancels",
                )
                .into()
            }
            Mode::Close => {
                return tr(
                    "닫을 방향을 선택하세요.  Esc 취소",
                    "Close in which direction?  Esc cancels",
                )
                .into()
            }
            Mode::Move => {}
        }
        let Some((outcome, cost)) = game.last else {
            return tr(
                "행동할 때만 시간이 흐릅니다.",
                "Time advances only when you act.",
            )
            .into();
        };
        let text = match outcome {
            Outcome::Moved => tr("이동", "Moved"),
            Outcome::Opened => tr("문을 열었습니다.", "Opened the door."),
            Outcome::Closed => tr("문을 닫았습니다.", "Closed the door."),
            Outcome::Blocked => tr("그 방향은 막혀 있습니다.", "Blocked in that direction."),
            Outcome::Waited => tr("잠시 기다렸습니다.", "Waited."),
        };
        format!("{text}  {} s", seconds(cost))
    }

    pub fn frame(&self, session: &Session, cols: u16) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        let map = game.world.map();
        let mut lines = vec![
            format!(
                " {}  {}    v{}",
                self.paint(PALE, "CATACLYSM"),
                self.paint(RUST, "RUSTY TWILIGHT"),
                env!("CARGO_PKG_VERSION")
            ),
            format!(" {}", self.objective(game.phase)),
            String::new(),
        ];
        let panel = self.sidebar(game);
        let wide = cols >= 76;
        for y in 0..map.height() {
            let mut row = String::from(" ");
            for x in 0..map.width() {
                let pos = Point { x, y };
                let cell = map.at(pos).expect("coordinates within map bounds");
                row.push_str(&self.tile(game, pos, cell));
                if wide {
                    if cell.terrain.connect_group.as_deref() == Some("WALL")
                        && map.connects(pos, Direction::East)
                    {
                        row.push_str(&self.paint(DIM, '─'));
                    } else {
                        row.push(' ');
                    }
                }
            }
            row.push_str("   ");
            if let Some(label) = panel.get(usize::from(y)) {
                row.push_str(label);
            }
            row.truncate(row.trim_end().len());
            lines.push(row);
        }
        lines.push(String::new());
        lines.push(format!(" {}", self.paint(PALE, self.message(session))));
        lines.push(
            tr(
                " WASD / 방향키 이동   숫자패드 8방향   . 대기",
                " WASD / arrows move   Numpad 8-way   . wait",
            )
            .into(),
        );
        lines.push(
            tr(
                " O / C + 방향 열기·닫기   R 재시작   Q 종료",
                " O / C + direction open/close   R restart   Q quit",
            )
            .into(),
        );
        lines.join("\n")
    }
}
