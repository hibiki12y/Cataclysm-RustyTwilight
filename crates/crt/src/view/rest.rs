//! Campaign clock and paused wait menu. Derive every projected arrival
//! from the same duration the controller will apply to the survivor.

use crt_core::{Calendar, ClockReading, Season, MOVES_PER_TURN};
use unicode_width::UnicodeWidthStr;

use super::{fit_name, Language, View, AMBER, DIM, MINT, PALE, RUST, WATER};
use crate::controls::Session;

pub(super) fn wall_time(now: ClockReading) -> String {
    format!("{:02}:{:02}:{:02}", now.hour, now.minute, now.second)
}

fn sun_time(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn duration(moves: u32) -> String {
    let seconds = moves / MOVES_PER_TURN;
    let fraction = moves % MOVES_PER_TURN;
    let mut text = format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    if fraction != 0 {
        text.push_str(&format!(".{fraction:02}"));
    }
    text
}

impl Language {
    /// Every choice of the wait menu with its key. `Session::wait_moves`
    /// knows which of them it offers now.
    pub(super) fn waits(self) -> [(char, &'static str); 10] {
        let tr = |ko, en| self.text(ko, en);
        [
            ('1', tr("1분", "1 minute")),
            ('2', tr("5분", "5 minutes")),
            ('3', tr("1시간", "1 hour")),
            ('4', tr("다음 일출", "Next sunrise")),
            ('5', tr("다음 일몰", "Next sunset")),
            ('6', tr("다음 자정", "Midnight")),
            ('7', tr("24시간", "24 hours")),
            ('8', tr("8시간", "8 hours")),
            ('9', tr("숨 고르기", "Catch breath")),
            ('#', tr("날씨 변화", "Weather change")),
        ]
    }

    pub(super) fn season_name(self, season: Season) -> &'static str {
        match season {
            Season::Spring => self.text("봄", "Spring"),
            Season::Summer => self.text("여름", "Summer"),
            Season::Autumn => self.text("가을", "Autumn"),
            Season::Winter => self.text("겨울", "Winter"),
        }
    }

    /// Date with campaign year (e.g. `4년차 봄 1일` / `Year 4 Spring 1`).
    pub(crate) fn year_date(self, now: ClockReading) -> String {
        let date = self.calendar_date(now);
        if self.korean() {
            format!("{}년차 {date}", now.year)
        } else {
            format!("Year {} {date}", now.year)
        }
    }

    pub(super) fn calendar_date(self, now: ClockReading) -> String {
        let season = self.season_name(now.season);
        format!("{season} {}{}", now.day, self.text("일", ""))
    }

    /// BN `to_string( time_point )`, which names no season if it never changes.
    pub(crate) fn full_date(self, calendar: Calendar, moves: u64) -> String {
        let now = calendar.at(moves);
        let (year, time) = (now.year, wall_time(now));
        let season = self.season_name(now.season);
        match (calendar.eternal_day(moves), self.korean()) {
            (Some(day), true) => format!("{year}년차, {day}일 {time}"),
            (Some(day), false) => format!("Year {year}, day {day} {time}"),
            (None, true) => format!("{year}년차, {season}, {}일 {time}", now.day),
            (None, false) => format!("Year {year}, {season}, day {} {time}", now.day),
        }
    }

    /// Date with approximate time of day for views when the survivor lacks a watch.
    pub(crate) fn full_date_approx(self, calendar: Calendar, moves: u64) -> String {
        let now = calendar.at(moves);
        let year = now.year;
        let time = crt_core::World::approx_time_label(now, self.korean());
        let season = self.season_name(now.season);
        match (calendar.eternal_day(moves), self.korean()) {
            (Some(day), true) => format!("{year}년차, {day}일 {time}"),
            (Some(day), false) => format!("Year {year}, day {day} {time}"),
            (None, true) => format!("{year}년차, {season}, {}일 {time}", now.day),
            (None, false) => format!("Year {year}, {season}, day {} {time}", now.day),
        }
    }

    pub(super) fn daylight(self, now: ClockReading) -> &'static str {
        // At the exact boundaries BN also reports day or night.
        if now.is_dawn {
            self.text("새벽", "Dawn")
        } else if now.is_dusk {
            self.text("황혼", "Dusk")
        } else if now.is_day {
            self.text("낮", "Day")
        } else {
            self.text("밤", "Night")
        }
    }

    fn moon(self, phase: u8) -> &'static str {
        match phase {
            0 => self.text("합삭", "New moon"),
            1 => self.text("초승달", "Waxing crescent"),
            2 => self.text("상현달", "First quarter"),
            3 => self.text("차오르는 달", "Waxing gibbous"),
            4 => self.text("보름달", "Full moon"),
            5 => self.text("기우는 달", "Waning gibbous"),
            6 => self.text("하현달", "Last quarter"),
            7 => self.text("그믐달", "Waning crescent"),
            _ => unreachable!("calendar has eight moon phases"),
        }
    }
}

