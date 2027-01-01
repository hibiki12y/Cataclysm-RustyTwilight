//! `Character::will_eat` and `Character::takeoff` ask one question about the
//! selected item, with every reason for it.
use super::{ActionItem, Command, Prompt, Question, Session, View};
use crate::view::needs;
use crt_core::MealWarning;

impl View {
    /// The question before this meal, and every reason for it.
    pub(crate) fn meal_words(&self, game: &Session, id: u64) -> Option<(String, Vec<String>)> {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.mission.world;
        let kind = world.food(id)?.kind;
        let name = self.name_of(&game.mission, Some(id), kind);
        let meal = world.meal_preview(id)?;
        let reasons = meal.warnings.into_iter().map(|warning| {
            let (ko, en) = needs::warning_words(warning);
            match warning {
                // The terminal page has room only for a shorter line.
                MealWarning::Full => tr(
                    ko,
                    "You're full already and the excess food will be wasted.",
                ),
                _ => tr(ko, en),
            }
        });
        let reasons = reasons.map(str::to_owned).collect();
        let details = world.map().catalog().food_details(kind);
        let eaten = world
            .item_definition(kind)
            .is_some_and(|def| def.flags.contains("USE_EAT_VERB"));
        let category = details.as_ref().map(|food| food.category.as_str());
        let (ko, en) = match category.filter(|_| !eaten) {
            Some("DRINK") => ("마실까요", "Drink"),
            Some("MED") => ("복용할까요", "Consume"),
            _ => ("먹을까요", "Eat"),
        };
        let ko = format!("그래도 {name}을(를) {ko}?");
        let en = format!("{en} your {name} anyway?");
        Some((self.language.text(&ko, &en).to_owned(), reasons))
    }

    /// The question that the open item list waits for.
    pub(crate) fn meal_question(&self, game: &Session) -> Option<Prompt> {
        if !game.menu.confirm_meal || !game.mode.item_list() {
            return None;
        }
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.mission.world;
        let rows = game.menu.rows(world, game.mode);
        let it = rows[game.menu.index(&rows)?];
        // BN asks about the food in a container, not about the container.
        let food = world.food(it.id).map_or(it.kind, |food| food.kind);
        let undress = crate::controls::asks_before_undressing(world, it.id);
        let kind = if undress { it.kind } else { food };
        let name = self.name_of(&game.mission, Some(it.id), kind);
        let (title, detail) = if undress && crate::controls::items::drop_needs_review(world, it) {
            let ko = format!("{name}을(를) 벗을 때 함께 내려놓을 물품을 확인할까요?");
            let en = format!("Review what would drop with your {name}?");
            let why = tr(
                "벗으면 소지품을 담을 공간이 부족합니다.",
                "Your remaining pockets can't hold everything.",
            );
            (self.language.text(&ko, &en).to_owned(), why.to_owned())
        } else if undress {
            let ko = format!("{name}을(를) 바닥에 놓을까요?");
            let en = format!("No room in inventory for your {name}.  Drop it?");
            let why = tr("소지품에 넣을 공간이 없습니다.", "");
            (self.language.text(&ko, &en).to_owned(), why.to_owned())
        } else {
            let (title, reasons) = self.meal_words(game, it.id)?;
            (title, reasons.join("\n"))
        };
        let answer = |key, label: &str, yes| ActionItem {
            key: Some(key),
            label: label.into(),
            pick: Command::Answer { yes },
        };
        Some(Prompt {
            id: Question::Meal,
            title,
            detail,
            answers: [
                answer('y', tr("예", "Yes"), true),
                answer('n', tr("아니오", "No"), false),
            ],
            hint: "",
            chosen: Some(usize::from(!game.menu.chose_yes)),
        })
    }
}
