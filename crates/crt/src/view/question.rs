//! The question that covers the game until the player answers it. The words
//! and the answers are data, so every client asks the same thing.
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
}

/// None while nothing is asked.
pub(crate) fn prompt(game: &Session, language: Language) -> Option<Prompt> {
    let tr = |ko, en| language.text(ko, en);
    let answer = |key, label: &str, yes| ActionItem {
        key: Some(key),
        label: label.into(),
        pick: Command::Answer { yes },
    };
    game.question.and_then(|id| match id {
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
        }),
    })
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
