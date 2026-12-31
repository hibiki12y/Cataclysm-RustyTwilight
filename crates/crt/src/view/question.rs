//! The question that covers the game until the player answers it. The words
//! and the answers are data, so every client asks the same thing.
use crt_core::{StepDanger, StepWarning};
use serde::Serialize;

mod meal;

use super::{
    actions::ActionItem,
    screen::{Line, Row, Screen, Span},
    Language, View, AMBER, DIM, MINT, PALE, RUST,
};
use crate::{
    client::{Command, Question},
    controls::Session,
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Prompt {
    pub id: Question,
    pub title: String,
    pub detail: String,
    /// One button for each answer. Everything else cancels.
    pub answers: [ActionItem; 2],
    pub hint: &'static str,
    /// The answer of Enter, which the arrows move. None if every key but Y is
    /// a No.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chosen: Option<usize>,
}

/// None while nothing is asked.
pub(crate) fn prompt(game: &Session, language: Language) -> Option<Prompt> {
    let tr = |ko, en| language.text(ko, en);
    let answer = |key, label: &str, yes| ActionItem {
        key: Some(key),
        label: label.into(),
        pick: Command::Answer { yes },
    };
    let mut prompt = game.question.and_then(|id| match id {
        // `View::meal_question` has the words.
        Question::Meal => None,
        Question::Restart => Some(Prompt {
            id,
            title: tr("처음부터 다시 시작할까요?", "Restart from the beginning?").into(),
            detail: tr(
                "마지막으로 저장한 뒤의 진행은 사라집니다.",
                "Progress since the last save will be lost.",
            )
            .into(),
            answers: [
                answer('y', tr("다시 시작", "Restart"), true),
                answer('n', tr("계속하기", "Keep playing"), false),
            ],
            hint: tr(
                "그 밖의 입력은 모두 취소합니다.",
                "Anything else cancels too.",
            ),
            chosen: None,
        }),
        Question::Step(_) | Question::Attack(_) | Question::LetGo(_) | Question::ReadRecipes => {
            Some(Prompt {
                id,
                title: String::new(),
                detail: String::new(),
                answers: [
                    answer('y', tr("예", "Yes"), true),
                    answer('n', tr("아니오", "No"), false),
                ],
                hint: "",
                chosen: None,
            })
        }
    })?;
    // Both warnings use the same answers. Describe the current tile or resident.
    match prompt.id {
        Question::Step(key) => prompt.title = step_title(game, key, language),
        Question::Attack(attack) => {
            let npc = game.mission.world.npc(attack.resident)?;
            let name = language.resident_name(&game.mission.world, &npc.name);
            prompt.title =
                tr("정말로 %s을(를) 공격하시겠습니까?", "Really attack %s?").replace("%s", name);
            prompt.hint = tr("Enter 키를 누르면 취소합니다.", "Enter cancels.");
        }
        Question::LetGo(_) => {
            prompt.title = tr(
                "비행 중에 조작판에서 손을 뗍니까? 추락사고가 일어나게 될 것입니다.",
                "Really let go of controls while flying?  This will result in a crash.",
            )
            .into();
        }
        Question::ReadRecipes => prompt.title = recipes_title(game, language),
        Question::Restart | Question::Meal => {}
    }
    Some(prompt)
}

/// The words of MARK_ALL_RECIPES_READ in `crafting_gui.cpp`.
fn recipes_title(game: &Session, language: Language) -> String {
    let (ko, en) = if game.marks_all_recipes() {
        (
            "모든 제작법을 읽은 것으로 표시할까요? 이 과정은 돌이킬 수 없습니다.",
            "Mark all recipes as read?  This cannot be undone.",
        )
    } else if game.crafting.filter.is_empty() {
        (
            "이 탭의 제작법을 읽은 것으로 표시할까요? 이 과정은 돌이킬 수 없습니다. 예를 선택하고 V를 다시 눌러 모든 제작법을 표시할 수 있습니다.",
            "Mark recipes in this tab as read?  This cannot be undone.  You can mark all recipes by choosing yes and pressing V again.",
        )
    } else {
        (
            "필터된 제작법을 읽은 것으로 표시할까요? 이 과정은 돌이킬 수 없습니다. 예를 선택하고 V를 다시 눌러 모든 제작법을 표시할 수 있습니다.",
            "Mark filtered recipes as read?  This cannot be undone.  You can mark all recipes by choosing yes and pressing V again.",
        )
    };
    language.text(ko, en).into()
}

/// The words of `game::prompt_dangerous_tile` and `avatar_action::move`.
fn step_title(game: &Session, key: char, language: Language) -> String {
    let tr = |ko: &str, en: &str| language.text(ko, en).to_owned();
    let dangers = match game.step_warning(key) {
        Some(StepWarning::Water) => {
            return tr("물속으로 들어가시겠습니까?", "Dive into the water?")
        }
        Some(StepWarning::Danger(dangers)) => dangers,
        _ => {
            return tr(
                "공격받을 수 있습니다! 계속 진행합니까?",
                "You may be attacked!  Proceed?",
            )
        }
    };
    let names: Vec<_> = dangers
        .iter()
        .map(|danger| match danger {
            // BN keeps field names in lower case.
            StepDanger::Field(kind) => language.field_name(*kind).to_lowercase(),
            StepDanger::Trap(trap) => language.trap_name(trap).to_owned(),
            StepDanger::Ground(cell) => {
                let shown = cell.furniture.unwrap_or(cell.terrain);
                language.terrain_or_furniture_name(shown).to_owned()
            }
        })
        .collect();
    tr(
        &format!("정말로 {}에 발을 내딛습니까?", listed(&names, " ")),
        &format!("Really step into {}?", listed(&names, " and ")),
    )
}

/// `enumerate_as_string`: "a", "a and b" or "a, b, and c". The Korean of
/// Bright Nights has no word for `and`.
fn listed(names: &[String], and: &str) -> String {
    match names {
        [one, two] => format!("{one}{and}{two}"),
        [head @ .., last] if head.len() > 1 => {
            format!("{},{and}{last}", head.join(", "))
        }
        names => names.concat(),
    }
}

impl View {
    /// The question as a text screen in place of the game.
    pub(super) fn question(&self, game: &Session, cols: u16, rows: u16) -> Option<Screen> {
        let prompt = prompt(game, self.language)?;
        let span = |text: String, fg| Span {
            text,
            fg: Some(fg),
            bg: None,
        };
        let row = |line: Line, pick| Row {
            line,
            selected: false,
            pick,
        };
        let text = |text: &str, fg| row(vec![span(format!("  {text}"), fg)], None);
        let mut body = vec![
            row(Line::new(), None),
            text(&prompt.title, AMBER),
            text(&prompt.detail, PALE),
            row(Line::new(), None),
        ];
        body.extend(prompt.answers.into_iter().map(|answer| {
            let key = answer.key.map_or(' ', |key| key.to_ascii_uppercase());
            let line = vec![span(format!("  {key}   {}", answer.label), MINT)];
            row(line, Some(answer.pick))
        }));
        body.extend([row(Line::new(), None), text(prompt.hint, DIM)]);
        Some(Screen {
            cols,
            rows,
            title: vec![
                span(" CATACLYSM".into(), PALE),
                span("  RUSTY TWILIGHT".into(), RUST),
            ],
            objective: None,
            notice: None,
            body,
        })
    }
}
