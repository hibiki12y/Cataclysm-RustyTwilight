//! Show both work and calendar time. A slow player may spend more than
//! one second per turn of the original activity.
use super::{fit_name, told, Language, Session, Told, Tone, View, AMBER, DIM, MINT, RUST, WATER};
use crate::view::seconds;
use crt_core::PetPlayReport;

impl Language {
    pub(super) fn play_verb(self, resuming: bool) -> &'static str {
        if resuming {
            self.text("놀이 계속", "Resume play")
        } else {
            self.text("놀아주기", "Play")
        }
    }

    pub(in crate::view) fn play_commands(self, session: &Session) -> Vec<(char, &'static str)> {
        let mut commands = Vec::new();
        if let Some(preview) = session.mobility.play_preview(&session.mission.world) {
            commands.push(('.', self.play_verb(preview.remaining_moves.is_some())));
            commands.push(('x', self.text("최대 10초", "Up to 10 s")));
        }
        commands.push(('n', self.text("돌아가기", "Back")));
        commands
    }
}

impl View {
    pub(in crate::view) fn play_feedback(&self, report: PetPlayReport) -> Told {
        let tr = |ko, en| self.language.text(ko, en);
        let elapsed = seconds(u64::from(report.elapsed_moves));
        if report.finished {
            told(
                Tone::Good,
                format!(
                    " {}   {elapsed}s   {} +{}",
                    tr("놀이 완료", "Play finished"),
                    tr("놀이 사기", "Play morale"),
                    report.morale_bonus
                ),
            )
        } else {
            told(
                Tone::Warn,
                format!(
                    " {}   {elapsed}s   {} {}",
                    tr("놀이 중단", "Play paused"),
                    tr("남은 행동력", "Moves left"),
                    report.remaining_moves
                ),
            )
        }
    }

    pub(super) fn play_panel(&self, session: &Session, width: usize) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let world = &session.mission.world;
        let menu = &session.mobility;
        let pet = menu.pet_target(world).expect("selected pet");
        let name = self.live_monster(&session.mission, pet).2;
        let preview = menu.play_preview(world).expect("checked pet play");
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!("{}   {name}", tr("동물과 놀기", "PLAY WITH PET"))),
            ),
            line(&format!(
                "{} +{}",
                tr("현재 놀이 사기", "Current play morale"),
                preview.morale_bonus
            )),
            rule.clone(),
        ];
        if let Some(remaining) = preview.remaining_moves {
            lines.push(self.paint(
                AMBER,
                line(&format!("{} {remaining}", tr("남은 행동력", "Moves left"))),
            ));
        } else {
            lines.push(line(&format!(
                "{} {}–{}",
                tr("필요한 행동력", "Moves"),
                preview.min_moves,
                preview.max_moves
            )));
        }
        if preview.waiting_seconds > 0 {
            lines.push(line(&format!(
                "{} {}s",
                tr("동물 대기 시간", "Pet wait time"),
                preview.waiting_seconds
            )));
        }
        let shortest = seconds(u64::from(preview.min_elapsed_moves));
        let longest = seconds(u64::from(preview.max_elapsed_moves));
        let duration = if shortest == longest {
            format!("{shortest}s")
        } else {
            format!("{shortest}–{longest}s")
        };
        lines.push(self.paint(
            WATER,
            line(&format!("{} {duration}", tr("예상 시간", "Estimated time"))),
        ));
        lines.push(rule);
        lines.push(self.paint(
            MINT,
            line(&format!(
                "Enter / . / Y {}",
                self.language.play_verb(preview.remaining_moves.is_some())
            )),
        ));
        lines.push(line(tr(
            "X 최대 10초만 놀고 멈추기",
            "X play for up to 10 s, then pause",
        )));
        lines.push(line(tr(
            "N / Esc 돌아가기   P 저장   Q 종료",
            "N / Esc back   P save   Q quit",
        )));
        lines
    }
}
