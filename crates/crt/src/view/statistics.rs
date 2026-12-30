//! The rows of the statistics list: the numbers of BN's event statistics, then
//! the kills by kind and the people. The rules are in `world::statistics`.
use std::{cmp::Reverse, collections::BTreeMap};

use crt_core::StatisticValue;

use super::{panels::ListPanel, panels::PanelRow, Language};
use crate::controls::{PanelMenu, Session};

pub(crate) const SCORE_TABS: [(&str, &str); 3] = [
    ("도전과제", "ACHIEVEMENTS"),
    ("통계", "SCORES"),
    ("죽인 목록", "KILLS"),
];

/// BN's score tabs share one cursor. The old standalone lists remain
/// available to saved games that opened them directly.
pub(crate) fn scoreboard(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let active = menu.tab.unwrap_or(0);
    let mut list = match active {
        0 => super::achievements::list(game, menu, language),
        1 => (super::memorial::PANEL.content)(game, menu, language),
        _ => kills(game, language),
    };
    list.id = "scoreboard";
    list.show_tabs(&SCORE_TABS, active, language);
    if active == 0 && list.rows.is_empty() {
        list.empty = Some(
            language
                .text(
                    "이 게임에는 유효한 도전과제가 없습니다.",
                    "This game has no valid achievements.",
                )
                .into(),
        );
    }
    list
}

/// Group alternate monster ids with the same name and glyph. Keep the
/// ordering independent of the display language so filters retain row ids.
fn kills(game: &Session, language: Language) -> ListPanel {
    let mut list = ListPanel::new("scoreboard", "");
    let world = &game.mission.world;
    let Some(stats) = world.statistics() else {
        return list;
    };
    let data = world.map().catalog();
    let mut kinds = BTreeMap::new();
    let mut total = 0_u64;
    for (id, n) in stats.kills() {
        let key = data
            .monster_definition(id)
            .map_or((id, "?"), |m| (m.name.as_str(), m.symbol.as_str()));
        let (count, ids) = kinds.entry(key).or_insert((0_u64, Vec::new()));
        *count = count.saturating_add(n);
        ids.push(id);
        total = total.saturating_add(n);
    }
    for (_, n) in stats.people() {
        total = total.saturating_add(n);
    }
    if total == 0 {
        list.empty = Some(
            language
                .text(
                    "아직 아무것도 죽이지 않았습니다!",
                    "You haven't killed any monsters yet!",
                )
                .to_owned(),
        );
        return list;
    }
    list.rows.push(row(
        1,
        language.text("처치 수", "KILL COUNT"),
        total.to_string(),
    ));
    if let Some(growth) = world.stat_growth().filter(|g| g.enabled) {
        let points = world.free_stat_points();
        let xp = growth.kill_xp;
        let label = language.text("경험치", "Experience");
        let value = if language.korean() {
            format!("{xp} (사용 가능 {points}점)")
        } else {
            format!("{xp} ({points} points available)")
        };
        list.rows.push(row(2, label, value));
    }
    let mut next = MONSTERS;
    for ((_, symbol), (count, ids)) in kinds {
        let name = language.monster_name_by_id(data, ids[0]);
        let mut entry = row(next, &format!("{symbol} {name}"), count.to_string());
        entry.terms.extend(ids.into_iter().map(str::to_owned));
        list.rows.push(entry);
        next += 1;
    }
    for (name, n) in stats.people() {
        list.rows.push(row(
            next,
            &format!("@ {}", language.resident_name(world, name)),
            n.to_string(),
        ));
        next += 1;
    }
    list
}

