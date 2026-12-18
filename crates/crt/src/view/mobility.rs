//! Use the same posture and remaining oxygen on the map and movement panel.

use super::{fit_name, valley::arrow, View, AMBER, DANGER, DIM, MINT, RUST, WATER};
use crate::controls::Session;
use crt_core::{Posture, World};

impl View {
    pub(super) fn movement_status(&self, world: &World) -> Option<String> {
        let tr = |ko, en| self.language.text(ko, en);
        if let Some(air) = world.oxygen() {
            return Some(format!("O₂ {air}s"));
        }
        if world.swimming() {
            return Some(tr("수영", "Swimming").into());
        }
        match world.posture() {
            Posture::Standing => None,
            Posture::Crouching => Some(tr("웅크림", "Crouching").into()),
            Posture::Prone => Some(tr("엎드림", "Prone").into()),
        }
    }

    pub(super) fn mobility_panel(&self, session: &Session, cols: u16) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &session.mission.world;
        let menu = session.mobility;
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        let status = self
            .movement_status(world)
            .unwrap_or_else(|| tr("서 있음", "Standing").into());
        let tile = menu
            .direction
            .and_then(|dir| {
                let p = world.player().neighbor(dir)?;
                let cell = world.map().at(p)?;
                let target = if world.can_see(p) {
                    cell.furniture.unwrap_or(cell.terrain).id.as_str()
                } else {
                    tr("보이지 않음", "Out of sight")
                };
                Some(format!("{}   {},{}   {target}", arrow(dir), p.x, p.y))
            })
            .unwrap_or_else(|| tr("1–9 인접한 칸 선택", "1–9 choose a neighboring tile").into());
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!(
                    "{}   {}   {status}",
                    tr("이동과 자세", "MOVEMENT"),
                    tr("일시 정지", "PAUSED")
                )),
            ),
            self.paint(
                WATER,
                line(&format!(
                    "{} {}   {} {}",
                    tr("속도", "Speed"),
                    world.speed(),
                    tr("수영 비용", "Swim cost"),
                    world.swim_cost().unwrap_or_default()
                )),
            ),
            line(tr(
                "U 일어서기   C 웅크리기   L 엎드리기",
                "U stand   C crouch   L lie prone",
            )),
            line(tr("S 수면으로 올라가기", "S surface in deep water")),
            rule.clone(),
            self.paint(MINT, line(&tile)),
            line("7 ↖   8 ↑   9 ↗"),
            line("4 ←    @    6 →"),
            line("1 ↙   2 ↓   3 ↘"),
            line(tr(
                "먼저 1–9로 방향을 선택하세요.",
                "Choose a direction with 1–9 first.",
            )),
            self.paint(
                AMBER,
                line(tr("G 타고 넘기   V 뛰어넘기", "G climb over   V vault")),
            ),
            line(tr(
                "F 가구 밀기   B 가구 당기기",
                "F push furniture   B pull furniture",
            )),
            rule,
        ];
        if menu.blocked {
            lines.push(self.paint(
                DANGER,
                line(tr(
                    "현재 위치와 자세로는 할 수 없습니다.",
                    "Cannot do that from here in this posture.",
                )),
            ));
        }
        lines.push(line(tr(
            "_ / Esc 닫기   P 저장   R 재시작   Q 종료",
            "_ / Esc back   P save   R restart   Q quit",
        )));
        lines
    }
}
