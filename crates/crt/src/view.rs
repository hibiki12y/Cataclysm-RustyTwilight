//! A terminal frame is also a complete, color-free snapshot for non-interactive use.

pub(crate) mod achievements;
pub(crate) mod actions;
mod alarm;
mod artifacts;
pub(crate) mod body;
mod bombs;
pub(crate) mod butchery;
mod campaign;
pub(crate) use campaign::scenario_route;
mod character;
pub(crate) mod chart;
mod combat;
pub(crate) mod community;
pub(crate) mod console;
pub(crate) mod containers;
mod crafting;
pub(crate) mod creation;
pub(crate) mod devices;
pub(crate) mod diary;
pub(crate) mod dormant;
mod doses;
pub(crate) mod effects;
mod encounter;
mod events;
mod figure;
mod flames;
pub(crate) mod graphical;
mod hands;
mod held;
pub(crate) mod help;
mod homestead;
mod requirement_text;
pub(crate) mod world_mods;
pub(crate) use homestead::takedown_block_text;
pub(crate) mod gear;
pub(crate) mod gear_sewing;
mod inventory;
mod items;
pub(crate) mod layers;
pub(crate) mod look;
mod maintenance;
pub(crate) mod marks;
pub(crate) mod memorial;
pub(crate) mod messages;
mod mobility;
pub(crate) mod morale;
pub(crate) mod names;
mod natural;
mod needs;
pub(crate) mod news;
pub(crate) mod notices;
mod openings;
pub(crate) mod panels;
pub(crate) mod power_sheet;
mod powers;
mod preview;
pub(crate) mod question;
mod ranged;
mod relics;
mod rest;
pub(crate) mod scene;
pub(crate) mod screen;
mod senses;
mod sheet_notes;
mod sight;
pub(crate) mod snapshot;
pub(crate) mod statistics;
mod tactics;
#[cfg(test)]
mod tests;
pub(crate) mod toolmods;
pub(crate) mod transfer;
pub(crate) mod translocator;
mod traps;
mod treatment;
pub(crate) mod tutorial;
pub(crate) mod unfinished;
pub(crate) mod uses;
pub(crate) mod valley;
mod vehicles;
pub(crate) mod victory;
mod weather;
pub(crate) mod zones;

use std::fmt::Display;

pub use preview::{preview, SpawnFormat};
use valley::{Guide, SIDEBAR_COLS};

use crt_core::{
    BodyPart, Cell, Direction, Item, Outcome, PartFate, Point, Side, UseDenial, MOVES_PER_TURN,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::controls::{direction_for_key, gear_key, Mode, Notice, Session};
use crate::mission::{Mission, Phase};
use crate::translate::{Locale, Text, Tongue};
use flames::on_fire;
use ranged::Sight;
pub(crate) use ranged::{turret_fault, turret_name, TurretAim};
use screen::{painted_width, plain};

const RUST: u8 = 209;
const AMBER: u8 = 221;
const MINT: u8 = 115;
const WATER: u8 = 81;
const PINK: u8 = 211;
const PALE: u8 = 252;
const DIM: u8 = 243;
const BLUE: u8 = 75;
const DANGER: u8 = 203;

pub const MIN_COLS: u16 = 56;
pub const MIN_ROWS: u16 = 21;

/// `Ko` and `En` are the screen texts alone. `Loaded` also has the files of
/// one of the 13 languages, which translate names of the data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Ko,
    En,
    Loaded(&'static Tongue),
}

/// The snapshot says "ko", "en" or the id of another language.
impl serde::Serialize for Language {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self.locale().id {
            "ko_KR" => "ko",
            "en_US" => "en",
            id => id,
        })
    }
}

impl Language {
    pub fn locale(self) -> &'static Locale {
        let id = match self {
            Self::Ko => "ko_KR",
            Self::En => "en_US",
            Self::Loaded(tongue) => return tongue.locale,
        };
        Locale::named(id).expect("a listed language")
    }

    /// Whether the screen text is Korean. Otherwise it is English.
    pub fn korean(self) -> bool {
        self.locale().korean()
    }

    pub fn text<'a>(self, ko: &'a str, en: &'a str) -> &'a str {
        if self.korean() {
            ko
        } else {
            en
        }
    }

    /// Whether a translation file gave at least one entry.
    #[cfg(any(test, feature = "graphics"))]
    pub fn has_files(self) -> bool {
        matches!(self, Self::Loaded(tongue) if !tongue.is_empty())
    }

    /// The translation in the files. None without one.
    pub fn find(self, text: &Text, count: Option<u64>) -> Option<&'static str> {
        match self {
            Self::Ko | Self::En => None,
            Self::Loaded(tongue) => tongue.find(text, count),
        }
    }

    /// Look up an inline display label in the loaded translation files,
    /// enforcing the same length and printability rules as item names.
    pub(super) fn lookup_inline(
        self,
        one: &str,
        context: Option<&str>,
        count: Option<u64>,
    ) -> Option<&'static str> {
        if one.is_empty() {
            return None;
        }
        let found = self.find(&Text { context, one }, count)?;
        let end = found.char_indices().nth(128);
        let cut = &found[..end.map_or(found.len(), |(at, _)| at)];
        if cut.trim().is_empty()
            || cut.chars().any(screen::unprintable)
            || cut.contains("<color_")
            || cut.contains("</color>")
        {
            return None;
        }
        Some(cut)
    }

    /// Translate a potentially multi-line description or dialogue string,
    /// stripping BN color markup and unsafe control/bidi characters.
    pub(super) fn translate_block(self, one: &str, context: Option<&str>) -> String {
        if one.is_empty() {
            return String::new();
        }
        let raw = self
            .find(&Text { context, one }, None)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(one);
        let stripped = crate::translate::strip_markup(raw);
        let mut clean = String::with_capacity(stripped.len());
        for ch in stripped.chars() {
            if ch == '\n' {
                clean.push('\n');
            } else if screen::turns(ch) {
                continue;
            } else if screen::unprintable(ch) {
                clean.push(' ');
            } else {
                clean.push(ch);
            }
        }
        clean
    }

    /// Translate an inline string, falling back to `ko` when Korean, or `one`.
    pub(super) fn translate_inline_owned(
        self,
        one: &str,
        context: Option<&str>,
        count: Option<u64>,
        ko: Option<&str>,
    ) -> String {
        if let Some(found) = self.find(&Text { context, one }, count) {
            let stripped = crate::translate::strip_markup(found);
            let clean: String = stripped
                .chars()
                .take(128)
                .filter(|&ch| !screen::turns(ch))
                .map(|ch| if screen::unprintable(ch) { ' ' } else { ch })
                .collect();
            let trimmed = clean.trim();
            if !trimmed.is_empty() {
                return trimmed.to_owned();
            }
        }
        if self.korean() {
            if let Some(ko) = ko {
                return ko.to_owned();
            }
        }
        one.to_owned()
    }

    pub(crate) fn body_part(self, part: BodyPart) -> &'static str {
        match part {
            BodyPart::Torso => self.text("상체", "Torso"),
            BodyPart::Head => self.text("머리", "Head"),
            BodyPart::Eyes => self.text("눈", "Eyes"),
            BodyPart::ArmL => self.text("왼팔", "L arm"),
            BodyPart::ArmR => self.text("오른팔", "R arm"),
            BodyPart::LegL => self.text("왼다리", "L leg"),
            BodyPart::LegR => self.text("오른다리", "R leg"),
        }
    }
}

/// The parts of a report on the notice line.
struct ReportWords {
    text: String,
    ink: u8,
    faded: String,
    wound: String,
    guard: String,
    /// Columns for `text`.
    room: usize,
}

pub struct View {
    pub language: Language,
    pub color: bool,
}

/// Where a status text is read. The log keeps it for later, when a hint which
/// key to press now makes no sense any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// A line of the screen with this many columns.
    Screen(usize),
    Log,
}

impl From<usize> for Place {
    fn from(width: usize) -> Self {
        Self::Screen(width)
    }
}

impl Place {
    fn width(self) -> usize {
        match self {
            Self::Screen(width) => width,
            Self::Log => messages::WIDE.into(),
        }
    }

    /// A hint about keys, or nothing in the log.
    fn keys(self, hint: &str) -> &str {
        match self {
            Self::Screen(_) => hint,
            Self::Log => "",
        }
    }
}

pub(crate) fn seconds(moves: u64) -> String {
    let rate = u64::from(MOVES_PER_TURN);
    format!("{}.{:02}", moves / rate, moves % rate)
}

fn wall_connects_east(ch: char) -> bool {
    matches!(ch, '─' | '┌' | '└' | '├' | '┬' | '┴' | '┼')
}

fn wall_connects_west(ch: char) -> bool {
    matches!(ch, '─' | '┐' | '┘' | '┤' | '┬' | '┴' | '┼')
}

/// Retain subgram weights so both lists and the inventory show the same total.
fn grams(mg: u64) -> String {
    if mg % 1000 == 0 {
        return (mg / 1000).to_string();
    }
    format!("{}.{:03}", mg / 1000, mg % 1000)
        .trim_end_matches('0')
        .to_owned()
}

/// Exploration and connected sectors use the same creature and inventory
/// presentation. Only the sector has a relay deadline.
fn mapgen_area(game: &Mission) -> bool {
    game.encounter.is_some() || game.in_sector() || game.campaign.is_some()
}

/// Legacy campaigns have a fixed charging point in the valley. In a
/// scenario the player can supply a charger from the local grid.
fn no_charger_on_map(game: &Mission) -> bool {
    if game.scenario_region().is_some() {
        return false;
    }
    game.encounter.is_some()
        || game.in_sector()
        || (game.campaign.is_some() && game.region_kind() != crt_core::overmap::RegionKind::Valley)
}

fn battery_level(game: &Mission, id: u64) -> Option<String> {
    let battery = game.world.battery(id)?;
    Some(format!("{}/{}", battery.charges, battery.capacity))
}

/// Reserve space for shortcuts and quantities even with wide or long BN names.
/// The width of a text is not the sum of its letters: a variation selector
/// (U+FE0F) has none of its own and makes the sign before it wider.
pub(crate) fn fit_name(name: &str, width: usize) -> String {
    if name.width() <= width {
        return name.into();
    }
    let mut label = String::new();
    for ch in name.chars() {
        label.push(ch);
        // One column belongs to the sign for the missing rest.
        if label.width() >= width {
            label.pop();
            break;
        }
    }
    if width > 0 {
        label.push('…');
    }
    label
}

/// Keep the rightmost suffix of `text` that fits within `max_width` terminal
/// columns, always slicing on valid UTF-8 and double-width CJK boundaries.
pub(super) fn fit_tail(text: &str, max_width: usize) -> &str {
    if text.width() <= max_width {
        return text;
    }
    let mut used = 0usize;
    let mut start = text.len();
    for (idx, ch) in text.char_indices().rev() {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + w > max_width {
            break;
        }
        used += w;
        start = idx;
    }
    &text[start..]
}

/// Human-readable localized duration for long spell/mutation timers (`BUG-23`).
pub(super) fn format_duration(language: Language, total_seconds: u64) -> String {
    if total_seconds < 60 {
        return if language.korean() {
            format!("{total_seconds}초")
        } else {
            format!("{total_seconds}s")
        };
    }
    if total_seconds < 3_600 {
        let m = total_seconds / 60;
        let s = total_seconds % 60;
        return if language.korean() {
            if s == 0 {
                format!("{m}분")
            } else {
                format!("{m}분 {s:02}초")
            }
        } else if s == 0 {
            format!("{m}m")
        } else {
            format!("{m}m {s:02}s")
        };
    }
    if total_seconds < 86_400 {
        let h = total_seconds / 3_600;
        let m = (total_seconds % 3_600) / 60;
        return if language.korean() {
            if m == 0 {
                format!("{h}시간")
            } else {
                format!("{h}시간 {m}분")
            }
        } else if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h {m}m")
        };
    }
    let d = total_seconds / 86_400;
    let h = (total_seconds % 86_400) / 3_600;
    if language.korean() {
        if h == 0 {
            format!("{d}일")
        } else {
            format!("{d}일 {h}시간")
        }
    } else if h == 0 {
        format!("{d}d")
    } else {
        format!("{d}d {h}h")
    }
}