/// The statistics that BN's data names, in the order of the list. The rows
/// after the first one have these ids plus two.
pub(super) const ROWS: [(&str, &str, &str); 14] = [
    ("num_avatar_kills", "처치한 괴물", "Monsters killed"),
    ("num_moves", "이동한 칸", "Squares moved"),
    ("num_moves_walked", "걸은 칸", "Walked"),
    ("num_moves_mounted", "탈것으로 간 칸", "Ridden"),
    ("num_moves_ran", "달린 칸", "Ran"),
    ("num_moves_crouched", "웅크려 간 칸", "Crouched"),
    ("num_moves_crawled", "기어간 칸", "Crawled"),
    ("num_moves_swam", "헤엄친 칸", "Swam"),
    ("num_moves_swam_underwater", "잠수한 칸", "Swam underwater"),
    ("avatar_damage_taken", "받은 피해", "Damage taken"),
    ("avatar_damage_healed", "회복한 체력", "Damage healed"),
    ("avatar_num_headshots", "머리 명중", "Headshots"),
    ("min_move_z", "가장 낮은 층", "Lowest level"),
    ("max_move_z", "가장 높은 층", "Highest level"),
];
/// The id of the first monster row, or of the note that there is none.
const MONSTERS: u64 = 1000;

/// Leading units of zero are left out. The minutes always show.
fn duration(seconds: u64, language: Language) -> String {
    let [days, hours, minutes] = [seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60];
    let mut parts = Vec::new();
    if days > 0 {
        parts.push(format!("{days}{}", language.text("일", "d")));
    }
    if days > 0 || hours > 0 {
        parts.push(format!("{hours}{}", language.text("시간", "h")));
    }
    parts.push(format!("{minutes}{}", language.text("분", "m")));
    parts.join(" ")
}

fn row(id: u64, label: &str, value: String) -> PanelRow {
    let detail = format!("{label}: {value}");
    let mut row = PanelRow::new(id, [label.to_owned(), value]);
    row.detail = detail;
    row
}

fn note(id: u64, text: &str) -> PanelRow {
    let mut row = PanelRow::new(id, [text]);
    row.detail = text.to_owned();
    row.enabled = false;
    row
}

pub(crate) fn list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let data = world.map().catalog();
    let mut list = ListPanel::new("statistics", tr("기록", "Statistics"));
    let Some(stats) = world.statistics() else {
        return list;
    };
    let time = duration(world.seconds_survived(), language);
    list.rows
        .push(row(1, tr("생존 시간", "Time survived"), time));
    match data.statistics_catalog() {
        Ok(catalog) => {
            for (at, (id, ko, en)) in (2..).zip(ROWS) {
                // A mod can remove a statistic or give it an event that is
                // not counted.
                if let Some(StatisticValue::Number(n)) = catalog.value(id, stats, data) {
                    list.rows.push(row(at, tr(ko, en), n.to_string()));
                }
            }
        }
        Err(_) => list.rows.push(note(
            2,
            tr(
                "통계 자료를 읽지 못했습니다.",
                "The statistics data could not be read.",
            ),
        )),
    }
    let mut kills: Vec<_> = stats.kills().collect();
    kills.sort_by_key(|&(id, n)| (Reverse(n), id));
    let mut at = MONSTERS;
    if kills.is_empty() {
        list.rows.push(note(
            at,
            tr(
                "아직 아무것도 죽이지 않았습니다!",
                "You haven't killed any monsters yet!",
            ),
        ));
        at += 1;
    }
    for (id, n) in kills {
        let name = language.monster_name_by_id(data, id);
        let mut entry = row(at, name, n.to_string());
        entry.terms.push(id.to_owned());
        list.rows.push(entry);
        at += 1;
    }
    for (name, n) in stats.people() {
        let name = language.resident_name(world, name);
        let label = format!("{name} ({})", tr("사람", "person"));
        list.rows.push(row(at, &label, n.to_string()));
        at += 1;
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: the time of the first row. Why: leading zero units are left out
    /// and the minutes stay. How: the borders of a minute, an hour and a day.
    #[test]
    fn a_duration_drops_leading_zero_units() {
        for (seconds, en) in [
            (0, "0m"),
            (59, "0m"),
            (3600, "1h 0m"),
            (86_400, "1d 0h 0m"),
            (273_900, "3d 4h 5m"),
        ] {
            assert_eq!(duration(seconds, Language::En), en);
        }
        assert_eq!(duration(90_060, Language::Ko), "1일 1시간 1분");
    }
}
