//! Keep the highlighted stack, predicted load and skipped quantities visible
//! on a minimum-size terminal, even when the inventory spans multiple pages.
use super::{
    fit_name, told, Language, Session, Told, Tone, View, AMBER, DANGER, DIM, MINT, RUST, WATER,
};

impl Language {
    pub(in crate::view) fn stash_commands(self, session: &Session) -> Vec<(char, &'static str)> {
        let menu = &session.mobility;
        let world = &session.mission.world;
        let stash = menu.stash.as_ref().expect("stash menu");
        let mut commands = vec![
            (
                'x',
                self.text("전량 선택 / 해제", "Select all in stack / clear"),
            ),
            ('[', self.text("이전 물품", "Previous item")),
            (']', self.text("다음 물품", "Next item")),
        ];
        if world
            .pet_stash_preview(menu.direction.expect("pet"), &stash.selected)
            .is_ok_and(|plan| !plan.accepted.is_empty())
        {
            commands.push(('.', self.text("선택 물품 넣기", "Store selected items")));
        }
        commands.push(('a', self.text("뒤로", "Back")));
        commands
    }
}

impl View {
    pub(super) fn stash_panel(&self, session: &Session, width: usize) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let menu = &session.mobility;
        let world = &session.mission.world;
        let stash = menu.stash.as_ref().expect("stash menu");
        let items = menu.stash_items(world).expect("checked pet inventory");
        let index = items
            .iter()
            .position(|item| item.id == stash.cursor)
            .expect("selected stack");
        let state = menu.bag_choices(world).expect("checked bag").state;
        let plan = world
            .pet_stash_preview(menu.direction.expect("pet"), &stash.selected)
            .expect("checked quantities");
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!(
                    "{}   {}/{}",
                    tr("여러 물품 넣기", "STORE MULTIPLE"),
                    index + 1,
                    items.len()
                )),
            ),
            line(&format!(
                "{} {}/{} ml    {}/{} g",
                tr("예상", "After"),
                state.volume_ml + plan.volume_ml,
                state.capacity_ml,
                (state.weight_mg + plan.weight_mg).div_ceil(1000),
                state.capacity_mg / 1000
            )),
            self.paint(DIM, line(tr("선택 / 보유   물품", "Picked / owned   Item"))),
        ];
        let first = index.saturating_sub(2).min(items.len().saturating_sub(6));
        for item in items.iter().skip(first).take(6) {
            let active = item.id == stash.cursor;
            let instance = world.instance(item.id).expect("inventory stack");
            let picked = stash.quantity(item.id);
            let skipped = plan.skipped.iter().any(|x| x.id == item.id);
            let marker = match (active, stash.typing) {
                (true, true) => ">#",
                (true, false) => "> ",
                _ => "  ",
            };
            let status = if skipped {
                tr("제외", "Skip")
            } else if instance.equipped {
                tr("착용", "Worn")
            } else {
                ""
            };
            let kind = self.language.item_name_of(world, instance.kind);
            let color = if skipped {
                DANGER
            } else if active {
                WATER
            } else if picked > 0 {
                MINT
            } else {
                DIM
            };
            lines.push(self.paint(
                color,
                line(&format!(
                    "{marker} {picked}/{}  {status} #{} {kind}",
                    item.count, item.id
                )),
            ));
        }
        lines.push(self.paint(
            if plan.skipped.is_empty() { MINT } else { AMBER },
            line(&format!(
                "{} {}   {} {}   {} {}",
                tr("넣을 묶음", "Stacks to store"),
                plan.accepted.len(),
                tr("제외", "Skipped"),
                plan.skipped.len(),
                world.elapsed_cost(plan.moves),
                tr("행동력", "moves")
            )),
        ));
        if !plan.skipped.is_empty() {
            lines.push(self.paint(
                AMBER,
                line(tr(
                    "용량이나 무게를 초과한 물품은 제외합니다.",
                    "Items over the size or weight limit stay with you.",
                )),
            ));
        }
        lines.push(line(tr(
            "[ ] 이동   숫자 수량   X / Space 전량·해제",
            "[ ] move   Digits quantity   X / Space all or clear",
        )));
        if stash.typing {
            lines.push(line(tr(
                "Backspace 마지막 숫자 지우기",
                "Backspace delete last digit",
            )));
        }
        if !plan.accepted.is_empty() {
            lines.push(self.paint(
                MINT,
                line(tr(
                    "Enter / . 선택 물품 넣기",
                    "Enter / . store selected items",
                )),
            ));
        }
        lines.push(line(tr(
            "A / Esc 돌아가기   P 저장   Q 종료",
            "A / Esc back   P save   Q quit",
        )));
        lines
    }
}

impl View {
    pub(in crate::view) fn stash_progress(&self, report: crt_core::PetStashReport) -> Told {
        let tr = |ko, en| self.language.text(ko, en);
        let status = if report.cancelled {
            tr("작업 중단", "Stopped")
        } else if report.finished {
            tr("보관 완료", "Finished")
        } else if report.interrupted {
            tr("방해를 받아 멈췄습니다.", "Interrupted.")
        } else {
            tr("보관 중", "In progress")
        };
        told(
            if report.dropped > 0 || report.cancelled || report.interrupted {
                Tone::Warn
            } else {
                Tone::Good
            },
            format!(
                " {status}   {} {}   {} {}",
                tr("가방", "Stored"),
                report.stored,
                tr("바닥", "Dropped"),
                report.dropped
            ),
        )
    }

    pub(super) fn stash_activity_panel(&self, session: &Session, width: usize) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let task = session
            .mission
            .world
            .pet_stash_activity()
            .expect("active pet transfer");
        let [x, y, z] = task.at;
        let mut lines = vec![
            self.paint(RUST, line(tr("가방 보관 작업", "PET TRANSFER"))),
            line(&format!(
                "{} ({x},{y}) Z{z:+}   {} {}s",
                tr("대상", "Target"),
                tr("동물 대기", "Pet wait"),
                task.waiting_seconds
            )),
            line(&format!(
                "{} {}   {} {:+}",
                tr("남은 행동력", "Moves left"),
                task.remaining_moves,
                tr("행동력 잔액", "Move balance"),
                task.credit
            )),
            self.paint(
                DIM,
                line(tr(
                    "순서   물품 · 수량 · 행동력",
                    "Order   Item · Quantity · Moves",
                )),
            ),
        ];
        let data = session.mission.world.map().catalog();
        for (index, entry) in task.items.iter().take(6).enumerate() {
            let kind = fit_name(self.language.item_name_by_id(data, &entry.kind), 20);
            lines.push(self.paint(
                if index == 0 { WATER } else { MINT },
                line(&format!(
                    "{}   {kind} ×{}   {}",
                    index + 1,
                    entry.quantity,
                    entry.moves
                )),
            ));
        }
        if task.items.len() > 6 {
            lines.push(line(&format!(
                "+{} {}",
                task.items.len() - 6,
                tr("묶음 더 있음", "more stacks")
            )));
        }
        lines.push(self.paint(
            AMBER,
            line(tr(
                "가방에 안 들어가면 동물 옆에 놓습니다.",
                "Items that no longer fit drop by the pet.",
            )),
        ));
        lines.push(line(tr(
            "Enter / . / Y 끝까지   X 한 턴",
            "Enter / . / Y finish   X one turn",
        )));
        lines.push(line(tr(
            "N 작업 취소   Esc 닫기   P 저장   Q 종료",
            "N cancel transfer   Esc back   P save   Q quit",
        )));
        lines
    }
}
