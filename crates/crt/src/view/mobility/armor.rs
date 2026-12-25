//! Preview the actual carried or nearby piece and the animal's load.
use super::{fit_name, Language, Session, View, AMBER, DANGER, DIM, MINT, RUST, WATER};
use crt_core::PetArmorAction;

impl Language {
    pub(in crate::view) fn armor_feedback(self, action: PetArmorAction) -> &'static str {
        match action {
            PetArmorAction::Equip(_) => {
                self.text(" 동물에게 방어구를 입혔습니다.", " Pet armor equipped.")
            }
            PetArmorAction::Remove => self.text(
                " 방어구를 동물 발밑에 놓았습니다.",
                " Armor placed at the pet's feet.",
            ),
        }
    }

    fn pet_armor_action(self, action: PetArmorAction) -> &'static str {
        match action {
            PetArmorAction::Equip(_) => self.text("방어구 입히기", "Equip armor"),
            PetArmorAction::Remove => self.text("방어구 벗기기", "Remove armor"),
        }
    }

    pub(in crate::view) fn armor_commands(self, session: &Session) -> Vec<(char, &'static str)> {
        let menu = &session.mobility;
        let mut actions = Vec::new();
        if let Some(action) = menu.armor.and_then(|m| m.action) {
            actions.push(('.', self.pet_armor_action(action)));
        }
        if menu
            .armor_choices(&session.mission.world)
            .is_some_and(|c| c.actions.len() > 1)
        {
            actions.push(('[', self.text("이전 방어구", "Previous armor")));
            actions.push((']', self.text("다음 방어구", "Next armor")));
        }
        actions.push(('i', self.text("돌아가기", "Back")));
        actions
    }
}

impl View {
    pub(super) fn armor_panel(&self, session: &Session, width: usize) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let world = &session.mission.world;
        let menu = &session.mobility;
        let pet = menu.pet_target(world).expect("selected pet");
        let name = self.live_monster(&session.mission, pet).2;
        let options = menu.armor_choices(world).expect("checked armor selection");
        let state = &options.state;
        let action = menu.armor.expect("armor panel").action;
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!("{}   {name}", tr("동물 방어구", "PET ARMOR"))),
            ),
            line(&format!(
                "{} {}/{} g",
                tr("총중량", "Load"),
                state.weight_mg.div_ceil(1000),
                state.capacity_mg / 1000
            )),
            rule.clone(),
        ];
        if state.equipped {
            let source = state.armor.map_or_else(
                || tr("원래 방어구", "Original armor").to_owned(),
                |id| format!("#{id}"),
            );
            let kind = state
                .kind
                .as_deref()
                .map_or(tr("실물 없음", "Missing item"), |id| {
                    self.language.item_name_by_id(world.map().catalog(), id)
                });
            lines.push(self.paint(WATER, line(&format!("{source}   {kind}"))));
            let protection = state
                .protection
                .iter()
                .map(|(&kind, value)| format!("{} +{value}", self.language.damage_type(kind)))
                .collect::<Vec<_>>();
            if !protection.is_empty() {
                lines.push(line(tr("방어구 방호력", "Armor protection")));
                for row in protection.chunks(2) {
                    lines.push(line(&row.join("   ")));
                }
            }
            if action == Some(PetArmorAction::Remove) {
                lines.push(self.paint(
                    DANGER,
                    line(tr(
                        "벗기면 동물 발밑에 놓입니다.",
                        "Removed armor drops at the pet's feet.",
                    )),
                ));
            }
        } else if let Some(PetArmorAction::Equip(id)) = action {
            let item = world.instance(id).expect("selectable pet armor");
            let kind = self.language.item_name_of(world, item.kind);
            let (weight, volume) = world.dimensions(item);
            let source = if let Some(p) = item.position {
                format!("{} ({},{})", tr("바닥", "Ground"), p.x, p.y)
            } else {
                tr("소지품", "Carried").to_owned()
            };
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{}/{}   #{id} {kind}",
                    options.index + 1,
                    options.actions.len()
                )),
            ));
            lines.push(line(&format!(
                "{source}   +{} g   {volume} ml",
                weight.div_ceil(1000)
            )));
            if options.actions.len() > 1 {
                lines.push(line(tr("[ ] 방어구 선택", "[ ] choose armor")));
            }
        }
        lines.push(rule);
        if let Some(action) = action {
            lines.push(self.paint(
                MINT,
                line(&format!(
                    "Enter / . {}   {} {}",
                    self.language.pet_armor_action(action),
                    world.elapsed_cost(200),
                    tr("행동력", "moves")
                )),
            ));
        } else {
            lines.push(self.paint(
                AMBER,
                line(if state.equipped {
                    tr("방어구를 벗길 수 없습니다.", "Cannot remove this armor.")
                } else {
                    tr("맞는 방어구가 없습니다.", "No suitable armor.")
                }),
            ));
        }
        lines.push(line(tr(
            "I / Esc 돌아가기   P 저장   Q 종료",
            "I / Esc back   P save   Q quit",
        )));
        lines
    }
}
