//! Pet equipment gets its own screen so the leash and saddle controls
//! remain reachable even on a 56-column terminal.
use super::{fit_name, Language, Session, View, AMBER, DANGER, DIM, MINT, RUST, WATER};
use crt_core::PetBagAction;

impl Language {
    pub(in crate::view) fn bag_feedback(self, action: PetBagAction) -> &'static str {
        match action {
            PetBagAction::Attach(_) => self.text(" 가방을 달았습니다.", " Bag attached."),
            PetBagAction::Remove => {
                self.text(" 가방을 발밑에 놓았습니다.", " Bag placed at your feet.")
            }
        }
    }

    fn bag_action(self, action: PetBagAction) -> &'static str {
        match action {
            PetBagAction::Attach(_) => self.text("가방 달기", "Attach bag"),
            PetBagAction::Remove => self.text("가방 벗기기", "Remove bag"),
        }
    }

    pub(in crate::view) fn bag_commands(self, session: &Session) -> Vec<(char, &'static str)> {
        let menu = &session.mobility;
        let mut commands = Vec::new();
        if let Some(action) = menu.bag.and_then(|m| m.action) {
            commands.push(('.', self.bag_action(action)));
        }
        if menu
            .bag_choices(&session.mission.world)
            .is_some_and(|c| c.count() > 1)
        {
            commands.push(('[', self.text("이전", "Previous")));
            commands.push((']', self.text("다음", "Next")));
        }
        commands.push(('a', self.text("돌아가기", "Back")));
        commands
    }
}

impl View {
    pub(super) fn bag_panel(&self, session: &Session, width: usize) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let world = &session.mission.world;
        let menu = &session.mobility;
        let pet = menu.pet_target(world).expect("selected pet");
        let name = self.live_monster(&session.mission, pet).2;
        let choices = menu.bag_choices(world).expect("checked bag selection");
        let state = &choices.state;
        let action = menu.bag.expect("bag panel").action;
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!("{}   {name}", tr("동물 가방", "PET BAG"))),
            ),
            line(&format!(
                "{} {:.1}/{:.1} kg",
                tr("총중량", "Load"),
                state.weight_mg as f64 / 1_000_000.0,
                state.capacity_mg as f64 / 1_000_000.0
            )),
            rule.clone(),
        ];
        if state.equipped {
            let source = state.bag.map_or_else(
                || tr("원래 가방", "Original bag").to_owned(),
                |id| format!("#{id}"),
            );
            let kind = state
                .kind
                .as_deref()
                .unwrap_or(tr("실물 없음", "Missing item"));
            lines.push(self.paint(WATER, line(&format!("{source}   {kind}"))));
            lines.push(line(&format!(
                "{} {}/{} ml",
                tr("사용량", "Used"),
                state.volume_ml,
                state.capacity_ml
            )));
            let count = state.contents.len();
            if count == 0 {
                lines.push(line(tr("비어 있음", "Empty")));
            } else {
                lines.push(line(&format!(
                    "{}   {}/{count}",
                    tr("내용물", "Contents"),
                    choices.index + 1
                )));
                let start = choices.index.saturating_sub(2).min(count.saturating_sub(4));
                for (i, item) in state.contents.iter().enumerate().skip(start).take(4) {
                    let mark = if i == choices.index { '>' } else { ' ' };
                    lines.push(line(&format!(
                        "{mark} {} ×{}   {} ml",
                        fit_name(&item.kind, 24),
                        item.count,
                        item.volume_ml
                    )));
                }
            }
        } else if let Some(PetBagAction::Attach(id)) = action {
            let bag = world.instance(id).expect("selectable bag");
            let kind = world.item_id(bag.kind);
            let source = if let Some(p) = bag.position {
                format!("{} ({},{})", tr("바닥", "Ground"), p.x, p.y)
            } else if bag.equipped {
                tr("착용 중", "Worn").to_owned()
            } else {
                tr("소지품", "Carried").to_owned()
            };
            let capacity = world
                .item_definition(bag.kind)
                .expect("storage armor")
                .storage_ml;
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{}/{}   #{id} {kind}",
                    choices.index + 1,
                    choices.count()
                )),
            ));
            lines.push(line(&format!(
                "{source}   {} {capacity} ml",
                tr("용량", "Capacity")
            )));
        }
        if choices.count() > 1 {
            lines.push(line(tr("[ ] 이전 / 다음", "[ ] previous / next")));
        }
        lines.push(rule);
        if let Some(action) = action {
            let raw = if action == PetBagAction::Remove && !state.contents.is_empty() {
                400
            } else {
                200
            };
            if action == PetBagAction::Remove {
                lines.push(self.paint(
                    DANGER,
                    line(tr(
                        "가방과 내용물을 발밑에 놓습니다.",
                        "The bag and contents go to your feet.",
                    )),
                ));
            }
            lines.push(self.paint(
                MINT,
                line(&format!(
                    "Enter / . {}   {} {}",
                    self.language.bag_action(action),
                    world.elapsed_cost(raw),
                    tr("행동력", "moves")
                )),
            ));
        } else {
            lines.push(self.paint(
                AMBER,
                line(if state.equipped {
                    tr("가방을 벗길 수 없습니다.", "Cannot remove the bag.")
                } else {
                    tr("달 수 있는 가방이 없습니다.", "No suitable bag.")
                }),
            ));
        }
        lines.push(line(tr(
            "A / Esc 돌아가기   P 저장   Q 종료",
            "A / Esc back   P save   Q quit",
        )));
        lines
    }
}