impl View {
    /// Keep the date, time and wait binding together on the narrowest
    /// display. The wait panel also lists the seed when the header is full.
    pub(super) fn clock_title(
        &self,
        now: ClockReading,
        exact: bool,
        can_wait: bool,
        seed: &str,
        cols: u16,
    ) -> String {
        let hint = if can_wait {
            self.language.text(" ~ 시간", " ~ Wait")
        } else {
            ""
        };
        let time = if exact {
            wall_time(now)
        } else {
            crt_core::World::approx_time_label(now, self.language.korean()).to_owned()
        };
        let text = format!("{} {time}{hint}", self.language.year_date(now));
        let available = usize::from(cols).saturating_sub(" CATACLYSM  RUSTY TWILIGHT    ".len());
        let full = format!("{text}   {seed}");
        if full.width() <= available {
            full
        } else if text.width() <= available {
            text
        } else {
            format!("{} {time}{hint}", self.language.calendar_date(now))
        }
    }

    pub(super) fn rest_panel(&self, session: &Session, cols: u16) -> Vec<String> {
        if session.alarm_menu {
            return self.alarm_panel(session, cols);
        }
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        let alarm = crate::controls::alarm::offered(&game.world);
        let calendar = game.calendar().expect("campaign clock");
        let elapsed = game.world.elapsed_moves();
        let now = calendar.at(elapsed);
        let seed = game.seed().expect("campaign seed");
        let width = usize::from(cols.saturating_sub(4));
        let line = |text: &str| format!("  {}", fit_name(text, width));
        let rule = self.paint(DIM, line(&"─".repeat(width.min(64))));
        let year = if self.language.korean() {
            format!("{}년차", now.year)
        } else {
            format!("Year {}", now.year)
        };
        let time_text = if game.world.shows_exact_time() {
            wall_time(now)
        } else {
            crt_core::World::approx_time_label(now, self.language.korean()).to_owned()
        };
        let mut rows = vec![
            self.paint(
                RUST,
                line(&format!(
                    "{}   {}   {} {seed}",
                    tr("시간과 대기", "TIME & WAIT"),
                    tr("일시 정지", "PAUSED"),
                    tr("시드", "Seed")
                )),
            ),
            self.paint(
                AMBER,
                line(&format!(
                    "{year}   {}   {time_text}   {}",
                    self.language.calendar_date(now),
                    self.language.daylight(now)
                )),
            ),
            if game.world.shows_exact_time() {
                line(&format!(
                    "{} {}   {} {}   {}",
                    tr("일출", "Sunrise"),
                    sun_time(now.sunrise_minutes),
                    tr("일몰", "Sunset"),
                    sun_time(now.sunset_minutes),
                    self.language.moon(now.moon_phase)
                ))
            } else {
                line(self.language.moon(now.moon_phase))
            },
            if session.sleeping && game.world.sleep_rules() {
                self.paint(WATER, line(&self.bed_line(&game.world)))
            } else {
                self.paint(
                    WATER,
                    line(&format!(
                        "{} {:.2}    {} {:.2}",
                        tr("주변 광량", "Ambient light"),
                        now.light,
                        tr("태양광", "Sunlight"),
                        now.solar_light
                    )),
                )
            },
            game.world.needs().map_or_else(
                || rule.clone(),
                |n| {
                    let mut summary = self.needs_summary(n);
                    let bonus = game.world.bedding_bonus();
                    if session.sleeping && bonus > 0 {
                        summary = format!(
                            "{} +{bonus}%  {summary}",
                            tr("수면 부채 회복", "Sleep debt relief")
                        );
                    }
                    if n.ill() {
                        summary.push_str(tr("   질병", "   Sick"));
                    }
                    self.paint(MINT, line(&summary))
                },
            ),
        ];
        // Ten waits and both ways out have to fit the 21 rows of the
        // smallest screen, so that menu has no column heads and shares one
        // row between the switch to sleep and the warning.
        let ten = session.open_waits();
        if !ten {
            rows.push(self.paint(
                PALE,
                line(if session.sleeping {
                    tr(
                        "    수면 선택      최대 시간      기상 시각",
                        "    Sleep for      Up to          Wake by",
                    )
                } else {
                    tr(
                        "    대기 선택      소요 시간      종료 시각",
                        "    Wait for       Duration       Until",
                    )
                }),
            ));
        }
        for (key, label) in self.language.waits() {
            let Some(moves) = session.wait_moves(key) else {
                continue;
            };
            let gap = " ".repeat(15 - label.width());
            if matches!(key, '9' | '#') {
                let time = match key {
                    '9' => format!("{} {}", tr("최대", "Up to"), duration(moves)),
                    _ => tr("시각 미정", "No set time").into(),
                };
                let enemies = tr("적이 오면 중단", "stops for enemies");
                rows.push(format!(
                    "  {}   {label}{gap}{time}, {enemies}",
                    self.paint(MINT, key)
                ));
                continue;
            }
            let end = calendar.at(elapsed.saturating_add(u64::from(moves)));
            let days = end.days - now.days;
            let extra = if days == 0 {
                String::new()
            } else {
                format!(" +{days}{}", tr("일", "d"))
            };
            let exact = game.world.shows_exact_time();
            let span = if !exact && matches!(key, '4'..='6') {
                let approx = tr("시각 미정", "Approx.");
                format!(
                    "{approx}{}",
                    " ".repeat(15usize.saturating_sub(approx.width()))
                )
            } else {
                format!("{:<15}", duration(moves))
            };
            let end_text = if exact {
                wall_time(end)
            } else {
                crt_core::World::approx_time_label(end, self.language.korean()).to_owned()
            };
            rows.push(format!(
                "  {}   {label}{gap}{span}{end_text}{}",
                self.paint(MINT, key),
                self.paint(AMBER, extra)
            ));
        }
        rows.push(if game.world.senses_enabled() {
            self.paint(WATER, line(&self.senses_summary(session)))
        } else {
            rule
        });
        let exits = line(tr(
            "~ / Esc 취소   P 저장   R 재시작   Q 종료",
            "~ / Esc back   P save   R restart   Q quit",
        ));
        if ten {
            let sleep = tr("Z 수면으로 전환   ", "Z switch to sleep   ");
            let sleep = game.world.needs().map_or("", |_| sleep);
            let warning = tr("전투, 피격, 폭발 시 중단", "Attacks and blasts end a wait");
            let warning = if alarm {
                tr("A 알람   전투·폭발 시 중단", "A alarm   Attacks end a wait")
            } else {
                warning
            };
            rows.push(self.paint(AMBER, line(&format!("{sleep}{warning}"))));
            rows.push(exits);
            return rows;
        }
        if game.world.needs().is_some() {
            let mut hint = if session.sleeping {
                tr(
                    "Z 대기로 전환   1~8 수면 시작",
                    "Z switch to wait   1–8 sleep",
                )
            } else {
                tr(
                    "Z 수면으로 전환   1~8 대기 시작",
                    "Z switch to sleep   1–8 wait",
                )
            }
            .to_owned();
            if alarm {
                hint.push_str(tr("   A 알람", "   A alarm"));
            }
            rows.push(self.paint(AMBER, line(&hint)));
        }
        rows.extend([
            line(
                if session.sleeping && game.world.sleep_rules() && game.world.carries_light() {
                    tr(
                        "등불을 켜 두면 잠에서 깰 수 있습니다.",
                        "The lamp can wake you.",
                    )
                } else if session.sleeping && game.world.sleep_rules() {
                    tr(
                        "소리, 빛, 추위와 고통에도 깹니다.",
                        "Noise, light, cold and pain wake you.",
                    )
                } else if session.sleeping {
                    tr(
                        "피로가 풀리거나 다치면 일찍 깹니다.",
                        "You wake early when rested or hurt.",
                    )
                } else {
                    tr(
                        "전투, 피격, 폭발 시 대기가 중단됩니다.",
                        "Combat, a hit or a blast interrupts waiting.",
                    )
                },
            ),
            exits,
        ]);
        rows
    }
}
