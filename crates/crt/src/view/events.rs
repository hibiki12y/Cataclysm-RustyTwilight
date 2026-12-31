//! News of events that waited for their moment, such as the police robots.

use crt_core::{Rising, TimedEventNotice, MOVES_PER_TURN};

use super::{fit_name, View, DANGER};
use crate::{controls::Session, mission::Mission};

impl View {
    /// What came down during the last action, the worst first.
    pub(super) fn collapse_news(&self, game: &Mission) -> Vec<&'static str> {
        let Some(collapse) = game.world.last_collapse() else {
            return Vec::new();
        };
        let tr = |ko, en| self.language.text(ko, en);
        let mut news = Vec::new();
        if collapse.buried {
            news.push(tr(
                "떨어지는 잔해에 맞아 짓눌렸습니다!",
                "You are crushed by the falling debris!",
            ));
        }
        if collapse.vehicle {
            news.push(tr(
                "무너진 잔해가 차량을 덮쳤습니다!",
                "Falling debris hits a vehicle!",
            ));
        }
        if news.is_empty() {
            news.push(tr("건물 일부가 무너져 내립니다!", "Something collapses!"));
        }
        news
    }

    /// The status line of a collapse.
    pub(super) fn collapse_line(&self, game: &Mission, cols: u16) -> Option<String> {
        let mut text = format!("  {}", self.collapse_news(game).first()?);
        let taken = game.world.damage_taken();
        if taken > 0 {
            text.push_str(&format!("  -{taken} HP"));
        }
        Some(self.paint(DANGER, fit_name(&text, cols.into())))
    }

    /// Tell of a body that rose in sight during the last action, as BN does.
    pub(super) fn rising_line(&self, game: &Mission) -> Option<&'static str> {
        let tr = |ko, en| self.language.text(ko, en);
        Some(match game.world.rising()? {
            Rising::Corpse => tr(
                "주변의 시체가 일어나 이쪽으로 다가옵니다!",
                "A nearby corpse rises and moves towards you!",
            ),
            Rising::Robot => tr(
                "주변의 로봇이 스스로를 수리해 일어납니다!",
                "A nearby robot has repaired itself and stands up!",
            ),
        })
    }

    /// Tell of what a waiting event did during the last action.
    pub(super) fn timed_event_line(&self, session: &Session, cols: u16) -> Option<String> {
        if session
            .mission
            .world
            .alarm_sounded_since(session.action_start())
        {
            let text = self
                .language
                .text("  경보가 울립니다!", "  An alarm goes off!");
            return Some(self.paint(DANGER, fit_name(text, cols.into())));
        }
        let start = session.action_start();
        if let Some(name) = session.mission.world.vanished_vehicle_since(start) {
            let ko = format!("  당신의 {name}이(가) 사라졌습니다.");
            let en = format!("  Your {name} winks out of existence.");
            let text = self.language.text(&ko, &en);
            return Some(self.paint(DANGER, fit_name(text, cols.into())));
        }
        let report = session.mission.world.timed_event_report()?;
        if report.second * u64::from(MOVES_PER_TURN) <= session.action_start() {
            return None;
        }
        let text = match report.notice {
            TimedEventNotice::Eyebot => self.language.text(
                "  근처에 아이봇이 급강하했습니다!",
                "  An eyebot swoops down nearby!",
            ),
            TimedEventNotice::RootsCrumble => self.language.text(
                "  주변의 뿌리들이 갈라지고 부서지기 시작합니다.",
                "  The surrounding roots begin to crack and crumble.",
            ),
        };
        Some(self.paint(DANGER, fit_name(text, cols.into())))
    }
}
