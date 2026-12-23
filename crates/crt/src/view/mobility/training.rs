//! Training requirements stay visible even when the pet cannot start a lesson.
use super::{fit_name, told, Language, Session, Told, Tone, View, AMBER, DIM, MINT, RUST, WATER};
use crate::view::seconds;
use crt_core::PetTrainingReport;

impl Language {
    pub(super) fn training_verb(self, resuming: bool) -> &'static str {
        if resuming {
            self.text("훈련 계속", "Resume training")
        } else {
            self.text("훈련", "Train")
        }
    }

    pub(in crate::view) fn training_commands(self, session: &Session) -> Vec<(char, &'static str)> {
        let mut commands = Vec::new();
        if let Some(preview) = session
            .mobility
            .training_preview(&session.mission.world)
            .filter(|p| p.can_train)
        {
            commands.push(('.', self.training_verb(preview.remaining_moves.is_some())));
            commands.push(('x', self.text("최대 10초", "Up to 10 s")));
        }
        commands.push(('n', self.text("돌아가기", "Back")));
        commands
    }
}

impl View {
    pub(in crate::view) fn training_feedback(&self, report: PetTrainingReport) -> Told {
        let tr = |ko, en| self.language.text(ko, en);
        let elapsed = seconds(u64::from(report.elapsed_moves));
        if !report.finished {
            return told(
                Tone::Warn,
                format!(
                    " {}   {elapsed}s   {} {}",
                    tr("훈련 중단", "Training paused"),
                    tr("남은 행동력", "Moves left"),
                    report.remaining_moves
                ),
            );
        }
        let (color, result) = if report.success {
            (Tone::Good, tr("훈련 성공", "Training succeeded"))
        } else {
            (Tone::Danger, tr("훈련 실패", "Training failed"))
        };
        told(
            color,
            format!(
                " {result}   {elapsed}s   Lv {}/{}   {} {}",
                report.level,
                report.max_level,
                tr("최대 HP", "Max HP"),
                report.max_hp
            ),
        )
    }

    pub(super) fn training_panel(&self, session: &Session, width: usize) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let world = &session.mission.world;
        let menu = &session.mobility;
        let pet = menu.pet_target(world).expect("selected pet");
        let name = self.live_monster(&session.mission, pet).2;
        let p = menu
            .training_preview(world)
            .expect("checked training profile");
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!("{}   {name}", tr("동물 훈련", "PET TRAINING"))),
            ),
            line(&format!(
                "{} {}/{}   HP {}/{}",
                tr("훈련 단계", "Level"),
                p.level,
                p.max_level,
                pet.hp,
                p.max_hp
            )),
            line(&format!(
                "{} {}/{}   {}",
                self.language.skill(&p.skill),
                p.skill_level,
                p.min_skill,
                if p.well_fed {
                    tr("배부름", "Well fed")
                } else {
                    tr("배고픔", "Hungry")
                }
            )),
        ];
        if p.bonded {
            lines.push(self.paint(
                MINT,
                line(tr("유대 보너스   기술 ×2", "Bond bonus   skill ×2")),
            ));
        }
        if p.combat_mount {
            lines.push(line(tr("전투 중 탑승 가능", "Combat mount")));
        }
        lines.push(rule.clone());
        if let Some(left) = p.remaining_moves {
            lines.push(self.paint(
                AMBER,
                line(&format!("{} {left}", tr("남은 행동력", "Moves left"))),
            ));
        }
        if p.waiting_seconds > 0 {
            lines.push(line(&format!(
                "{} {}s",
                tr("동물 대기 시간", "Pet wait time"),
                p.waiting_seconds
            )));
        }
        if p.can_train {
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{} {}s",
                    tr("예상 시간", "Estimated time"),
                    seconds(u64::from(p.elapsed_moves))
                )),
            ));
            lines.push(line(if p.skill_level < p.min_skill {
                tr(
                    "기술이 부족해 단계를 올릴 수 없습니다.",
                    "Your skill is too low to gain a level.",
                )
            } else {
                tr(
                    "성공 여부와 관계없이 포만이 사라집니다.",
                    "Training uses the meal even on failure.",
                )
            }));
            lines.push(rule);
            lines.push(self.paint(
                MINT,
                line(&format!(
                    "Enter / . / Y {}",
                    self.language.training_verb(p.remaining_moves.is_some())
                )),
            ));
            lines.push(line(tr(
                "X 최대 10초만 훈련하고 멈추기",
                "X train for up to 10 s, then pause",
            )));
        } else {
            let reason = if p.level >= p.max_level {
                tr("최고 단계에 도달했습니다.", "Maximum level reached.")
            } else if p.skill_level < p.min_skill {
                tr(
                    "훈련에 필요한 기술이 부족합니다.",
                    "Your skill is too low to train this pet.",
                )
            } else if !p.well_fed {
                tr("먼저 먹이를 주세요.", "Feed your pet first.")
            } else {
                tr(
                    "이 동물은 훈련할 수 없습니다.",
                    "This pet cannot be trained.",
                )
            };
            lines.push(self.paint(AMBER, line(reason)));
            lines.push(rule);
        }
        lines.push(line(tr(
            "N / Esc 돌아가기   P 저장   Q 종료",
            "N / Esc back   P save   Q quit",
        )));
        lines
    }
}