impl View {
    /// Map, pickup report and equipment shortcuts share the same glyphs.
    /// The first item that the last action picked up, or a plain step.
    fn pickup_words(&self, game: &Mission) -> &'static str {
        let tr = |ko, en| self.language.text(ko, en);
        match game.world.last_pickup() {
            Some(Item::Battery) => tr("배터리 획득", "Picked up the battery."),
            Some(Item::Bandage) => tr("붕대 획득", "Picked up bandages."),
            Some(Item::Bat) => tr("야구 방망이 획득", "Picked up a bat."),
            Some(Item::Cudgel) => tr("곤봉 획득", "Picked up a cudgel."),
            Some(Item::Flail) => tr("목제 도리깨 획득", "Picked up a flail."),
            Some(Item::Jacket) => tr("가죽 재킷 획득", "Picked up a jacket."),
            Some(Item::Kevlar) => tr("케블라 조끼 획득", "Picked up a Kevlar vest."),
            Some(Item::Dynamic(_)) => tr("보급품 획득", "Supplies collected."),
            None => tr("이동", "Moved"),
        }
    }

    fn item<'a>(&self, game: &'a Mission, item: Item) -> (char, &'a str) {
        match item {
            Item::Battery => ('*', self.language.text("배터리", "Battery")),
            Item::Bandage => ('!', self.language.text("붕대", "Bandages")),
            Item::Bat => ('/', self.language.text("방망이", "Bat")),
            Item::Cudgel => (')', self.language.text("곤봉", "Cudgel")),
            Item::Flail => ('}', self.language.text("도리깨", "Flail")),
            Item::Jacket => ('[', self.language.text("재킷", "Jacket")),
            Item::Kevlar => (']', self.language.text("조끼", "Kevlar")),
            Item::Dynamic(_) => {
                let def = game
                    .world
                    .item_definition(item)
                    .expect("placed item definition");
                let symbol = if def.symbol.width() == Some(1)
                    && !def.symbol.is_whitespace()
                    && def.symbol != '@'
                {
                    def.symbol
                } else {
                    '?'
                };
                let name = self.language.item_name(def);
                (symbol, name)
            }
        }
    }

    /// A check mark identifies each occupied slot even when colors are disabled.
    fn gear_keys(&self, game: &Mission, cols: u16) -> String {
        let world = &game.world;
        let mut keys = String::new();
        let extra = game
            .extra_item()
            .filter(|&item| world.weapon_stats(item).is_some());
        let hands = hands::has_hand_gear(game);
        let compact = hands || (extra.is_some() && cols < 76);
        let mut used = 0;
        for item in Item::WEAPONS.into_iter().chain(Item::ARMORS).chain(extra) {
            let (symbol, name) = self.item(game, item);
            let key = gear_key(item).to_ascii_uppercase();
            let (mark, color) = if world.weapon() == Some(item) || world.armor() == Some(item) {
                ('✓', MINT)
            } else if world.count(item) > 0 {
                (' ', WATER)
            } else {
                (' ', DIM)
            };
            let mut hint = format!(" {mark}{key} {symbol}");
            if !compact || Some(item) == extra {
                let room = usize::from(cols).saturating_sub(used + hint.width() + 1);
                hint.push(' ');
                hint.push_str(&fit_name(name, room));
            }
            used += hint.width();
            keys.push_str(&self.paint(color, hint));
        }
        if hands {
            keys.push_str(&self.hand_keys(game, usize::from(cols).saturating_sub(used)));
        }
        keys
    }

    fn paint(&self, color: u8, text: impl Display) -> String {
        if self.color {
            format!("\x1b[38;5;{color}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    fn tile(
        &self,
        game: &Mission,
        pos: Point,
        cell: Cell,
        guided: bool,
        gaze: &crt_core::Gaze,
        below: Option<&crt_core::Opening>,
    ) -> String {
        let visible = gaze.sees(pos);
        let player = game.world.player();
        if pos == player {
            return self.paint(AMBER, '@');
        }
        // The air beside a roof or a deck hides nothing.
        let known = gaze.known_trap(pos).filter(|_| visible);
        if let Some(trap) = known.filter(|t| below.is_none() || t.action != "ledge") {
            let glyph = if trap.symbol.width() == Some(1) {
                trap.symbol
            } else {
                '^'
            };
            return self.paint(
                if gaze.dangerous_trap(pos) {
                    DANGER
                } else {
                    AMBER
                },
                glyph,
            );
        }
        let populated = mapgen_area(game);
        if !populated && pos == game.relay {
            return self.paint(MINT, '>');
        }
        // The battery is a known objective. Other supplies are revealed by line of sight.
        let shown = gaze.sees_items(pos);
        match game.world.items_at(pos) {
            [(Item::Battery, _), ..] if !populated || game.sector_battery == Some(pos) => {
                return self.paint(AMBER, '*')
            }
            _ if game.sector_gate() == Some(pos) => {
                return self.paint(MINT, if game.in_sector() { '<' } else { 'H' })
            }
            [_, _, ..] if shown => return self.paint(MINT, '&'),
            [(Item::Bandage, _)] if shown => return self.paint(MINT, '!'),
            [(item, _)] if shown => return self.paint(WATER, self.item(game, *item).0),
            _ => {}
        }
        if visible && game.world.map().blood_at(pos).is_some() {
            return self.paint(DANGER, '%');
        }
        if game.levels_enabled()
            && cell.furniture.is_some_and(|f| f.id.starts_with("f_olight"))
            && cell.terrain.id == "t_stairs_down"
        {
            return self.paint(MINT, '>');
        }
        if cell.furniture.is_none() {
            if let Some(below) = below {
                return self.lower_tile(game, below);
            }
        }
        let symbol = match cell.furniture {
            Some(f) => match f.id.as_str() {
                // BN mannequins and shooting targets use the survivor's glyph.
                _ if populated && f.symbol == '@' => '†',
                "f_bench" if game.valley.is_none() => '=',
                "f_bench" => 'h',
                "f_counter" | "f_table" => 'T',
                "f_bed" => 'b',
                _ => f.symbol,
            },
            None => match cell.terrain.id.as_str() {
                "t_tree" | "t_tree_pine" | "t_tree_dead" => '♣',
                "t_tree_young" | "t_underbrush" | "t_shrub" => '%',
                "t_grass" => '·',
                "t_mud" | "t_sand" => '_',
                "t_pavement" => '░',
                "t_bridge" => '=',
                "t_water_dp" => '≈',
                _ => game
                    .world
                    .map()
                    .terrain_symbol(pos)
                    .unwrap_or(cell.terrain.symbol),
            },
        };
        if guided {
            return self.paint(AMBER, if symbol == '+' { '+' } else { '•' });
        }
        let color = if !visible {
            DIM
        } else {
            match symbol {
                '~' | '≈' | '"' => WATER,
                '+' | '\'' | 'X' | '=' => RUST,
                '♣' | '%' => 108,
                '·' | ',' => 65,
                ':' => AMBER,
                '░' => 245,
                '.' => 248,
                _ => PALE,
            }
        };
        self.paint(color, symbol)
    }

    fn objective(&self, session: &Session, cols: u16) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        let phase = game.phase;
        let show_toggle = game.world.survivor().is_some()
            && game.world.boarded_vehicle().is_none()
            && session.mode == Mode::Move
            && !phase.finished();
        let compact = show_toggle && cols < 64;
        let location;
        let goals = tutorial::GoalPanel::new(session, self.language, false);
        let (color, text) = match phase {
            _ if goals.is_some() && !phase.finished() => {
                let goals = goals.expect("checked goals");
                location = format!("{}  {}", tr("튜토리얼", "Tutorial"), goals.headline());
                (WATER, location.as_str())
            }
            Phase::FindBattery | Phase::ReachRelay if game.in_sector() => {
                let id = game.sector_id().expect("active sector");
                location = format!("{}  {id}", tr("구역", "Sector"));
                (WATER, location.as_str())
            }
            Phase::FindBattery if game.sector_battery.is_some() => (
                AMBER,
                tr(
                    "구역에 둔 배터리를 회수하세요.",
                    "Recover the battery in the sector.",
                ),
            ),
            Phase::Exploring if game.campaign.is_some() => {
                location = self.region_title(game);
                (WATER, location.as_str())
            }
            Phase::Exploring => {
                let id = &game.encounter.as_ref().expect("exploration map").id;
                location = format!("{}  {id}", tr("탐색", "Explore"));
                (WATER, location.as_str())
            }
            Phase::FindBattery => (
                AMBER,
                tr(
                    if compact {
                        "* 배터리를 찾아 > 중계기로!"
                    } else {
                        "* 배터리를 찾아 > 중계기로 가져가세요."
                    },
                    "Take the * battery to the > relay.",
                ),
            ),
            Phase::ReachRelay => (
                MINT,
                tr(
                    if compact {
                        "배터리를 챙겼습니다. > 중계기로!"
                    } else {
                        "배터리를 챙겼습니다. > 중계기로 이동하세요."
                    },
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
            Phase::Dead if game.world.victory().is_some_and(|v| v.sacrificed) => (
                MINT,
                tr(
                    "목숨을 희생해 포탈을 닫았습니다. R 재시작",
                    "You gave your life to close the portal. R to restart.",
                ),
            ),
            Phase::Dead => (
                DANGER,
                game.world
                    .needs()
                    .and_then(|n| n.death)
                    .map(|death| self.language.cause(death))
                    .unwrap_or(tr(
                        "사망했습니다. R을 눌러 다시 도전하세요.",
                        "You died. Press R to try again.",
                    )),
            ),
        };
        let body_label;
        let (color, text) = if let Some(body) = game.world.controlled_companion() {
            let name = self.language.resident_name(&game.world, &body.name);
            body_label = format!("{} {} · {text}", tr("조종:", "Body:"), fit_name(name, 14));
            (AMBER, body_label.as_str())
        } else {
            (color, text)
        };
        if game.world.survivor().is_none() {
            return self.paint(color, text);
        }
        // A bracketed key distinguishes the run command from the bandage map symbol.
        // Paused screens and direction prompts show the mode without suggesting a toggle.
        let pace = if game.phase == Phase::Dead {
            tr("사망", "Dead")
        } else {
            self.pace(&game.world)
        };
        let (key, tint) = if game.phase == Phase::Dead {
            ("", DANGER)
        } else if game.world.passenger_only() || game.world.boarded_vehicle().is_some() {
            ("", WATER)
        } else if game.world.is_running() {
            (tr("  [!] 걷기", "  [!] Walk"), AMBER)
        } else {
            (tr("  [!] 달리기", "  [!] Run"), MINT)
        };
        let mobile = (game.phase != Phase::Dead)
            .then(|| self.movement_status(&game.world))
            .flatten();
        let pace = mobile.as_deref().unwrap_or(pace);
        let mut room = usize::from(cols).saturating_sub(1 + pace.width());
        let mut status = String::new();
        if session.safe_mode.enabled && game.phase != Phase::Dead {
            let badge = tr("안전  ", "SAFE  ");
            room = room.saturating_sub(badge.width());
            status.push_str(&self.paint(MINT, badge));
        }
        status.push_str(&self.paint(tint, pace));
        if show_toggle && game.phase != Phase::Dead && !game.world.is_riding() {
            let available = game.world.is_running() || game.world.can_run();
            room = room.saturating_sub(key.width());
            status.push_str(&self.paint(if available { PALE } else { DIM }, key));
        }
        let text = fit_name(text, room.saturating_sub(1));
        let gap = room.saturating_sub(text.width());
        format!("{}{}{status}", self.paint(color, text), " ".repeat(gap))
    }

    /// How the survivor moves, or their seat in a vehicle.
    fn pace(&self, world: &crt_core::World) -> &'static str {
        let tr = |ko, en| self.language.text(ko, en);
        if world.passenger_only() {
            tr("동승", "Passenger")
        } else if world.boarded_vehicle().is_some() {
            tr("운전", "Driving")
        } else if world.is_running() {
            tr("달리기", "Running")
        } else {
            tr("걷기", "Walking")
        }
    }

    fn clock(&self, game: &Mission, title: &str) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let remaining = game.remaining();
        let compact = game.world.survivor().is_some();
        let time = seconds(remaining);
        let (time, size) = if compact {
            let time = format!("{time}{}", tr("초 남음", "s left"));
            let available = usize::from(SIDEBAR_COLS).saturating_sub(time.width() + 3);
            (time, available.min(8))
        } else {
            (format!("{}  {time} s", tr("남은 시간", "Time left")), 16)
        };
        let bars = (remaining * size as u64).div_ceil(game.limit) as usize;
        let time_color = if remaining <= game.limit / 4 {
            RUST
        } else {
            MINT
        };
        let bar = self.paint(
            time_color,
            format!("[{}{}]", "=".repeat(bars), " ".repeat(size - bars)),
        );
        let title = self.paint(RUST, title);
        if compact {
            vec![title, format!("{time} {bar}")]
        } else {
            vec![title, time, bar]
        }
    }

    fn sidebar(&self, game: &Mission) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let point = game.world.player();
        let mut labels = self.clock(game, tr("황혼 중계소", "THE LAST SIGNAL"));
        labels.extend([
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
        ]);
        labels
    }

    /// What a broken weapon left behind: the held part, then the counts on the
    /// floor and lost.
    fn broken_parts(&self, game: &Mission) -> Option<String> {
        let parts = game.world.last_weapon_parts();
        if parts.is_empty() {
            return None;
        }
        let tr = |ko, en| self.language.text(ko, en);
        let count = |fate| parts.iter().filter(|p| p.fate == fate).count();
        // The counts come first: a narrow screen cuts the end of the name.
        let mut text = format!(
            "{}  {} {}  {} {}",
            tr("무기가 부서져 흩어짐", "Weapon broke apart"),
            tr("바닥", "floor"),
            count(PartFate::Dropped),
            tr("소실", "lost"),
            count(PartFate::Destroyed),
        );
        if let Some(held) = parts.iter().find(|p| p.fate == PartFate::Held) {
            let name = game
                .world
                .map()
                .catalog()
                .item_kind(&held.kind)
                .map_or(held.kind.as_str(), |kind| self.item(game, kind).1);
            text.push_str(&format!("  {} {name}", tr("쥠", "holding")));
        }
        Some(text)
    }

    /// Show the physical copy in hand or under the cursor, even when its
    /// type also has an undamaged copy elsewhere in the inventory.
    fn weapon_status(&self, game: &Mission, id: u64, cols: u16) -> Option<String> {
        if let Some(status) = self.ranged_status(game, id, cols) {
            return Some(status);
        }
        let world = &game.world;
        let condition = world.weapon_condition(id)?;
        let tr = |ko, en| self.language.text(ko, en);
        let slot = if world.weapon_instance() == Some(id) {
            tr("들고 있음", "In hand")
        } else {
            tr("미장착", "Not equipped")
        };
        let (color, note) = match world.instance_wear_chance(id) {
            None => (WATER, tr("마모 없음", "No wear").to_owned()),
            Some(_) if condition.damage == condition.max_damage => {
                (DANGER, tr("파괴 직전", "At limit").to_owned())
            }
            Some(chance) => (
                if condition.level > 0 { PINK } else { MINT },
                format!("{} 1/{chance}", tr("마모 확률", "Wear risk")),
            ),
        };
        let status = if world.reinforced(id) {
            // Bashing is unchanged, so it gives way to the wear risk.
            format!(
                "  #{id}  {slot}  {} {} {}/{}  {note}",
                tr("보강", "Reinforced"),
                tr("손상", "Wear"),
                condition.damage,
                condition.max_damage,
            )
        } else {
            format!(
                "  #{id}  {slot}  {} {}/{}  {} {}  {note}",
                tr("손상", "Wear"),
                condition.damage,
                condition.max_damage,
                tr("타격", "Bash"),
                condition.bashing,
            )
        };
        Some(self.paint(color, fit_name(&status, usize::from(cols))))
    }

    /// The row below the map. A storm has it to itself when the last action
    /// left nothing to tell. Otherwise it is noted behind the other report.
    fn event_line(&self, session: &Session, cols: u16) -> String {
        let game = &session.mission;
        let report = |cols| {
            let news = self
                .gun_warning(game, cols)
                .or_else(|| self.flame_line(game, cols))
                .or_else(|| self.toll_line(game, cols))
                .or_else(|| self.temporary_ally(game, cols))
                .or_else(|| {
                    let news = session.refused.is_none() || game.phase.finished();
                    news.then(|| self.action_line(session, cols)).flatten()
                });
            // Pursuers stay on this row for many steps. Leave them beside it.
            match (news, self.owned_ground(game, cols)) {
                (Some(news), Some(owner))
                    if painted_width(&news) + painted_width(&owner) <= usize::from(cols) =>
                {
                    Some(news + &owner)
                }
                (news, owner) => news.or(owner),
            }
        };
        let storm = self.storm_news(session).filter(|_| !game.phase.finished());
        let Some([line, note]) = storm else {
            return report(cols).unwrap_or_else(|| self.supplies_line(game, cols));
        };
        let room = cols.saturating_sub(painted_width(&note) as u16);
        report(room).map_or(line, |text| text + &note)
    }

    /// Items on the ground of a faction stay there when the survivor steps on
    /// them. Say whose they are, or the pickup seems to have failed.
    fn owned_ground(&self, game: &Mission, cols: u16) -> Option<String> {
        if game.phase.finished() {
            return None;
        }
        let owner = game.world.pickup_barred_by()?;
        let text = if self.language.korean() {
            format!("  [,] 줍기   {owner} 소유")
        } else {
            format!("  [,] Take   Owner {owner}")
        };
        Some(self.paint(AMBER, fit_name(&text, usize::from(cols))))
    }

    /// Wear and pickup are mutually exclusive. Use this row for either
    /// event so the hit, retaliation and elapsed time keep their own line.
    fn action_line(&self, session: &Session, cols: u16) -> Option<String> {
        let game = &session.mission;
        if let Some(rising) = self.rising_line(game) {
            // It can be why a work stopped. Name both if the row has room.
            let mut line = format!("  {rising}");
            let work = self.tactics_feedback(game, usize::from(cols).saturating_sub(2));
            if let Some(work) = work.map(|text| format!("  {text}")) {
                if line.width() + work.width() <= usize::from(cols) {
                    line.push_str(&work);
                }
            }
            return Some(self.paint(DANGER, fit_name(&line, usize::from(cols))));
        }
        if let Some(feedback) = self.trap_feedback(game, usize::from(cols).saturating_sub(2)) {
            return Some(format!("  {feedback}"));
        }
        if let Some(line) = self.collapse_line(game, cols) {
            return Some(line);
        }
        if let Some(feedback) = self.vehicle_feedback(game, usize::from(cols).saturating_sub(2)) {
            return Some(self.paint(WATER, format!("  {feedback}")));
        }
        if let Some(feedback) = self.community_feedback(game, usize::from(cols).saturating_sub(2)) {
            return Some(self.paint(WATER, format!("  {feedback}")));
        }
        if let Some(feedback) = self.powers_feedback(game, usize::from(cols).saturating_sub(2)) {
            return Some(self.paint(WATER, format!("  {feedback}")));
        }
        if let Some(feedback) = self.tactics_feedback(game, usize::from(cols).saturating_sub(2)) {
            return Some(self.paint(WATER, format!("  {feedback}")));
        }
        if let Some(feedback) = self.homestead_feedback(game, usize::from(cols).saturating_sub(2)) {
            return Some(self.paint(WATER, format!("  {feedback}")));
        }
        if let Some(feedback) = self.craft_feedback(game, usize::from(cols).saturating_sub(2)) {
            return Some(self.paint(WATER, format!("  {feedback}")));
        }
        if let Some(sign) = crate::controls::extraction::news(session, self.language) {
            return Some(self.paint(PINK, format!("  {sign}")));
        }
        if let Some(&id) = game.world.last_rust().first() {
            if let Some(item) = game.world.instance(id) {
                let action = self.language.text("바닷물 부식", "Salt water corrosion");
                let name = self.instance_name(game, item);
                return Some(self.paint(
                    PINK,
                    fit_name(&format!("  #{id}  {action}  {name}"), usize::from(cols)),
                ));
            }
        }
        if let Some(event) = game.world.last_weapon_wear() {
            let tr = |ko, en| self.language.text(ko, en);
            if let Some(text) = self.broken_parts(game) {
                let status = format!("  #{}  {text}", event.id);
                return Some(self.paint(DANGER, fit_name(&status, usize::from(cols))));
            }
            let action = if event.destroyed {
                tr("무기 파괴", "Weapon broken")
            } else if game
                .world
                .weapon_condition(event.id)
                .is_some_and(|c| c.damage == 0 && c.max_damage > 0)
            {
                tr("보강이 벗겨짐", "Reinforcement worn off")
            } else {
                tr("무기 손상", "Weapon damaged")
            };
            let mut status = format!("  #{}  {action}", event.id);
            let color = if let Some(condition) = game.world.weapon_condition(event.id) {
                status.push_str(&format!(
                    " {}/{}  {} {}",
                    condition.damage,
                    condition.max_damage,
                    tr("타격", "Bash"),
                    condition.bashing,
                ));
                if condition.damage == condition.max_damage {
                    status.push_str(tr("  파괴 직전", "  At limit"));
                    DANGER
                } else {
                    PINK
                }
            } else {
                DANGER
            };
            let name = self.name_of(game, Some(event.id), event.kind);
            return Some(self.paint(
                color,
                fit_name(&format!("{status}   {name}"), usize::from(cols)),
            ));
        }
        let stacks = self.pickups(game);
        if stacks.is_empty() {
            if let Some(impact) = self.impact_line(game, cols) {
                return Some(impact);
            }
            if let Some(summary) = self.combat_summary(game, cols) {
                return Some(summary);
            }
        }
        if stacks.is_empty()
            || (stacks.len() == 1
                && !game.world.stopped_running()
                && !stacks[0].own
                && !matches!(stacks[0].kind, Item::Dynamic(_)))
        {
            // News of the action comes first. A storm is noted behind this line.
            return (!game.phase.finished())
                .then(|| self.timed_event_line(session, cols))
                .flatten();
        }
        let mut names = String::new();
        let mut icons = String::new();
        for (index, stack) in stacks.iter().enumerate() {
            let (symbol, count) = (stack.symbol, stack.count);
            let name = stack.name.fit(usize::from(cols).saturating_sub(13));
            let entry = format!("  {symbol} {name} × {count}");
            if mapgen_area(game) {
                // Several pieces of clothing can share one glyph. Keep the first
                // names and count the remaining stacks instead of repeating it.
                let left = stacks.len() - index;
                let more = format!("  +{left}");
                let reserve = if left > 1 { more.width() } else { 0 };
                if names.width() + entry.width() + reserve > usize::from(cols) {
                    names.push_str(&more);
                    break;
                }
            }
            names.push_str(&entry);
            icons.push_str(&format!(" {symbol}×{count}"));
        }
        let line = if names.width() <= usize::from(cols) {
            names
        } else {
            fit_name(&icons, usize::from(cols))
        };
        Some(self.paint(MINT, line))
    }

    /// What lies nearby, while there is nothing to report.
    fn supplies_line(&self, game: &Mission, cols: u16) -> String {
        if game.phase.finished() {
            return String::new();
        }
        let nearby = game
            .world
            .instances()
            .filter(|it| {
                it.position
                    .is_some_and(|pos| game.world.can_pick_up_at(pos))
            })
            .count();
        if game.world.ranged_enabled() {
            return self.ranged_supplies(game, nearby, cols);
        }
        let mode = if game.world.manual_pickup() {
            self.language.text("수동", "Manual")
        } else {
            self.language.text("자동", "Auto")
        };
        if mapgen_area(game) && game.world.injuries().is_none() {
            let carried = game
                .world
                .instances()
                .filter(|it| it.position.is_none())
                .count();
            return self.paint(
                DIM,
                format!(
                    "  {mode}   {} {nearby}   {} {carried}",
                    self.language.text("주변 물건", "Nearby"),
                    self.language.text("소지", "Carried")
                ),
            );
        }
        self.paint(
            DIM,
            format!(
                "  {mode}   [,] {} {nearby}   [;] {}",
                self.language.text("주변", "Nearby"),
                if game.survival {
                    self.language.text("버리기·장착", "Drop / equip")
                } else {
                    self.language.text("버리기", "Drop")
                }
            ),
        )
    }

    /// Keep the preview and the outcome after confirming a failed operation in sync.
    fn battery_error(&self, game: &Mission, outcome: Outcome) -> &'static str {
        let tr = |ko, en| self.language.text(ko, en);
        match outcome {
            Outcome::BatteryFull => tr("배터리가 가득 찼습니다.", "The battery is full."),
            Outcome::BatteryEmpty => tr("배터리가 비었습니다.", "The battery is empty."),
            Outcome::NotRechargeable => tr(
                "충전할 수 없는 배터리입니다.",
                "This battery is not rechargeable.",
            ),
            Outcome::NoCharger if game.scenario_region().is_some() => tr(
                "전원이 연결된 충전기 옆에서 충전하세요.",
                "Move next to a powered charger.",
            ),
            Outcome::NoCharger if no_charger_on_map(game) => {
                tr("이곳에는 충전기가 없습니다.", "No charger on this map.")
            }
            Outcome::NoCharger => tr(
                "대피소 출발 지점 근처에서 충전하세요.",
                "Charge at or next to the shelter start.",
            ),
            Outcome::NotBattery => tr("배터리를 선택하세요.", "Select a battery."),
            _ => tr(
                "충전 또는 방전할 수 없습니다.",
                "Cannot charge or discharge.",
            ),
        }
    }

    /// The hit that the survivor took and the damage that was blocked.
    fn hurt(&self, game: &Mission) -> (String, String) {
        let tr = |ko, en| self.language.text(ko, en);
        let taken = game.world.damage_taken();
        let wound = if taken > 0 {
            format!("  {} -{taken} HP", tr("피격", "You"))
        } else {
            String::new()
        };
        let blocked = game.world.blocked_damage();
        let guard = if blocked > 0 {
            format!("  {} {blocked}", tr("막기", "Block"))
        } else {
            String::new()
        };
        (wound, guard)
    }

    /// The words of a report beside its additions, and the columns that are
    /// left for them. None without a report.
    fn report_words(&self, session: &Session, cols: u16) -> Option<ReportWords> {
        let report = session.report.as_ref()?;
        if session.refused.is_some() {
            return None;
        }
        let game = &session.mission;
        let since = session.action_start() / u64::from(MOVES_PER_TURN);
        let faded = self.ended(game, since);
        let (mut wound, guard) = self.hurt(game);
        let text = plain(&report.line(&game.world, self.language));
        let room = usize::from(cols).saturating_sub(1 + faded.width());
        let taken = game.world.damage_taken();
        if taken > 0 && text.width() + wound.width() + guard.width() > room {
            wound = format!("  @-{taken}");
        }
        Some(ReportWords {
            room: room.saturating_sub(wound.width() + guard.width()),
            ink: report.tone().ink(),
            text,
            faded,
            wound,
            guard,
        })
    }

    /// What of a long report does not fit on the notice line of a list. The
    /// list shows it above its rows, so the result of an action is whole.
    fn report_rest(&self, session: &Session, cols: u16) -> Vec<String> {
        let world = &session.mission.world;
        if session.notice.is_some() || !world.active_explosives().is_empty() {
            return Vec::new();
        }
        let Some(words) = self.report_words(session, cols) else {
            return Vec::new();
        };
        if words.text.width() <= words.room {
            return Vec::new();
        }
        let head = panels::wrap(&words.text, words.room).swap_remove(0);
        let rest = words.text[head.len()..].trim_start();
        let width = usize::from(cols.saturating_sub(2));
        let mut lines = panels::wrap(rest, width);
        lines.truncate(3);
        lines
    }

    fn message(&self, session: &Session, cols: u16) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        let longer_weapon = tr("사거리가 긴 무기를 드세요.", "Wield a longer weapon.");
        let taken = game.world.damage_taken();
        let (mut wound, guard) = self.hurt(game);
        let wounds = |hit: &str| {
            let mut result = String::new();
            if !hit.is_empty() {
                result.push_str(&self.paint(DANGER, hit));
            }
            if !guard.is_empty() {
                result.push_str(&self.paint(WATER, &guard));
            }
            result
        };
        // The injury screen keeps its last action (including the chosen limb)
        // visible on the final turn and moves elapsed time into the footer.
        if game.phase.finished() && game.world.injuries().is_none() {
            return format!(
                "{}  {} s{}",
                tr("소요 시간", "Elapsed"),
                seconds(game.world.elapsed_moves()),
                wounds(&wound)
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
            Mode::Reach => {
                let range = game.world.reach();
                if range < 2 {
                    return format!("{longer_weapon}  {}", tr("Esc 취소", "Esc cancels"));
                }
                return format!(
                    "{} {range}  {}",
                    tr("사거리", "Reach"),
                    tr(
                        "공격 방향을 선택하세요.  Esc 취소",
                        "Choose a direction.  Esc cancels"
                    )
                );
            }
            Mode::Move
            | Mode::Overmap
            | Mode::Inventory
            | Mode::Nearby
            | Mode::Carried
            | Mode::Treat
            | Mode::Rest
            | Mode::Character
            | Mode::Crafting
            | Mode::Mobility
            | Mode::Powers
            | Mode::Tactics
            | Mode::Homestead
            | Mode::Community
            | Mode::Vehicle
            | Mode::Weather
            | Mode::Combat
            | Mode::Panel
            | Mode::Aim => {}
        }
        if session.mode == Mode::Move {
            if let Some(fall) = game.world.last_mount_fall() {
                return format!(
                    "{}   {} −{} HP   → {},{}",
                    tr("놀란 탈것에서 낙마", "Thrown by a spooked mount"),
                    match (fall.foot, fall.body_part) {
                        (true, BodyPart::LegL) => tr("왼발", "L foot"),
                        (true, BodyPart::LegR) => tr("오른발", "R foot"),
                        _ => self.language.body_part(fall.body_part),
                    },
                    fall.damage,
                    fall.to.x,
                    fall.to.y
                );
            }
        }
        if session.mode == Mode::Move && !game.phase.finished() {
            if let Some(task) = game.world.animal_work() {
                let name = match task.product {
                    crt_core::AnimalProduct::Milk => tr("착유", "Milking"),
                    crt_core::AnimalProduct::Wool => tr("털 깎기", "Shearing"),
                };
                return format!(
                    "_ {name}   {} {}   {}",
                    task.remaining_moves,
                    tr("행동력 남음", "moves left"),
                    tr("계속·취소", "resume/cancel")
                );
            }
            if let Some(task) = game.world.pet_stash_activity() {
                return format!(
                    "_ {}   {} {}",
                    tr("가방 보관 작업", "Pet transfer"),
                    task.remaining_moves,
                    tr("행동력 남음", "moves left")
                );
            }
        }
        if session.mode == Mode::Move && !game.phase.finished() && game.world.webbed() > 0 {
            return format!(
                "{} ×{}   {}",
                tr("거미줄에 덮임", "Webbed"),
                game.world.webbed(),
                if game.scenario_world() {
                    tr(
                        "이동 또는 . 으로 탈출 시도",
                        "Move or press . to break free",
                    )
                } else {
                    tr(". / 이동 / @G 탈출 시도", ". / step / @G to break free")
                }
            );
        }
        if session.mode == Mode::Move && !game.phase.finished() && game.world.mount_webbed() > 0 {
            return format!(
                "{} ×{}   {}",
                tr("탈것 거미줄", "Mount web"),
                game.world.mount_webbed(),
                if game.scenario_world() {
                    tr(
                        "이동 또는 . 으로 탈출 시도",
                        "Move or press . to break free",
                    )
                } else {
                    tr(". / 이동 / @G 탈출 시도", ". / step / @G to break free")
                }
            );
        }
        if session.mode == Mode::Move && !game.phase.finished() && game.world.grabbed() {
            if matches!(
                game.last,
                Some((Outcome::Hit | Outcome::Killed | Outcome::Missed, _))
            ) {
                if let Some(words) = self.report_words(session, cols) {
                    let suffix = if game.scenario_world() {
                        tr("  ·  붙잡힘! 이동 또는 .", "  ·  Grabbed! Move or press .")
                    } else {
                        tr("  ·  붙잡힘! @ → G 탈출", "  ·  Grabbed! @ → G break free")
                    };
                    let room = words.room.saturating_sub(suffix.width());
                    let text = format!("{}{suffix}", fit_name(&words.text, room));
                    return self.paint(words.ink, text);
                }
            }
            if game.scenario_world() {
                return tr(
                    "붙잡힘! 이동 또는 . 으로 탈출 시도 · 적 방향으로 공격",
                    "Grabbed! Move or press . to escape, or attack the holder",
                )
                .into();
            }
            return tr(
                "붙잡힘! @G 탈출 시도 · 적 방향으로 공격",
                "Grabbed! @G break free or attack the holder",
            )
            .into();
        }
        let since = session.action_start() / u64::from(MOVES_PER_TURN);
        let faded = self.ended(game, since);
        // Like an outcome: a danger comes first. Vanished items and wounds are added.
        if let Some(words) = self.report_words(session, cols) {
            // A list shows the rest of a long text in the lines below.
            let text = if session.mode == Mode::Panel && words.text.width() > words.room {
                panels::wrap(&words.text, words.room).swap_remove(0)
            } else {
                fit_name(&words.text, words.room)
            };
            let text = self.paint(words.ink, text);
            let faded = Some(words.faded).filter(|text| !text.is_empty());
            let faded = faded.map_or_else(String::new, |text| self.paint(AMBER, text));
            let mut hit = String::new();
            if !words.wound.is_empty() {
                hit.push_str(&self.paint(DANGER, &words.wound));
            }
            if !words.guard.is_empty() {
                hit.push_str(&self.paint(WATER, &words.guard));
            }
            return format!("{text}{faded}{hit}");
        }
        // BN tells the label on every step onto its mount.
        if session.mode == Mode::Move
            && !game.phase.finished()
            && game.world.boarded_vehicle().is_none()
            && matches!(game.last, Some((Outcome::Moved, _)))
        {
            if let Some(text) = game.world.vehicle_label(game.world.player()) {
                let label = tr("여기 라벨", "Label here");
                return fit_name(
                    &format!("{label}: {text}"),
                    usize::from(cols.saturating_sub(2)),
                );
            }
        }
        if session.mode == Mode::Move
            && !game.phase.finished()
            && game.world.boarded_vehicle().is_some()
        {
            if game.world.rider() {
                return tr(
                    "이동키 걷기   $B 운전대·하차   $L 조명",
                    "Arrows walk   $B wheel or exit   $L lights",
                )
                .into();
            }
            if game.world.passenger_only() {
                return tr("$B 하차   $L 조명", "$B exit   $L lights").into();
            }
            return tr(
                "$E 시동 전환   $L 조명   $B 하차",
                "$E engine   $L lights   $B exit",
            )
            .into();
        }
        if session.mode == Mode::Move
            && !game.phase.finished()
            && !crate::controls::VehicleMenu::nearby(&game.world).is_empty()
            && game.last.map_or(true, |(o, _)| matches!(o, Outcome::Moved))
        {
            return tr(
                "V 차량   $ 조작   $B 탑승",
                "V vehicle   $ controls   $B board",
            )
            .into();
        }
        let answered = game
            .last
            .filter(|_| session.refused.is_none() || game.phase.finished());
        let Some((outcome, cost)) = answered else {
            if session.mode == Mode::Aim {
                return tr(
                    "조준점을 옮길 때는 시간이 흐르지 않습니다.",
                    "Moving the cursor takes no time.",
                )
                .into();
            }
            // Crafting and the lists report on the row above.
            if !faded.is_empty() {
                return self.paint(AMBER, faded.trim_start());
            }
            let notes = game
                .world
                .dose_notes()
                .iter()
                .map(|&note| needs::dose_note_words(self.language, &game.world, note))
                .collect::<Vec<_>>()
                .join(" ");
            if !notes.is_empty() {
                return self.paint(AMBER, fit_name(&notes, usize::from(cols)));
            }
            if let Some(line) = self.pending_work_line(game, cols) {
                return self.paint(AMBER, line);
            }
            if game.world.magic_enabled() {
                return tr(
                    "@ 전술  @C 시체  0 변이·생체공학·주문",
                    "@ tactics   @C bodies   0 mutations / CBMs / spells",
                )
                .into();
            }
            if game.world.mutations_enabled() {
                return tr(
                    "@ 전술·무술  @C 시체  0 변이·생체공학",
                    "@ tactics   @C corpses   0 mutations / CBMs",
                )
                .into();
            }
            if game.world.monster_tactics_enabled() {
                return tr(
                    "@ 전술·무술  @C 시체  @M 교재  ; 장비",
                    "@ tactics   @C corpses   @M manuals   ; gear",
                )
                .into();
            }
            if game.world.ranged_enabled() {
                return tr(
                    "; 무기 선택 후 E 장착 또는 @ 투척",
                    "; select an item, then E to equip or @ to throw.",
                )
                .into();
            }
            if game.survival {
                let damage = game.world.attack_damage();
                let duration =
                    seconds(u64::from(game.world.elapsed_cost(game.world.attack_cost())));
                let duration = duration.strip_suffix(".00").unwrap_or(&duration);
                if game.world.combat_enabled() {
                    return if self.language.korean() {
                        format!("적 쪽으로 이동해 공격  {duration}초  ? 전투 기록")
                    } else {
                        format!("Move into an enemy to attack.  {duration} s  ? log")
                    };
                }
                return if self.language.korean() {
                    format!("적 쪽으로 이동해 공격하세요.  피해 {damage}  /  {duration}초")
                } else {
                    format!("Move into an enemy to attack.  {damage} damage  /  {duration} s")
                };
            }
            return tr(
                "행동할 때만 시간이 흐릅니다.",
                "Time advances only when you act.",
            )
            .into();
        };
        let leg_injury = game
            .world
            .injuries()
            .is_some_and(|health| !health.can_run());
        // A shut door that looks usable needs a reason.
        let locked = session
            .commands()
            .chars()
            .last()
            .and_then(direction_for_key)
            .and_then(|d| game.world.player().neighbor(d))
            .and_then(|at| game.world.locked_door(at));
        let bn_words = self.gear_sentence(game, outcome);
        let description;
        let text = match outcome {
            Outcome::Aimed => tr("조준했습니다.", "Aimed."),
            Outcome::Fired | Outcome::Misfire | Outcome::Thrown => {
                description = self
                    .projectile_message(game, outcome == Outcome::Thrown)
                    .into_owned();
                &description
            }
            Outcome::Reloaded | Outcome::Worn(_) | Outcome::Removed(_) if bn_words.is_some() => {
                description = bn_words.unwrap_or_default();
                &description
            }
            Outcome::Reloaded => tr("장전했습니다.", "Reloaded."),
            Outcome::Unloaded => tr("장전을 해제했습니다.", "Unloaded."),
            Outcome::GunModInstalled(item) | Outcome::GunModRemoved(item) => {
                let verb = if matches!(outcome, Outcome::GunModInstalled(_)) {
                    tr("장착", "Installed")
                } else {
                    tr("분리", "Removed")
                };
                description = format!("{verb}  {}", self.item(game, item).1);
                &description
            }
            Outcome::GunModFailed(reason) => match reason {
                crt_core::GunModFailure::Unchanged => tr(
                    "장착에 실패했습니다. 부착물은 가방에 있습니다.",
                    "Installation failed. Part retained.",
                ),
                crt_core::GunModFailure::Damaged => tr(
                    "장착에 실패해 총기가 손상됐습니다.",
                    "Installation failed. Gun damaged.",
                ),
                crt_core::GunModFailure::Destroyed => tr(
                    "장착에 실패해 총기가 파괴됐습니다.",
                    "Installation failed. Gun destroyed.",
                ),
            },
            Outcome::NoAmmo => self.shot_error(&game.world, outcome),
            Outcome::GunModBlocked(_)
            | Outcome::NoMagazine
            | Outcome::MagazineFull
            | Outcome::NoGun
            | Outcome::TooWeak
            | Outcome::OutOfRange
            | Outcome::CannotThrow => self.ranged_error(outcome),
            Outcome::Charged(amount) | Outcome::Discharged(amount) => {
                let action = if matches!(outcome, Outcome::Charged(_)) {
                    tr("배터리 충전 +", "Battery charged +")
                } else {
                    tr("배터리 방전 -", "Battery discharged -")
                };
                description = format!("{action}{amount}");
                &description
            }
            Outcome::BatteryFull
            | Outcome::BatteryEmpty
            | Outcome::NotRechargeable
            | Outcome::NoCharger
            | Outcome::NotBattery => self.battery_error(game, outcome),
            Outcome::Poured(_) => tr("액체를 옮겨 담았습니다.", "Poured the liquid."),
            Outcome::NotContainer => tr("액체를 담을 수 없습니다.", "Cannot hold liquid."),
            Outcome::EmptyContainer => tr("용기가 비어 있습니다.", "The container is empty."),
            Outcome::ContainerFull => tr("용기에 공간이 부족합니다.", "The container is full."),
            Outcome::IncompatibleLiquid => {
                tr("다른 액체와 섞을 수 없습니다.", "Cannot mix these liquids.")
            }
            Outcome::OpenVessel => tr(
                "내용물을 담으려면 바닥에 놓거나 손에 들고 있어야 합니다!",
                "That must be on the ground or held to hold contents!",
            ),
            Outcome::TooHeavy => tr("운반 무게 한도를 초과합니다.", "Over the weight limit."),
            Outcome::NeedsContainer => tr(
                "용기 없이는 주울 수 없습니다.",
                "Cannot pick this up without a container.",
            ),
            Outcome::CannotDrop => tr(
                "바닥에 놓을 수 없는 물건입니다.",
                "This item cannot be dropped loose.",
            ),
            Outcome::NoStorage => tr("수납 공간이 부족합니다.", "Not enough storage space."),
            Outcome::HandsBusy => tr(
                "양손이 필요해 방패와 함께 쓸 수 없습니다.",
                "This shield blocks two-handed use.",
            ),
            Outcome::ShieldSide(Side::Left) => {
                tr("방패를 왼팔로 옮겼습니다.", "Shield moved to the left arm.")
            }
            Outcome::ShieldSide(Side::Right) => tr(
                "방패를 오른팔로 옮겼습니다.",
                "Shield moved to the right arm.",
            ),
            Outcome::Dropped(item) => {
                description = self.dropped(game, item, game.world.last_drop());
                &description
            }
            Outcome::Running => tr("달리기를 시작합니다.", "Started running."),
            Outcome::Walking => tr("걷기로 전환했습니다.", "Switched to walking."),
            Outcome::TooTired
                if game.world.ranged_enabled() && !session.commands().ends_with('!') =>
            {
                self.ranged_error(outcome)
            }
            Outcome::TooTired if leg_injury => tr(
                "다리 부상으로 달릴 수 없습니다.",
                "Your leg injury prevents running.",
            ),
            Outcome::TooTired => tr(
                "지구력이 10%를 넘어야 달릴 수 있습니다.",
                "Need over 10% stamina to run. Wait with 5.",
            ),
            Outcome::Moved if session.commands().ends_with('>') && game.in_sector() => {
                tr("구역에 들어왔습니다.", "Entered the sector.")
            }
            Outcome::Moved if session.commands().ends_with('<') && !game.in_sector() => {
                tr("대피소로 돌아왔습니다.", "Returned to the shelter.")
            }
            Outcome::Moved if game.world.stopped_running() && leg_injury => {
                tr("다리 부상으로 걷기로 전환", "Leg injury. Now walking.")
            }
            Outcome::Moved if game.world.stopped_running() => {
                tr("지구력 부족으로 걷기로 전환", "Low stamina. Now walking.")
            }
            Outcome::Moved if game.world.last_pickup_blocked() => tr(
                "공간이 부족해 일부 물건을 두고 갔습니다.",
                "Not enough room; some items left behind.",
            ),
            Outcome::Moved if game.world.last_pickups().len() > 1 => {
                tr("보급품 획득", "Supplies collected.")
            }
            Outcome::Moved | Outcome::PickedUp(_) => self.pickup_words(game),
            Outcome::Opened | Outcome::Closed => {
                let opened = outcome == Outcome::Opened;
                let cell = session
                    .commands()
                    .bytes()
                    .next_back()
                    .and_then(|b| crate::controls::direction_for_key(b as char))
                    .and_then(|dir| game.world.player().neighbor(dir))
                    .and_then(|pos| game.world.map().at(pos));
                let id = cell.map_or("", |cell| cell.terrain.id.as_str());
                // The first use of a curtained window moves only the curtains.
                // The glass stays shut, so nobody can pass.
                let curtains = id.contains("door_curtain")
                    || (id.contains("window") || id.contains("curtain"))
                        && cell.is_some_and(|cell| {
                            if opened {
                                cell.move_cost().is_none()
                            } else {
                                !cell.transparent()
                            }
                        });
                match (opened, curtains, id.contains("window")) {
                    (true, true, _) => tr("커튼을 젖혔습니다.", "Opened the curtains."),
                    (false, true, _) => tr("커튼을 닫았습니다.", "Closed the curtains."),
                    (true, _, true) => tr("창문을 열었습니다.", "Opened the window."),
                    (false, _, true) => tr("창문을 닫았습니다.", "Closed the window."),
                    (true, ..) => tr("문을 열었습니다.", "Opened the door."),
                    (false, ..) => tr("문을 닫았습니다.", "Closed the door."),
                }
            }
            Outcome::Blocked if game.world.last_mount_refusal() => tr(
                "탈것이 적에게 다가가기를 거부합니다.",
                "Mount refuses to approach the enemy.",
            ),
            Outcome::Blocked if session.commands().ends_with("+*") => {
                tr("더 정밀하게 조준할 수 없습니다.", "Already at maximum aim.")
            }
            Outcome::Blocked if session.commands().ends_with(['[', ']']) => tr(
                "이미 그쪽에 방패를 찼습니다.",
                "Shield already on that side.",
            ),
            Outcome::Blocked
                if session.commands().ends_with('f')
                    && game.world.dressing_refusal() == Some(UseDenial::Mounted) =>
            {
                tr(
                    "탑승 중에는 할 수 없습니다.",
                    "You can't do that while mounted.",
                )
            }
            Outcome::Blocked
                if session.commands().ends_with('f') && game.world.dressing_refusal().is_some() =>
            {
                tr(
                    "수중에서는 할 수 없습니다.",
                    "You can't do that while underwater.",
                )
            }
            Outcome::Blocked if locked.is_some() => locked
                .as_ref()
                .map_or("", |words| self.language.text(&words.ko, &words.en)),
            Outcome::Blocked => tr("그 방향은 막혀 있습니다.", "Blocked in that direction."),
            Outcome::NoTarget if game.world.reach() < 2 => longer_weapon,
            Outcome::NoTarget => tr("사거리 안에 적이 없습니다.", "No enemy within reach."),
            Outcome::LightOn => tr("손전등을 켰습니다.", "Flashlight on."),
            Outcome::LightOff => tr("손전등을 껐습니다.", "Flashlight off."),
            Outcome::Shouted => tr("크게 소리쳤습니다.", "You shouted."),
            Outcome::Waited => tr("잠시 기다렸습니다.", "Waited."),
            Outcome::Slept if game.world.sleep_question() => {
                tr("잠이 오지 않아 뒤척입니다…", "You toss and turn…")
            }
            Outcome::Slept => tr("잠에서 깼습니다.", "Woke up."),
            Outcome::Consumed(item) => {
                description = doses::taken(self.language, &game.world, item);
                &description
            }
            Outcome::DoseRefused => {
                if let Some((item, denial)) = game.world.last_dose_refusal() {
                    description =
                        needs::dose_denial_words(self.language, &game.world, item, denial);
                    &description
                } else {
                    tr(
                        "복용에 필요한 도구나 불이 없습니다.",
                        "Cannot consume right now.",
                    )
                }
            }
            Outcome::NotFood => tr("먹을 수 없는 물건입니다.", "You cannot consume that."),
            Outcome::TooFull => tr("배가 너무 부릅니다.", "Too full to eat or drink."),
            Outcome::Spoiled => tr("상해서 먹을 수 없습니다.", "Too spoiled to consume."),
            Outcome::Dirty => tr(
                "흙투성이라 먹을 수 없습니다.",
                "Full of dirt. Nobody can eat this.",
            ),
            Outcome::MealRefused(refusal) => {
                let (ko, en) = needs::refusal_words(refusal);
                tr(ko, en)
            }
            Outcome::MealNeedsConsent => {
                tr("먹기 전에 확인이 필요합니다.", "Confirm before eating.")
            }
            Outcome::Hit | Outcome::Killed | Outcome::Missed if game.world.combat_enabled() => {
                description = self.strike_message(game, outcome);
                &description
            }
            Outcome::Missed => tr("빗나갔습니다.", "Missed."),
            Outcome::SwungAtAir => tr("허공을 향해 휘둘렀다.", "You swing at the air."),
            Outcome::StruckBarrier => tr(
                "무기가 중간에 가로막혔습니다.",
                "Something in the way stops your weapon.",
            ),
            Outcome::Hit | Outcome::Killed if mapgen_area(game) => {
                let kind = game.world.last_target().expect("hit target");
                let (_, _, name) = self.enemy(game, kind);
                description = match (self.language.korean(), outcome) {
                    (true, Outcome::Hit) => format!("공격  {name}"),
                    (true, _) => format!("처치!  {name}"),
                    (false, Outcome::Hit) => format!("Hit {name}"),
                    (false, _) => format!("Killed {name}!"),
                };
                &description
            }
            Outcome::Hit => tr("좀비 공격", "Hit zombie"),
            Outcome::Killed => tr("좀비 처치!", "Zombie killed!"),
            Outcome::Bandaged => {
                if let Some(part) = game.world.last_treated() {
                    description = format!(
                        "{}  {}",
                        tr("붕대 감음", "Bandaged"),
                        self.language.body_part(part)
                    );
                    &description
                } else {
                    tr("붕대 감음", "Bandaged")
                }
            }
            Outcome::FullHealth if game.world.injuries().is_some() => tr(
                "이 부위는 치료할 필요가 없습니다.",
                "This part needs no treatment.",
            ),
            Outcome::FullHealth => tr("체력이 가득 찼습니다.", "Already at full health."),
            Outcome::NoBandage => tr("붕대가 없습니다.", "No bandages left."),
            Outcome::Wielded(item)
                if game
                    .world
                    .last_pickups()
                    .iter()
                    .any(|&(kind, _)| kind == item) =>
            {
                let name = self.name_of(game, game.world.weapon_instance(), item);
                description = if self.language.korean() {
                    format!("{name}(을)를 손에 들었습니다.")
                } else {
                    format!("Wielding - {name}")
                };
                &description
            }
            // What is no weapon has a name instead.
            Outcome::Wielded(item) | Outcome::Stowed(item)
                if game.world.weapon_stats(item).is_none() =>
            {
                let held = matches!(outcome, Outcome::Wielded(_));
                let id = game.world.weapon_instance().filter(|_| held);
                let name = self.name_of(game, id, item);
                description = match (held, self.language.korean()) {
                    (true, true) => format!("{name}(을)를 손에 들었습니다."),
                    (true, false) => format!("Wielding - {name}"),
                    (false, true) => format!("{name}(을)를 넣었습니다."),
                    (false, false) => format!("Stowed the {name}."),
                };
                &description
            }
            Outcome::Wielded(Item::Bat) => tr("방망이를 들었습니다.", "Wielding the bat."),
            Outcome::Wielded(Item::Cudgel) => tr("곤봉을 들었습니다.", "Wielding the cudgel."),
            Outcome::Wielded(Item::Flail) => tr("도리깨를 들었습니다.", "Wielding the flail."),
            Outcome::Stowed(Item::Bat) => tr("방망이를 넣었습니다.", "Stowed the bat."),
            Outcome::Stowed(Item::Cudgel) => tr("곤봉을 넣었습니다.", "Stowed the cudgel."),
            Outcome::Stowed(Item::Flail) => tr("도리깨를 넣었습니다.", "Stowed the flail."),
            Outcome::Worn(Item::Jacket) => tr("재킷을 입었습니다.", "Put on the jacket."),
            Outcome::Worn(Item::Kevlar) => tr("조끼를 입었습니다.", "Put on the Kevlar vest."),
            Outcome::Removed(Item::Jacket) => tr("재킷을 벗었습니다.", "Took off the jacket."),
            Outcome::Removed(Item::Kevlar) => tr("조끼를 벗었습니다.", "Took off the vest."),
            Outcome::MissingGear(Item::Bat) => tr("방망이가 없습니다.", "No bat in inventory."),
            Outcome::MissingGear(Item::Cudgel) => tr("곤봉이 없습니다.", "No cudgel in inventory."),
            Outcome::MissingGear(Item::Flail) => tr("도리깨가 없습니다.", "No flail in inventory."),
            Outcome::MissingGear(Item::Jacket) => tr("재킷이 없습니다.", "No jacket in inventory."),
            Outcome::MissingGear(Item::Kevlar) => tr("조끼가 없습니다.", "No vest in inventory."),
            Outcome::Wielded(Item::Dynamic(_)) => {
                tr("새 무기를 들었습니다.", "Wielding the new weapon.")
            }
            Outcome::Stowed(Item::Dynamic(_)) => tr("무기를 넣었습니다.", "Stowed the weapon."),
            Outcome::MissingGear(item @ Item::Dynamic(_))
                if game.world.combat_enabled() && game.world.armor_stats(item).is_some() =>
            {
                tr("먼저 방어구를 주우세요.", "Pick up the armor first.")
            }
            Outcome::MissingGear(Item::Dynamic(_)) => {
                tr("먼저 무기를 주우세요.", "Pick up the weapon first.")
            }
            Outcome::Worn(item @ Item::Dynamic(_)) | Outcome::Removed(item @ Item::Dynamic(_))
                if game.world.combat_enabled() && hands::hand_armor(game, item).is_none() =>
            {
                let verb = if matches!(outcome, Outcome::Worn(_)) {
                    tr("착용", "Wearing")
                } else {
                    tr("벗음", "Removed")
                };
                description = format!("{verb}  {}", self.item(game, item).1);
                &description
            }
            Outcome::Worn(item @ Item::Dynamic(_)) => {
                if game
                    .world
                    .armor_stats(item)
                    .is_some_and(|armor| armor.is_shield())
                {
                    match game.world.shield_side() {
                        Some(Side::Left) => {
                            tr("왼팔에 방패를 찼습니다.", "Shield on the left arm.")
                        }
                        Some(Side::Right) => {
                            tr("오른팔에 방패를 찼습니다.", "Shield on the right arm.")
                        }
                        // A blow may destroy the shield during the same action.
                        None => tr("방패를 찼습니다.", "Equipped the shield."),
                    }
                } else {
                    tr("장갑을 꼈습니다.", "Wearing gloves.")
                }
            }
            Outcome::Removed(item @ Item::Dynamic(_)) => {
                if game
                    .world
                    .armor_stats(item)
                    .is_some_and(|armor| armor.is_shield())
                {
                    tr("방패를 벗었습니다.", "Removed the shield.")
                } else {
                    tr("장갑을 벗었습니다.", "Removed the gloves.")
                }
            }
            Outcome::Wielded(_)
            | Outcome::Stowed(_)
            | Outcome::Worn(_)
            | Outcome::Removed(_)
            | Outcome::MissingGear(_) => unreachable!("incompatible equipment and outcome"),
        };
        let notes = game
            .world
            .dose_notes()
            .iter()
            .map(|&note| needs::dose_note_words(self.language, &game.world, note))
            .collect::<Vec<_>>()
            .join(" ");
        let text = if notes.is_empty() {
            text.to_owned()
        } else if outcome == Outcome::Waited || text.is_empty() {
            notes
        } else {
            format!("{text} {notes}")
        };
        let symptoms = game.world.needs().and_then(|n| n.infestation);
        let (color, effect) = if symptoms.is_some_and(|p| p.last_vomit_turn > since) {
            (DANGER, tr("  구토", "  Vomited").to_owned())
        } else if symptoms.is_some_and(|p| p.last_cough_turn > since) {
            (AMBER, tr("  기침", "  Coughed").to_owned())
        } else if let Some(kind) = game
            .world
            .last_target()
            .filter(|_| outcome != Outcome::Missed)
        {
            let (symbol, _, _) = self.enemy(game, kind);
            let dealt = game.world.damage_dealt();
            (AMBER, format!("  {symbol} -{dealt} HP"))
        } else if game.world.healed() > 0 {
            (MINT, format!("  +{} HP", game.world.healed()))
        } else {
            (PALE, String::new())
        };
        // Measure before adding ANSI escapes. A long strike can accumulate many blocked hits.
        let mut time = format!("  {} s", seconds(cost));
        let effects = effect.width() + faded.width();
        let width = 1 + text.width() + effects + wound.width() + guard.width() + time.width();
        if width > usize::from(cols) {
            if taken > 0 {
                wound = format!("  @-{taken}");
            }
            time = format!(" {}s", seconds(cost));
        }
        let text = fit_name(
            &text,
            usize::from(cols)
                .saturating_sub(1 + effects + wound.width() + guard.width() + time.width()),
        );
        let effect = if effect.is_empty() {
            effect
        } else {
            self.paint(color, effect)
        };
        let faded = if faded.is_empty() {
            faded
        } else {
            self.paint(AMBER, faded)
        };
        format!("{text}{effect}{faded}{}{time}", wounds(&wound))
    }

    fn guide(session: &Session, exits: &[campaign::Exit]) -> Option<Guide> {
        let game = &session.mission;
        if !session.guide || game.scenario_world() || session.aim.is_some() || game.phase.finished()
        {
            None
        } else if let Some(direction) = session.guide_exit {
            exits
                .iter()
                .find(|exit| exit.direction == direction)
                .and_then(|exit| Guide::to_cached(session, exit.position))
        } else if let Some(at) = session.guide_stair {
            Guide::to_cached(session, at)
        } else {
            Guide::plan_cached(session)
        }
    }

    /// One amber row of tutorial instructions or the due hint for text screens.
    fn tutorial_advice(&self, session: &Session, cols: u16) -> Option<String> {
        if session.mode != Mode::Move
            || session.aim.is_some()
            || session.turret_aim().is_some()
            || session.map_cursor().is_some()
            || session.mission.phase.finished()
        {
            return None;
        }
        let goals = tutorial::GoalPanel::new(session, self.language, false)?;
        let advice = goals.advice().replace('\n', " ");
        let text = fit_name(&advice, usize::from(cols.saturating_sub(2)));
        Some(format!(" {}", self.paint(AMBER, text)))
    }

    fn local_map(
        &self,
        session: &Session,
        cols: u16,
        rows: u16,
        sight: Option<&Sight>,
    ) -> Vec<String> {
        let game = &session.mission;
        let map = game.world.map();
        let exits = campaign::exits(game);
        let guide = Self::guide(session, &exits);
        // Preserve the original relay view. Follow the player on larger maps and clamp at edges.
        let wide = cols >= 76;
        // Four columns separate the map from the left edge and the sidebar.
        let avail_width = cols.saturating_sub(SIDEBAR_COLS + 4) / if wide { 2 } else { 1 };
        let width = avail_width.min(map.width());
        let reserve = u16::from(self.tutorial_advice(session, cols).is_some());
        let height = rows.saturating_sub(7 + reserve).min(map.height());
        let player = game.world.player();
        let signs = panels::signs(session);
        let electric: std::collections::HashSet<_> =
            game.world.electrosense().into_iter().collect();
        let focus = sight
            .map(|s| s.target)
            .or(session.map_cursor().map(|cursor| cursor.at))
            .unwrap_or(player);
        let left = focus.x.saturating_sub(width / 2).min(map.width() - width);
        let top = focus
            .y
            .saturating_sub(height / 2)
            .min(map.height() - height);
        // Use the same visibility test for the map and the nearest enemy readout.
        // With senses, the readout also covers what the survivor sees beyond the
        // drawn map, as the news of the last action does. Without them sight
        // has no range, and only what is drawn counts as in view.
        let listed = |p: Point| {
            game.world.senses_enabled()
                || (left..left + width).contains(&p.x) && (top..top + height).contains(&p.y)
        };
        let visible: Vec<_> = game
            .world
            .monsters()
            .iter()
            .filter(|z| z.position != player && listed(z.position) && game.world.can_see_monster(z))
            .collect();
        let foes: Vec<_> = game
            .world
            .npcs()
            .filter(|n| n.alive() && n.hostile && n.zone == game.world.active_zone())
            .filter(|n| listed(n.position) && game.world.can_see(n.position))
            .collect();
        let panel = match (sight, &game.valley) {
            (Some(sight), _) => self.aim_sidebar(game, sight),
            (_, _) if mapgen_area(game) => {
                self.encounter_sidebar(session, (&visible, &foes), guide.as_ref(), &exits)
            }
            (_, Some(valley)) => {
                self.valley_sidebar(game, &valley.region, guide.as_ref(), &visible)
            }
            (_, None) => self.sidebar(game),
        };
        // The map shows what the eyes see, which after a peek is the view from
        // the corner. The readout above stays with the survivor.
        let gaze = game.world.gaze();
        let glyphs: Vec<_> = game
            .world
            .monsters()
            .iter()
            .filter(|z| z.position != player && gaze.sees_creature(z))
            .collect();
        let mut lines = Vec::new();
        let lower = openings::by_square(gaze.openings());
        let bodies: std::collections::HashSet<_> =
            game.world.corpses().map(|c| c.position).collect();
        for y in top..top + height {
            let mut row = String::from(" ");
            for x in left..left + width {
                let pos = Point { x, y };
                let cell = map.at(pos).expect("coordinates within map bounds");
                let in_sight = gaze.sees(pos);
                let hidden = game.world.senses_enabled() && !in_sight;
                let guided = Some(pos) != session.guide_stair
                    && guide.as_ref().is_some_and(|g| g.path.contains(&pos));
                let monster = glyphs.iter().find(|m| m.position == pos);
                let resident = self.visible_npc(game, pos, in_sight);
                let someone = monster.is_some() || resident.is_some();
                let charge = pos != player
                    && !hidden
                    && game
                        .world
                        .active_explosives()
                        .iter()
                        .any(|it| it.position == pos);
                let field = self.field_marker(&game.world, pos, in_sight);
                let vehicle = pos != player && in_sight && game.world.vehicle_at(pos).is_some();
                let body =
                    pos != player && in_sight && gaze.can_look_into(pos) && bodies.contains(&pos);
                let exit = exits
                    .iter()
                    .find(|exit| exit.position == pos && pos != player);
                // Each of these is drawn above a trap and hides its sign.
                let covered = vehicle || body || exit.is_some();
                let marker = sight
                    .filter(|s| pos != player && (!hidden || pos == s.target))
                    .and_then(|s| s.marker(pos, someone))
                    .or_else(|| {
                        let sign = signs.iter().rev().find(|mark| mark.at == pos)?;
                        let occupied = someone || pos == player;
                        let danger = charge
                            || field.is_some() && game.world.harmful_field(pos)
                            || (in_sight && !covered && gaze.dangerous_trap(pos));
                        let letter = sign.letter(occupied || danger)?;
                        Some((sign.tone.ink(), letter))
                    });
                if let Some((color, symbol)) = marker {
                    row.push_str(&self.paint(color, symbol));
                } else if electric.contains(&pos) {
                    row.push_str(&self.paint(DANGER, '?'));
                } else if game.world.antennae_sense(pos) {
                    row.push_str(&self.paint(AMBER, '?'));
                } else if hidden {
                    if let Some(below) = lower.get(&(y, x)).filter(|_| exit.is_none()) {
                        row.push_str(&self.lower_tile(game, below));
                    } else {
                        row.push_str(&self.memory_tile(&game.world, pos));
                    }
                } else if let Some(monster) = monster {
                    let (symbol, color, _) = self.live_monster(game, monster);
                    row.push_str(&if on_fire(&game.world, monster) {
                        self.burning(color, symbol)
                    } else {
                        self.paint(color, symbol)
                    });
                } else if let Some(hostile) = resident {
                    row.push_str(&self.paint(
                        if hostile { DANGER } else { MINT },
                        if hostile { 'X' } else { 'N' },
                    ));
                } else if charge {
                    row.push_str(&self.paint(DANGER, '^'));
                } else if let Some(field) = field {
                    row.push_str(&field);
                } else if vehicle {
                    let symbol = match game.world.vehicle_door(pos) {
                        Some(true) => '\'',
                        Some(false) => '+',
                        None => 'V',
                    };
                    let color = match game.world.vehicle_stain(pos) {
                        0 => WATER,
                        stain if stain > crt_core::vehicles::SOAKED => DANGER,
                        _ => PINK,
                    };
                    row.push_str(&self.paint(color, symbol));
                } else if body {
                    row.push_str(&self.paint(PINK, '%'));
                } else if let Some(exit) = exit {
                    let selected = Some(exit.direction) == session.guide_exit;
                    row.push_str(&self.paint(
                        if selected { AMBER } else { MINT },
                        valley::arrow(exit.direction),
                    ));
                } else {
                    row.push_str(&self.tile(game, pos, cell, guided, &gaze, lower.get(&(y, x))));
                }
                let blazing = marker.is_none()
                    && monster.is_some_and(|m| !self.color && on_fire(&game.world, m));
                if wide {
                    let east_connects = pos.neighbor(Direction::East).is_some_and(|e| {
                        let e_in_sight = !game.world.senses_enabled() || gaze.sees(e);
                        let (here_wall, here_auto) = if !hidden {
                            let wall = cell.terrain.connect_group.as_deref() == Some("WALL");
                            (
                                wall,
                                wall && cell.terrain.flags.contains("AUTO_WALL_SYMBOL"),
                            )
                        } else {
                            let sym = game.world.remembered(pos).is_some_and(wall_connects_east);
                            (sym, sym)
                        };
                        let (east_wall, east_auto) = if e_in_sight {
                            map.at(e).map_or((false, false), |c| {
                                let wall = c.terrain.connect_group.as_deref() == Some("WALL");
                                (wall, wall && c.terrain.flags.contains("AUTO_WALL_SYMBOL"))
                            })
                        } else {
                            let sym = game.world.remembered(e).is_some_and(wall_connects_west);
                            (sym, sym)
                        };
                        here_wall && east_wall && (here_auto || east_auto)
                    });
                    if blazing {
                        row.push('▲');
                    } else if east_connects {
                        row.push_str(&self.paint(DIM, '─'));
                    } else {
                        row.push(' ');
                    }
                }
            }
            if let Some(label) = panel.get(usize::from(y - top)) {
                if wide && width < avail_width && game.campaign.is_some() {
                    row.push_str(&" ".repeat(usize::from(avail_width - width) * 2));
                }
                row.push_str("   ");
                row.push_str(label);
            }
            row.truncate(row.trim_end().len());
            lines.push(row);
        }
        lines
    }

    pub fn frame(&self, session: &Session, cols: u16, rows: u16) -> String {
        self.screen(session, cols, rows).render(self.color)
    }

    /// The three header lines (title, objective, notice) plus whether the F1 hint fits in the title.
    pub(super) fn frame_header(
        &self,
        session: &Session,
        cols: u16,
        draw_map: bool,
    ) -> (Vec<String>, &'static str, bool) {
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        let subtitle = match game.seed() {
            Some(seed) => format!("{} {seed}", tr("시드", "Seed")),
            None => format!("v{}", env!("CARGO_PKG_VERSION")),
        };
        let subtitle = if let Some(now) = game.clock() {
            let can_wait = session.mode == Mode::Move && !game.phase.finished();
            self.clock_title(
                now,
                game.world.shows_exact_time(),
                can_wait,
                &subtitle,
                cols,
            )
        } else {
            subtitle
        };
        let action_hint = tr("   F1 행동", "   F1 Menu");
        let hint_in_header = draw_map
            && " CATACLYSM  RUSTY TWILIGHT    ".len() + subtitle.width() + action_hint.width()
                <= usize::from(cols);
        let subtitle = if hint_in_header {
            format!("{subtitle}{action_hint}")
        } else {
            subtitle
        };
        let lines = vec![
            format!(
                " {}  {}    {}",
                self.paint(PALE, "CATACLYSM"),
                self.paint(RUST, "RUSTY TWILIGHT"),
                subtitle
            ),
            format!(" {}", self.objective(session, cols)),
            match &session.notice {
                Some(Notice::SectorGate) => self.sector_hint(game, cols),
                Some(notice) => {
                    let (tone, text) = self.notice(game, notice);
                    self.paint(tone.ink(), fit_name(&text, usize::from(cols)))
                }
                None if session.mode == Mode::Overmap
                    && game.sector_id().is_some()
                    && !game.phase.finished() =>
                {
                    self.sector_hint(game, cols)
                }
                None if session.mode == Mode::Combat => self.combat_totals(game, cols),
                None if matches!(
                    session.mode,
                    Mode::Move
                        | Mode::Aim
                        | Mode::Rest
                        | Mode::Character
                        | Mode::Crafting
                        | Mode::Mobility
                        | Mode::Powers
                        | Mode::Tactics
                        | Mode::Homestead
                        | Mode::Community
                        | Mode::Vehicle
                        | Mode::Weather
                        | Mode::Panel
                ) && !game.phase.finished()
                    && !game.world.active_explosives().is_empty() =>
                {
                    self.explosive_warning(game, cols)
                }
                None if session.mode == Mode::Move
                    && !game.phase.finished()
                    && session.autodriving().is_some() =>
                {
                    let goal = session
                        .autodriving()
                        .and_then(|id| game.world.vehicle_autodrive_destination(id))
                        .map(|(_, at)| at);
                    let text = match goal {
                        Some(at) if self.language.korean() => format!(
                            " 자동 주행 중 ({},{}) · 아무 키나 누르면 멈춥니다.",
                            at.x, at.y
                        ),
                        Some(at) => {
                            format!(" Auto-driving to ({},{}). Press a key to stop.", at.x, at.y)
                        }
                        None => tr(
                            " 자동 주행 중 · 아무 키나 누르면 멈춥니다.",
                            " Auto-driving. Press a key to stop.",
                        )
                        .to_owned(),
                    };
                    self.paint(MINT, fit_name(&text, usize::from(cols)))
                }
                None if session.mode == Mode::Panel && session.report.is_some() => {
                    format!(" {}", self.message(session, cols))
                }
                None if matches!(
                    session.mode,
                    Mode::Treat
                        | Mode::Rest
                        | Mode::Character
                        | Mode::Crafting
                        | Mode::Mobility
                        | Mode::Powers
                        | Mode::Tactics
                        | Mode::Homestead
                        | Mode::Community
                        | Mode::Vehicle
                        | Mode::Weather
                        | Mode::Panel
                ) =>
                {
                    self.paused_clock(game)
                }
                None if game.world.injuries().is_some()
                    && matches!(
                        session.mode,
                        Mode::Move | Mode::Open | Mode::Close | Mode::Reach | Mode::Aim
                    ) =>
                {
                    self.injury_summary(game, cols)
                }
                None if session.mode == Mode::Inventory => game
                    .world
                    .weapon_instance()
                    .and_then(|id| self.weapon_status(game, id, cols))
                    .or_else(|| {
                        (!game.phase.finished() && hands::has_hand_gear(game))
                            .then(|| self.hand_keys(game, usize::from(cols)))
                    })
                    .unwrap_or_default(),
                None if game.survival
                    && !game.phase.finished()
                    && matches!(
                        session.mode,
                        Mode::Move | Mode::Open | Mode::Close | Mode::Reach
                    ) =>
                {
                    if mapgen_area(game) {
                        self.encounter_gear(game, cols)
                    } else {
                        self.gear_keys(game, cols)
                    }
                }
                None => String::new(),
            },
        ];
        (lines, action_hint, hint_in_header)
    }

    /// The painted text of a screen. Only `Screen::parse` reads it.
    fn frame_content(&self, session: &Session, cols: u16, rows: u16, draw_map: bool) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        let (mut lines, action_hint, hint_in_header) = self.frame_header(session, cols, draw_map);
        #[cfg(feature = "lua")]
        if let Some(menu) = game.world.lua_start_menu() {
            let width = usize::from(cols.saturating_sub(3));
            let refused = usize::from(matches!(session.refused, Some(Some(_))));
            lines.truncate(1);
            lines.push(self.paint(MINT, fit_name(&menu.title, width)));
            for (id, (label, description)) in &menu.options {
                lines.push(fit_name(&format!(" {id}  {label}"), width));
                if usize::from(rows) >= menu.options.len() * 2 + 3 + refused {
                    lines.push(fit_name(&format!("    {description}"), width));
                }
            }
            lines.push(tr(" 0 취소   P 저장   Q 종료", " 0 cancel   P save   Q quit").into());
            return lines.join("\n");
        }
        if let Some((_, plan)) = &session.stair_push {
            let width = usize::from(cols.saturating_sub(2));
            let [x, y, z] = plan.to;
            lines.extend([
                self.paint(
                    AMBER,
                    tr(" 착지점에 적이 있습니다.", " Hostile on the landing."),
                ),
                fit_name(
                    &format!(
                        " {}   {}",
                        tr("방해하는 적", "Blocker"),
                        self.language
                            .monster_name_by_id(game.world.map().catalog(), &plan.blocker)
                    ),
                    width,
                ),
                format!(" {}   ({x},{y}) Z{z:+}", tr("우회 위치", "Exit tile")),
                format!(
                    " {}   {} {}",
                    tr("예상 비용", "Cost"),
                    plan.elapsed_moves,
                    tr("행동력", "moves")
                ),
                tr(
                    " Y 밀고 지나가기   N / Esc 취소",
                    " Y push past   N / Esc cancel",
                )
                .into(),
                tr(" P 저장   Q 종료", " P save   Q quit").into(),
            ]);
        } else if let Some((dir, [x, y, z])) = session.stair_one_way {
            let prompt = if dir == crt_core::overmap::Vertical::Up {
                tr(
                    " 이 계단으로는 다시 내려오지 못할 수도 있습니다. 계속 올라갑니까?",
                    " You may be unable to return back down these stairs.  Continue up?",
                )
            } else {
                tr(
                    " 내려가는 길 절반쯤에 낭떠러지가 있습니다. 뛰어내립니까?",
                    " There is a sheer drop halfway down.  Jump?",
                )
            };
            lines.extend([
                self.paint(AMBER, prompt),
                format!(" {}   ({x},{y}) Z{z:+}", tr("도착 위치", "Landing")),
                tr(" Y 예   N / Esc 취소", " Y yes   N / Esc cancel").into(),
                tr(" P 저장   Q 종료", " P save   Q quit").into(),
            ]);
        } else if session.mode == Mode::Combat {
            lines.extend(self.combat_panel(session, cols));
        } else if session.mode == Mode::Character {
            lines.extend(self.character_panel(session, cols, rows));
        } else if session.mode == Mode::Weather {
            let room = usize::from(rows).saturating_sub(lines.len());
            lines.extend(self.weather_panel(game, cols, room));
        } else if session.mode == Mode::Vehicle {
            lines.extend(self.vehicle_panel(session, cols, rows));
        } else if session.mode == Mode::Community {
            lines.extend(self.community_panel(session, cols, rows));
        } else if session.mode == Mode::Powers {
            lines.extend(self.powers_panel(session, cols, rows));
        } else if session.mode == Mode::Tactics {
            lines.extend(self.tactics_panel(session, cols, rows));
        } else if session.mode == Mode::Mobility {
            lines.extend(self.mobility_panel(session, cols));
        } else if session.mode == Mode::Homestead {
            lines.extend(self.homestead_panel(session, cols, rows));
        } else if session.mode == Mode::Crafting {
            lines.extend(self.crafting_panel(session, cols, rows));
        } else if session.mode == Mode::Rest {
            lines.extend(self.rest_panel(session, cols));
        } else if session.mode == Mode::Treat {
            lines.extend(self.treatment_panel(session, cols));
        } else if let Some(rows) = self.list_rows(session, cols, rows) {
            lines.extend(rows.iter().map(|row| self.painted(&row.line)));
            lines.push(self.list_keys(session));
        } else if session.mode == Mode::Nearby && session.menu.pickup.is_some() {
            lines.extend(self.pickup_lines(session, cols, rows));
        } else if session.mode.item_list() {
            let items = session.menu.rows(&game.world, session.mode);
            if session.notice.is_none() && hands::has_hand_gear(game) {
                let selected = session.menu.index(&items).map(|i| items[i].id);
                lines[2] = self.hand_summary(game, selected, cols);
            }
            lines.extend(self.items(session, &items, cols, rows));
        } else if session.mode == Mode::Inventory {
            lines.extend(self.inventory(game, cols, rows));
        } else if draw_map && session.scenario_chart_open() {
            self.terminal_chart(session, cols, rows, &mut lines);
        } else if session.mode == Mode::Overmap && game.campaign.is_some() {
            lines.extend(self.campaign_map(session, cols, rows));
        } else if let (Some(valley), Mode::Overmap) = (&game.valley, session.mode) {
            lines.extend(self.overmap(game, &valley.region));
            lines.push(String::new());
            lines.push(
                if game.phase == Phase::FindBattery
                    && (game.sector_battery.is_some()
                        || valley.region.landmark(crt_core::overmap::Site::Depot)
                            != Some(game.battery))
                {
                    tr(
                        " @ 현재 구역   * 배터리   D 창고   > 중계탑",
                        " @ You   * Battery   D Depot   > Radio tower",
                    )
                } else {
                    tr(
                        " @ 현재 구역   * 창고   > 중계탑",
                        " @ Your sector   * Depot   > Radio tower",
                    )
                }
                .into(),
            );
            lines.push(
                tr(
                    " 지도를 보는 동안 시간은 멈춥니다.",
                    " Time is paused while viewing the map.",
                )
                .into(),
            );
            lines.push(
                tr(
                    " M / Esc 돌아가기   P 저장   R 재시작   Q 종료",
                    " M / Esc back   P save   R restart   Q quit",
                )
                .into(),
            );
        } else {
            let sight = session
                .aim
                .map(|cursor| Sight::new(&game.world, cursor))
                .or_else(|| Some(Sight::turret(&game.world, session.turret_aim()?)));
            if draw_map {
                lines.extend(self.local_map(session, cols, rows, sight.as_ref()));
                if let Some(advice) = self.tutorial_advice(session, cols) {
                    lines.push(advice);
                }
            }
            lines.push(if let Some(sight) = &sight {
                self.aim_hint(&game.world, sight)
            } else if let Some(cursor) = session.map_cursor() {
                self.cursor_hint(game, cursor.at, cols)
            } else if session.mode == Mode::Move {
                self.event_line(session, cols)
            } else {
                String::new()
            });
            let mut message = match session.map_cursor() {
                Some(cursor) => self.cursor_task(session, cursor, cols),
                None => self.message(session, cols),
            };
            if draw_map
                && !hint_in_header
                && painted_width(&message) + action_hint.width() < usize::from(cols)
            {
                message.push_str(action_hint);
            }
            lines.push(format!(" {}", self.paint(PALE, message)));
            if let Some(cursor) = session.aim {
                lines.extend(self.aim_keys(cursor, &game.world));
            } else if session.map_cursor().is_some() {
                lines.extend(self.cursor_keys(session));
            } else if game.scenario_world() && game.phase.finished() {
                lines.push(
                    tr(
                        " I 소지품   [;] 상세 정보   [\\] 기록",
                        " I inventory   [;] Item details   [\\] Log",
                    )
                    .into(),
                );
                lines.push(tr(" R 재시작   Q 종료", " R restart   Q quit").into());
            } else if game.phase.finished() && (game.in_sector() || game.campaign.is_some()) {
                lines.push(
                    tr(
                        " M 지역 지도   I 소지품   [;] 상세 정보   [\\] 기록",
                        " M overmap   I inventory   [;] Item details   [\\] Log",
                    )
                    .into(),
                );
                lines.push(
                    if game.world.combat_enabled() {
                        tr(
                            " ? 전투 기록   P 저장   R 재시작   Q 종료",
                            " ? combat log   P save   R restart   Q quit",
                        )
                    } else {
                        tr(
                            " P 저장   R 재시작   Q 종료",
                            " P save   R restart   Q quit",
                        )
                    }
                    .into(),
                );
            } else if game.phase.finished() && game.world.injuries().is_some() {
                lines.push(format!(
                    " {}  {} s   {}   {}",
                    tr("소요 시간", "Elapsed"),
                    seconds(game.world.elapsed_moves()),
                    tr("[;] 소지품 상세", "[;] Item details"),
                    tr("[\\] 기록", "[\\] Log")
                ));
                lines.push(
                    if game.world.combat_enabled() {
                        tr(
                            " I 소지품   ? 전투   P 저장   R 재시작   Q 종료",
                            " I inventory   ? combat   P save   R restart   Q quit",
                        )
                    } else {
                        tr(
                            " I 소지품   P 저장   R 재시작   Q 종료",
                            " I inventory   P save   R restart   Q quit",
                        )
                    }
                    .into(),
                );
            } else if session.mode == Mode::Move && game.world.boarded_vehicle().is_some() {
                lines.push(
                    if game.world.rider() {
                        tr(
                            " 동승 중   이동키 걷기   . 대기   O/C 문",
                            " Passenger   Arrows walk   . wait   O/C door",
                        )
                    } else if game.world.passenger_only() {
                        tr(
                            " 동승 중   $B 하차   $L 조명",
                            " Passenger   $B exit   $L lights",
                        )
                    } else {
                        tr(
                            " W/S 가속·후진   A/D 회전   5 제동   . 관성 주행",
                            " W/S accelerate/reverse   A/D turn   5 brake   . coast",
                        )
                    }
                    .into(),
                );
                lines.push(
                    tr(
                        " $ 차량   I 소지품   P 저장   R 재시작   Q 종료",
                        " $ vehicle   I inventory   P save   R restart   Q quit",
                    )
                    .into(),
                );
            } else if game.scenario_world() {
                lines.push(
                    tr(
                        " 방향키 이동·공격   O/C 문   . 대기   m 지도",
                        " Arrows move/hit   O/C door   . wait   m map",
                    )
                    .into(),
                );
                lines.push(
                    tr(
                        " I 소지품   % 인물   P 저장   Q 종료",
                        " I inventory   % character   P save   Q quit",
                    )
                    .into(),
                );
            } else if game.world.ranged_enabled() {
                lines.extend(self.ranged_keys(game));
            } else if mapgen_area(game) {
                lines.push(
                    if game.in_sector() {
                        tr(
                            " WASD 이동·공격 O/C 문 / 공격 . 대기 M 지도 G 경로",
                            " WASD move/hit O/C door / reach . wait M map G path",
                        )
                    } else {
                        tr(
                            " WASD/방향키 이동·공격  O/C 문  / 사거리 공격  . 대기",
                            " WASD/arrows move or hit   O/C door   / reach   . wait",
                        )
                    }
                    .into(),
                );
                lines.push(
                    if game.world.combat_enabled() {
                        tr(
                            " I 소지품 F 치료 ? 전투 P 저장 R 재시작 Q 종료",
                            " I inventory F treat ? combat P save R restart Q quit",
                        )
                    } else if game.world.injuries().is_some() {
                        tr(
                            " I 소지품   F 치료   P 저장   R 재시작   Q 종료",
                            " I inventory   F treat   P save   R restart   Q quit",
                        )
                    } else {
                        tr(
                            " I 소지품   F 붕대   P 저장   R 재시작   Q 종료",
                            " I inventory   F heal   P save   R restart   Q quit",
                        )
                    }
                    .into(),
                );
            } else if game.survival {
                lines.push(
                    tr(
                        " WASD/방향키 O/C 문 / 공격 . 대기 M 지도 G 경로 I 소지품",
                        " WASD/arrows O/C door / reach . wait M map G path I bag",
                    )
                    .into(),
                );
                lines.push(
                    if game.world.combat_enabled() {
                        tr(
                            " ETZ 무기 VX 방어구 F 치료 ? 전투 P 저장 R 재시작 Q 종료",
                            " ETZ weapon VX armor F treat ? log P save R reset Q quit",
                        )
                    } else if game.world.injuries().is_some() {
                        tr(
                            " E/T/Z 무기 V/X 방어구 F 치료 P 저장 R 재시작 Q 종료",
                            " E/T/Z weapon V/X armor F treat P save R reset Q quit",
                        )
                    } else {
                        tr(
                            " E/T/Z 무기 V/X 방어구 F 붕대 P 저장 R 재시작 Q 종료",
                            " E/T/Z weapon V/X armor F heal P save R reset Q quit",
                        )
                    }
                    .into(),
                );
            } else {
                let keys = if game.valley.is_some() {
                    tr(
                        " WASD/방향키 이동   M 지역 지도   G 경로   I 소지품",
                        " WASD/arrows move   M overmap   G route   I inventory",
                    )
                } else {
                    tr(
                        " WASD/방향키 이동   숫자패드 8방향   I 소지품",
                        " WASD/arrows move   Numpad 8-way   I inventory",
                    )
                };
                lines.push(keys.into());
                lines.push(
                    tr(
                        " O/C 문 열기·닫기   . 대기   P 저장   R 재시작   Q 종료",
                        " O/C doors   . wait   P save   R restart   Q quit",
                    )
                    .into(),
                );
            }
        }
        lines.join("\n")
    }
}
