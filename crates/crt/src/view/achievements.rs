//! The list of BN's achievements. It is read only: reading it costs no time
//! and is not recorded. The rules are in `world::statistics::goals`.

use crt_core::{
    gates, Achievement, AchievementState, AchievementView, Comparison, Named, StatisticValue,
};

use super::{look::sheet::SheetLine, panels::ListPanel, panels::PanelRow, Language};
use crate::controls::{
    panels::{Deed, PanelDef, Step},
    PanelMenu, Session,
};

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "achievements",
    key: None,
    label: ("도전과제", "Achievements"),
    // Also after the end, to read what happened.
    available: |game| game.mission.world.in_wave(gates::MISC_STATISTICS_GOALS),
    open: |_| Step::Free,
    content: list,
    choose,
};

fn choose(_: &mut Session, _: u64, _: &Deed) -> anyhow::Result<Step> {
    anyhow::bail!("no such action in the achievements")
}

fn badge(state: AchievementState, language: Language) -> &'static str {
    match state {
        AchievementState::Achieved { .. } => language.text("[달성]", "[DONE]"),
        AchievementState::Pending => language.text("[진행]", "[OPEN]"),
        AchievementState::Failed => language.text("[실패]", "[FAIL]"),
        AchievementState::Unachievable => language.text("[불가]", "[N/A]"),
    }
}

/// BN's `achievement_completion` order, then the shown name. A goal whose
/// prerequisite is missing stays hidden, as in BN.
fn shown(
    entries: &[AchievementView],
    language: Language,
) -> Vec<(usize, &AchievementView, String)> {
    let rank = |state| match state {
        AchievementState::Pending => 0,
        AchievementState::Achieved { .. } => 1,
        AchievementState::Failed => 2,
        AchievementState::Unachievable => 3,
    };
    let mut rows: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| !entry.hidden)
        .map(|(at, entry)| {
            let name = language.data_text("achievement", &entry.name);
            (at, entry, name)
        })
        .collect();
    rows.sort_by(|a, b| (rank(a.1.state), &a.2).cmp(&(rank(b.1.state), &b.2)));
    rows
}

const YELLOW: u8 = 11;
const LIGHT_GREEN: u8 = 10;
const GREEN: u8 = 2;
const GRAY: u8 = 7;

/// BN `to_string( time_duration )`: the largest unit and the next one.
fn span(seconds: u64, language: Language) -> String {
    const UNITS: [(u64, &str, &str); 5] = [
        (604_800, "주", "week"),
        (86_400, "일", "day"),
        (3_600, "시간", "hour"),
        (60, "분", "minute"),
        (1, "초", "second"),
    ];
    let clipped = |seconds: u64| {
        let unit = UNITS.iter().find(|unit| seconds >= unit.0);
        let &(size, ko, en) = unit.unwrap_or(&UNITS[4]);
        let n = seconds / size;
        let text = if language.korean() {
            format!("{n}{ko}")
        } else {
            format!("{n} {en}{}", if n == 1 { "" } else { "s" })
        };
        (text, seconds % size)
    };
    let (first, rest) = clipped(seconds);
    if rest == 0 {
        return first;
    }
    let (second, _) = clipped(rest);
    format!("{first}{}{second}", language.text(" ", " and "))
}

