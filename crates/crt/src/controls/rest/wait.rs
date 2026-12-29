//! BN's scenario wait menu. Rows identify both the question and its hotkey,
//! so a saved alarm choice can never turn into a wait of the same number.

use anyhow::{ensure, Context, Result};
use crt_core::{ClockReading, MOVES_PER_TURN};

use super::{Session, BREATH, WEATHER};
use crate::{
    controls::{
        alarm,
        panels::{After, Deed, PanelDef, PanelMenu, Said, Step},
    },
    messages::Message,
    view::{
        format_duration,
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

const WAIT_TIMES: u64 = 1;
const ALARM_TIMES: u64 = 2;
const CLOCK: u64 = 3;
const MINUTE: u32 = 60 * MOVES_PER_TURN;
const HOUR: u32 = 60 * MINUTE;
const DAY: u32 = 24 * HOUR;
const FIELD: &str = "wait_duration";
const LIMIT: usize = 64;

pub(in crate::controls) const WAIT: PanelDef = PanelDef {
    id: "wait",
    key: None,
    label: ("기다리기", "Wait"),
    available: |game| {
        let world = &game.mission.world;
        game.mission.scenario_world()
            && !game.mission.phase.finished()
            && game.mission.calendar().is_some()
            && (world.passenger_only()
                || !world
                    .boarded_vehicle()
                    .is_some_and(|v| v.speed != 0 || world.vehicle_cruise(v.id).unwrap_or(0) != 0))
    },
    open: |_| Step::Free,
    content,
    choose,
};

enum Choice {
    Page(u64),
    Wait(char, u32),
    Custom,
    Alarm(u32),
    CancelAlarm,
}

struct Entry {
    row: PanelRow,
    choice: Choice,
}

/// BN uses today's sunrise/sunset plus a fixed offset. If the target was
/// already reached, it adds a day, including at exactly noon or midnight.
fn diurnal(now: ClockReading, partial: u32, minutes: u16) -> u32 {
    let past = u32::from(now.hour) * HOUR
        + u32::from(now.minute) * MINUTE
        + u32::from(now.second) * MOVES_PER_TURN
        + partial;
    let target = u32::from(minutes) * MINUTE;
    if target > past {
        target - past
    } else {
        DAY - past + target
    }
}

fn entries(game: &Session, page: u64, lang: Language) -> Vec<Entry> {
    let world = &game.mission.world;
    let clock = alarm::offered(world);
    let mut rows = Vec::new();
    let mut add = |key: char, label: &str, choice| {
        let id = (page << 8) | u64::from(key);
        rows.push(Entry {
            row: PanelRow::new(id, [key.to_string(), label.to_owned()]),
            choice,
        });
    };
    match page {
        CLOCK if clock => {
            let set = world.alarm_at().is_some();
            add(
                'w',
                if set {
                    lang.text(
                        "알람을 유지하고 기다리기",
                        "Keep the alarm and wait a while",
                    )
                } else {
                    lang.text("잠시 기다리기", "Wait a while")
                },
                Choice::Page(WAIT_TIMES),
            );
            add(
                'a',
                if set {
                    lang.text("알람 변경", "Change your alarm")
                } else {
                    lang.text("알람 설정", "Set an alarm for later")
                },
                Choice::Page(ALARM_TIMES),
            );
            return rows;
        }
        ALARM_TIMES if clock => {
            add(
                '0',
                lang.text("30분", "30 minutes"),
                Choice::Alarm(30 * MINUTE),
            );
            for hours in 1..=9 {
                let key = char::from_digit(hours, 10).expect("single-digit hour");
                let label = if lang.korean() {
                    format!("{hours}시간")
                } else if hours == 1 {
                    "1 hour".into()
                } else {
                    format!("{hours} hours")
                };
                add(key, &label, Choice::Alarm(hours * HOUR));
            }
        }
        WAIT_TIMES => {
            if let Some(moves) = game.wait_moves(BREATH) {
                add(
                    'w',
                    lang.text(
                        "숨이 돌아올 때까지 기다리기",
                        "Wait until you catch your breath",
                    ),
                    Choice::Wait(BREATH, moves),
                );
            }
            for (key, minutes, ko, en) in [
                ('1', 5, "5분", "5 minutes"),
                ('2', 30, "30분", "30 minutes"),
                ('3', 60, "1시간", "1 hour"),
                ('4', 120, "2시간", "2 hours"),
                ('5', 180, "3시간", "3 hours"),
                ('6', 360, "6시간", "6 hours"),
            ] {
                add(key, lang.text(ko, en), Choice::Wait(key, minutes * MINUTE));
            }
            add('c', lang.text("직접 입력", "Custom input"), Choice::Custom);
        }
        _ => return rows,
    }
    let setting = page == ALARM_TIMES;
    if setting || world.elevation() >= 0 || world.has_watch() {
        let now = game.mission.clock().expect("scenario clock");
        let partial = (world.elapsed_moves() % u64::from(MOVES_PER_TURN)) as u32;
        for (key, target, wait, alarm) in [
            (
                'd',
                now.sunrise_minutes + 15,
                lang.text("날이 밝을 때까지 기다리기", "Wait till daylight"),
                lang.text("새벽에 알람 설정", "Set alarm for dawn"),
            ),
            (
                'n',
                12 * 60,
                lang.text("정오까지 기다리기", "Wait till noon"),
                lang.text("정오에 알람 설정", "Set alarm for noon"),
            ),
            (
                'k',
                now.sunset_minutes + 60,
                lang.text("밤까지 기다리기", "Wait till night"),
                lang.text("해질녘에 알람 설정", "Set alarm for dusk"),
            ),
            (
                'm',
                0,
                lang.text("자정까지 기다리기", "Wait till midnight"),
                lang.text("자정에 알람 설정", "Set alarm for midnight"),
            ),
        ] {
            let moves = diurnal(now, partial, target);
            let duration = format_duration(lang, u64::from(moves.div_ceil(MOVES_PER_TURN)));
            let (name, choice) = if setting {
                (alarm, Choice::Alarm(moves))
            } else {
                (wait, Choice::Wait(key, moves))
            };
            add(key, &format!("{name} ({duration})"), choice);
        }
        if setting {
            if world.alarm_at().is_some() {
                add(
                    'x',
                    lang.text("현재 알람 취소", "Cancel the currently set alarm."),
                    Choice::CancelAlarm,
                );
            }
        } else if let Some(moves) = game.wait_moves(WEATHER) {
            add(
                'W',
                lang.text("날씨가 바뀔 때까지 기다리기", "Wait till weather changes"),
                Choice::Wait(WEATHER, moves),
            );
        }
    }
    rows
}

fn content(game: &Session, menu: &PanelMenu, lang: Language) -> ListPanel {
    let world = &game.mission.world;
    let page = menu.pages.last().map_or_else(
        || {
            if alarm::offered(world) {
                CLOCK
            } else {
                WAIT_TIMES
            }
        },
        |p| p.key,
    );
    let question = match page {
        CLOCK if world.alarm_at().is_some() => lang.text(
            "알람이 이미 설정되어 있습니다. 어떻게 하시겠습니까?",
            "You already have an alarm set. What do you want to do?",
        ),
        CLOCK => lang.text(
            "알람 시계가 있습니다. 어떻게 하시겠습니까?",
            "You have an alarm clock. What do you want to do?",
        ),
        ALARM_TIMES => lang.text("언제 알람을 울릴까요?", "Set alarm for when?"),
        _ => lang.text("얼마나 기다리시겠습니까?", "Wait for how long?"),
    };
    let title = if page != CLOCK && (page == ALARM_TIMES || world.has_watch()) {
        let now = game.mission.clock().expect("scenario clock");
        let time = format!("{:02}:{:02}:{:02}", now.hour, now.minute, now.second);
        if lang.korean() {
            format!("현재 시각은 {time}입니다. {question}")
        } else {
            format!("It's {time} now. {question}")
        }
    } else {
        question.into()
    };
    let mut list = ListPanel::new(WAIT.id, title);
    list.rows = entries(game, page, lang)
        .into_iter()
        .map(|e| e.row)
        .collect();
    list.action('.', lang.text("선택", "Select"));
    list
}

/// An unsigned count with one optional unit, defaulting to minutes. BN
/// activities count signed 32-bit moves. Never wrap an oversized request.
fn custom_moves(input: &str) -> Option<u32> {
    let value = input.trim();
    let digits = value.bytes().take_while(u8::is_ascii_digit).count();
    let count = value[..digits].parse::<u32>().ok()?;
    let unit = match value[digits..].trim_start() {
        "s" | "S" => MOVES_PER_TURN,
        "" | "m" | "M" => MINUTE,
        "h" | "H" => HOUR,
        "d" | "D" => DAY,
        _ => return None,
    };
    count.checked_mul(unit).filter(|&n| n <= i32::MAX as u32)
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    // Replays have no open menu. Rebuild the named page and validate its
    // conditions even if the clock, sunlight or stamina changed since then.
    let entry = entries(game, row >> 8, Language::En)
        .into_iter()
        .find(|entry| entry.row.id == row)
        .context("wait choice unavailable")?;
    let (key, moves) = match (entry.choice, deed) {
        (Choice::Page(page), Deed::Act('.')) => return Ok(Step::Page(page)),
        (Choice::Custom, Deed::Act('.')) => {
            return Ok(Step::Text {
                field: FIELD,
                label: (
                    "얼마나 기다릴까요? (예: 10s, 15m, 1h)",
                    "How long? (e.g. 10s, 15m, 1h)",
                ),
                text: String::new(),
                limit: LIMIT,
            });
        }
        (Choice::Custom, Deed::Text { field, text }) if field == FIELD && text.len() <= LIMIT => {
            if text.is_empty() {
                return Ok(Step::Close);
            }
            let moves = custom_moves(text).ok_or_else(|| {
                Said(Message::new(
                    Tone::Warn,
                    "시간이 올바르지 않습니다. 단위는 s, m, h, d 중 하나를 사용하세요.",
                    "Invalid duration. Use s, m, h, or d suffixes.",
                ))
            })?;
            if moves == 0 {
                return Ok(Step::Close);
            }
            ('c', moves)
        }
        (Choice::Alarm(moves), Deed::Act('.')) => {
            game.mission.world.clear_alarm();
            game.mission.world.set_alarm_in(u64::from(moves))?;
            game.tell(Message::new(
                Tone::Good,
                "알람을 맞췄습니다.",
                "You set your alarm.",
            ));
            return Ok(Step::Then(After::Map));
        }
        (Choice::CancelAlarm, Deed::Act('.')) => {
            game.mission.world.clear_alarm();
            game.tell(Message::new(
                Tone::Plain,
                "알람을 껐습니다.",
                "You cancel your alarm.",
            ));
            return Ok(Step::Then(After::Map));
        }
        (Choice::Wait(key, moves), Deed::Act('.')) => (key, moves),
        _ => anyhow::bail!("invalid wait action"),
    };
    ensure!(moves > 0, "empty wait");
    if game.mission.world.in_wave(crt_core::gates::WAIT_ASKS) {
        game.wait_asking(key, moves, Default::default())?;
    } else if let Some(report) = game.advance_rest(key, moves)? {
        game.tell(report);
    }
    Ok(Step::Then(After::Map))
}

#[cfg(test)]
mod tests;
