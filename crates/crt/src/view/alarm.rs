//! The hours of the alarm clock in the wait and sleep menu.

use crt_core::{World, MOVES_PER_TURN};

use super::{fit_name, Language, View, AMBER, MINT, RUST, WATER};
use crate::controls::{
    alarm::{choices, duration, offered, CANCEL, KEY},
    Session,
};

impl Language {
    /// The row of the action bar and of the wait menu that opens the hours.
    pub(super) fn alarm_entry(self, world: &World) -> Option<(char, &'static str)> {
        offered(world).then(|| (KEY, self.text("알람", "Alarm")))
    }

    pub(super) fn alarm_actions(self, game: &Session) -> Vec<(char, &'static str)> {
        const LABELS: [(&str, &str); 10] = [
            ("30분", "30 min"),
            ("1시간", "1 h"),
            ("2시간", "2 h"),
            ("3시간", "3 h"),
            ("4시간", "4 h"),
            ("5시간", "5 h"),
            ("6시간", "6 h"),
            ("7시간", "7 h"),
            ("8시간", "8 h"),
            ("9시간", "9 h"),
        ];
        let tr = |ko, en| self.text(ko, en);
        let mut actions: Vec<_> = choices(game.sleeping)
            .map(|choice| {
                let (ko, en) = LABELS[usize::from(choice)];
                (char::from(b'0' + choice), tr(ko, en))
            })
            .collect();
        if !game.sleeping && game.mission.world.alarm_at().is_some() {
            actions.push((CANCEL, tr("알람 끄기", "Cancel alarm")));
        }
        actions.push((KEY, tr("뒤로", "Back")));
        actions
    }
}

impl View {
    pub(super) fn alarm_panel(&self, session: &Session, cols: u16) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        let world = &game.world;
        let calendar = game.calendar().expect("campaign clock");
        let now = world.elapsed_moves();
        let width = usize::from(cols.saturating_sub(4));
        let line = |text: &str| format!("  {}", fit_name(text, width));
        let title = if session.sleeping {
            tr("알람 맞추고 자기", "SLEEP WITH AN ALARM")
        } else {
            tr("나중에 울릴 알람", "ALARM FOR LATER")
        };
        let mut rows = vec![self.paint(RUST, line(title))];
        let deaf = world.is_deaf() && !world.has_internal_alarm_clock();
        if deaf {
            rows.push(self.paint(
                AMBER,
                line(tr(
                    "귀가 들리지 않아 알람을 못 듣습니다.",
                    "You are deaf and will not hear it.",
                )),
            ));
        }
        rows.push(self.paint(WATER, line(&self.alarm_status(world))));
        for choice in choices(session.sleeping) {
            let end = calendar.at(now + u64::from(duration(choice)));
            let until = if world.shows_exact_time() {
                format!("{:02}:{:02}", end.hour, end.minute)
            } else {
                World::approx_time_label(end, self.language.korean()).to_owned()
            };
            let label = match choice {
                0 => tr("30분 뒤", "in 30 minutes").to_owned(),
                _ if self.language.korean() => format!("{choice}시간 뒤"),
                1 => "in 1 hour".to_owned(),
                _ => format!("in {choice} hours"),
            };
            rows.push(format!(
                "  {}   {label}   {until}",
                self.paint(MINT, choice.to_string())
            ));
        }
        if !session.sleeping && world.alarm_at().is_some() {
            rows.push(format!(
                "  {}   {}",
                self.paint(MINT, CANCEL),
                tr("알람 끄기", "Cancel the alarm")
            ));
        }
        rows.push(self.paint(
            AMBER,
            line(tr("A 뒤로   ~ / Esc 취소", "A back   ~ / Esc cancel")),
        ));
        rows
    }

    /// What the clock is set to, in words.
    pub(super) fn alarm_status(&self, world: &World) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let Some(at) = world.alarm_at() else {
            return tr("맞춘 알람이 없습니다.", "No alarm is set.").to_owned();
        };
        let minutes = at
            .saturating_sub(world.elapsed_moves())
            .div_ceil(60 * u64::from(MOVES_PER_TURN));
        format!(
            "{} {}:{:02}",
            tr("알람까지", "Alarm rings in"),
            minutes / 60,
            minutes % 60
        )
    }
}