/// The lines under the name of an achievement (BN `achievement_state::ui_text`).
fn goals(
    game: &Session,
    goal: &Achievement,
    entry: &AchievementView,
    language: Language,
) -> Vec<SheetLine> {
    let world = &game.mission.world;
    let data = world.map().catalog();
    let stats = world.statistics();
    let ko = language.korean();
    let failed = entry.state == AchievementState::Failed;
    let done = matches!(entry.state, AchievementState::Achieved { .. });
    let mut lines = Vec::new();
    let mut add = |text: String, fg| lines.push(SheetLine::new(text, fg));
    let color = |reached: bool, lost: bool| match (reached, lost || failed) {
        (_, true) => GRAY,
        (true, _) => LIGHT_GREEN,
        _ => YELLOW,
    };
    if let Some(text) = &goal.description {
        let text = language.data_text("achievement", text);
        add(text, color(done, false));
    }
    if let AchievementState::Achieved { at_seconds } = entry.state {
        add(when(at_seconds, language), LIGHT_GREEN);
    } else {
        if let Some(limit) = &goal.time_constraint {
            let now = world.seconds_survived();
            let period = span(limit.target_seconds, language);
            let left = span(limit.target_seconds.saturating_sub(now), language);
            let early = now < limit.target_seconds;
            let within = limit.op == Comparison::Le;
            let text = match (within, early, ko) {
                (true, true, true) => format!("게임 시작 후 {period} 이내 ({left} 남음)"),
                (true, true, _) => format!("Within {period} of start of game ({left} remaining)"),
                (true, _, true) => format!("게임 시작 후 {period} 이내 (지남)"),
                (true, _, _) => format!("Within {period} of start of game (passed)"),
                (_, true, true) => format!("게임 시작 후 {period} 이상 ({left} 남음)"),
                (_, true, _) => format!("At least {period} from start of game ({left} remaining)"),
                (_, _, true) => format!("게임 시작 후 {period} 이상 (지남)"),
                (_, _, _) => format!("At least {period} from start of game (passed)"),
            };
            add(text, color(within == early, within && !early));
        }
        for want in &goal.skill_requirements {
            let now = game.mission.training().map_or(0, |t| t.level(&want.skill));
            let name = language.skill(&want.skill);
            let level = want.level;
            let text = match (want.op == Comparison::Le, ko) {
                (true, true) => format!("{name} 기술 {level}레벨 이하 유지 ({now}/{level})"),
                (true, _) => {
                    format!("Stay at or below skill level of {level} in {name} ({now}/{level})")
                }
                (_, true) => format!("{name} 기술 {level}레벨 달성 ({now}/{level})"),
                (_, _) => format!("Attain skill level of {level} in {name} ({now}/{level})"),
            };
            let met = want.op.matches(now.into(), level);
            add(text, color(met, !met && want.op == Comparison::Le));
        }
        for want in &goal.kill_requirements {
            let counts = |id: &str| match &want.species {
                None => true,
                Some(kind) => data
                    .monster_definition(id)
                    .is_some_and(|m| m.species.contains(kind)),
            };
            let now: u64 = stats
                .into_iter()
                .flat_map(|s| s.kills())
                .filter(|(id, _)| counts(id))
                .map(|(_, n)| n)
                .sum();
            let count = want.count;
            let kind = match want.species.as_deref() {
                None => language.text("괴물", "monster"),
                Some(id) => language.named(data, Named::Species, id),
            };
            let many = if ko || count == 1 {
                kind.to_owned()
            } else {
                format!("{kind}s")
            };
            let progress = if failed {
                String::new()
            } else {
                format!(" ({now}/{count})")
            };
            let text = match (want.op, ko) {
                (Comparison::Ge, true) => format!("{many} {count}마리 이상 처치{progress}"),
                (Comparison::Ge, _) => format!("Kill at least {count} {many}{progress}"),
                (Comparison::Le, true) if count == 0 => {
                    format!("{many}을(를) 한 마리도 죽이지 않기")
                }
                (Comparison::Le, _) if count == 0 => format!("Don't kill even a single {kind}"),
                (Comparison::Le, true) => {
                    format!("{many}을(를) {count}마리 넘게 죽이지 않기{progress}")
                }
                (Comparison::Le, _) => format!("Kill no more than {count} {many}{progress}"),
                (_, true) => format!("{many} 처치"),
                (_, _) => format!("Kill any number of {many}"),
            };
            let met = want
                .op
                .matches(i64::try_from(now).unwrap_or(i64::MAX), count);
            add(text, color(met, !met && want.op == Comparison::Le));
        }
    }
    let names = data.scores_catalog().ok();
    let numbers = data.statistics_catalog().ok();
    for want in &goal.requirements {
        let id = want.event_statistic.as_str();
        let now = match (numbers, stats) {
            (Some(numbers), Some(stats)) => match numbers.value(id, stats, data) {
                Some(StatisticValue::Number(n)) => n,
                Some(StatisticValue::Flag(flag)) => i64::from(flag),
                _ => 0,
            },
            _ => 0,
        };
        let target = want.target.filter(|_| want.op != Comparison::Anything);
        let one = target.map_or(true, |n| n == 1);
        let words = [true, one].map(|one| names.and_then(|n| n.statistic_name(id, one)));
        let count = target.map(i64::unsigned_abs);
        let name = statistic_name(language, id, words.map(|name| name.unwrap_or(id)), count);
        let text = match (target, ko) {
            (Some(n), _) => format!("{now}/{n} {name}"),
            (None, true) => format!("계기: {name}"),
            (None, _) => format!("Triggered by {name}"),
        };
        let met = target.map_or(true, |n| want.op.matches(now, n));
        add(text, if met { GREEN } else { YELLOW });
    }
    lines
}

/// The words of a goal for a counted number. `one` is the English text for a
/// single one, under which every translation stands, and `name` the English
/// text for this count.
pub(super) fn statistic_name(
    language: Language,
    id: &str,
    [one, name]: [&str; 2],
    count: Option<u64>,
) -> String {
    let own = super::statistics::ROWS.iter().find(|row| row.0 == id);
    let table = language.creation_fallback("statistic", one, false);
    let korean = own.map_or((table != one).then_some(table), |row| Some(row.1));
    match language.translate_inline_owned(one, None, count, korean) {
        found if found == one => name.to_owned(),
        found => found,
    }
}

fn when(seconds: u64, language: Language) -> String {
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60);
    if language.korean() {
        format!("{days}일 {hours}시간 {minutes}분에 달성")
    } else {
        format!("Completed at {days}d {hours}h {minutes}m")
    }
}

pub(crate) fn list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let entries = game.mission.world.achievements().unwrap_or_default();
    let done = entries
        .iter()
        .filter(|e| matches!(e.state, AchievementState::Achieved { .. }))
        .count();
    let title = language.text("도전과제", "Achievements");
    let mut list = ListPanel::new("achievements", format!("{title} {done}/{}", entries.len()));
    let catalog = game.mission.world.map().catalog().achievements_catalog();
    list.rows = shown(&entries, language)
        .into_iter()
        .map(|(at, entry, name)| {
            let cells = [badge(entry.state, language).to_owned(), name.clone()];
            let mut row = PanelRow::new(at as u64 + 1, cells);
            let fg = match entry.state {
                AchievementState::Pending => YELLOW,
                AchievementState::Achieved { .. } => LIGHT_GREEN,
                _ => GRAY,
            };
            row.lines.push(SheetLine::new(name, fg));
            if let Some(goal) = catalog.as_ref().ok().and_then(|c| c.get(&entry.id)) {
                row.lines.extend(goals(game, goal, entry, language));
            }
            row.detail = row
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join(" - ");
            row
        })
        .collect();
    list
}
