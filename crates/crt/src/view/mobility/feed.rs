//! Choose a real food instance. Freshness and portions use the same
//! values as the survivor's own food panel.
use super::{
    fit_name, told, Language, Session, Told, Tone, View, AMBER, DANGER, DIM, MINT, RUST, WATER,
};
use crt_core::{PetFeedingOutcome, MOVES_PER_TURN};

impl Language {
    pub(in crate::view) fn feed_commands(self, session: &Session) -> Vec<(char, &'static str)> {
        let menu = &session.mobility;
        let mut actions = Vec::new();
        if let Some(selection) = menu.feed {
            if selection.confirm {
                return vec![
                    ('.', self.text("그래도 먹이 주기", "Feed anyway")),
                    ('n', self.text("먹이 주지 않기", "Decline")),
                ];
            }
            if selection.food.is_some() {
                actions.push(('.', self.text("먹이 건네기", "Offer food")));
            }
            if menu
                .feed_choices(&session.mission.world)
                .is_some_and(|c| c.state.food_ids.len() > 1)
            {
                actions.push(('[', self.text("이전 먹이", "Previous food")));
                actions.push((']', self.text("다음 먹이", "Next food")));
            }
        }
        actions.push(('w', self.text("뒤로", "Back")));
        actions
    }
}

impl View {
    pub(in crate::view) fn meal_feedback(&self, outcome: PetFeedingOutcome) -> Told {
        use PetFeedingOutcome::*;
        let tr = |ko, en| self.language.text(ko, en);
        let (color, message) = match outcome {
            Fed => (Tone::Good, tr(" 동물에게 먹이를 줬습니다.", " Animal fed.")),
            Tamed => (Tone::Good, tr(" 동물을 길들였습니다.", " Animal tamed.")),
            Refused => (
                Tone::Warn,
                tr(" 동물이 먹이를 거부했습니다.", " Animal refused the food."),
            ),
            Vanished => (
                Tone::Warn,
                tr(
                    " 먹이를 주려 했지만 사라졌습니다!",
                    " You try to feed it, but it vanishes!",
                ),
            ),
            Declined => (
                Tone::Warn,
                tr(" 먹이를 주지 않았습니다.", " Feeding declined."),
            ),
            Stolen => (
                Tone::Danger,
                tr(
                    " 손을 물고 먹이를 빼앗았습니다!",
                    " It bit your hand and stole the food!",
                ),
            ),
        };
        told(color, message)
    }

    pub(super) fn feed_panel(&self, session: &Session, width: usize) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let world = &session.mission.world;
        let menu = &session.mobility;
        let pet = menu.food_target(world).expect("selected animal");
        let name = self.live_monster(&session.mission, pet).2;
        let options = menu.feed_choices(world).expect("checked food selection");
        let state = &options.state;
        let selection = menu.feed.expect("feeding panel");
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        let mut lines = vec![self.paint(
            RUST,
            line(&format!("{}   {name}", tr("동물 먹이", "PET FOOD"))),
        )];
        let left = state.well_fed_seconds;
        if left > 0 {
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{}   {:02}:{:02}:{:02}",
                    tr("포만 지속 시간", "Well fed for"),
                    left / 3600,
                    left / 60 % 60,
                    left % 60
                )),
            ));
        }
        if state.tame {
            let mut bond = format!("{} {}", tr("유대감", "Bond"), state.bond_level);
            let wait = state.bonding_seconds;
            if wait > 0 {
                bond.push_str(&format!(
                    "   {} {:02}:{:02}:{:02}",
                    tr("교감 효과", "Bond effect"),
                    wait / 3600,
                    wait / 60 % 60,
                    wait % 60
                ));
            }
            lines.push(line(&bond));
            if let Some(id) = state.bonded_character_id {
                lines.push(line(&format!("{} #{id}", tr("유대 대상", "Bonded to"))));
            }
        } else {
            lines.push(line(tr("야생 동물", "Wild animal")));
        }
        lines.push(rule.clone());
        if let Some(id) = selection.food {
            let item = world.instance(id).expect("selected food");
            let kind = self.language.item_name_of(
                world,
                world
                    .contents(id)
                    .map_or(item.kind, |contents| contents.kind),
            );
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{}/{}   #{id} {kind}",
                    options.index + 1,
                    state.food_ids.len()
                )),
            ));
            if let Some(food) = world.food(id) {
                lines.push(line(&format!(
                    "{} {}   {}",
                    tr("남은 분량", "Portions"),
                    food.portions,
                    self.language.freshness(food)
                )));
            }
            if !selection.confirm && state.food_ids.len() > 1 {
                lines.push(line(tr("[ ] 먹이 선택", "[ ] choose food")));
            }
        }
        lines.push(rule);
        if selection.food.is_none() {
            lines.push(self.paint(
                AMBER,
                line(tr("소지한 먹이가 없습니다.", "No pet food carried.")),
            ));
        } else {
            let cost = format!(
                "{} {}",
                world.elapsed_cost(MOVES_PER_TURN),
                tr("행동력", "moves")
            );
            if selection.confirm {
                lines.push(self.paint(
                    AMBER,
                    line(tr(
                        "이미 배가 부릅니다. 다시 먹일까요?",
                        "Already well fed. Feed again?",
                    )),
                ));
                lines.push(line(&format!(
                    "{}   {cost}",
                    tr("어느 쪽이든 소모", "Either answer costs")
                )));
                lines.push(self.paint(
                    MINT,
                    line(tr("Enter / . 그래도 먹이 주기", "Enter / . feed anyway")),
                ));
                lines.push(line(tr(
                    "N / Esc 먹이 주지 않기   P 저장   Q 종료",
                    "N / Esc decline   P save   Q quit",
                )));
                return lines;
            }
            if !options.accepted() {
                lines.push(self.paint(
                    DANGER,
                    line(tr("이 먹이는 거부합니다.", "This food will be refused.")),
                ));
            }
            lines.push(self.paint(
                MINT,
                line(&format!(
                    "Enter / . {}   {cost}",
                    tr("먹이 건네기", "Offer food")
                )),
            ));
        }
        lines.push(line(tr(
            "W / Esc 돌아가기   P 저장   Q 종료",
            "W / Esc back   P save   Q quit",
        )));
        lines
    }
}
