//! The window after the portal is closed (BN `game::win_screen`), with the
//! scores that BN shows next, and the same facts for the memorial file.

use anyhow::bail;
use crt_core::{Victory, World};

use super::{
    memorial::score_rows,
    panels::{ListPanel, Passage},
    Language,
};
use crate::controls::{
    panels::{Deed, PanelDef, Step},
    PanelMenu, Session,
};

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "victory",
    key: None,
    label: ("승리", "Victory"),
    // Also after the end, for the survivor who went into the portal.
    available: |game| game.mission.world.victory().is_some(),
    open: |_| Step::Free,
    content: list,
    choose: |_, _, _: &Deed| bail!("no such action in the victory window"),
};

/// The days and seconds of the whole game up to the victory, as BN rounds.
fn duration(world: &World<'_>) -> (String, u64) {
    let seconds = world.seconds_to_victory().unwrap_or_default();
    (format!("{:.1}", seconds as f32 / 86_400.0), seconds)
}

fn list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let mut list = ListPanel::new(PANEL.id, tr(PANEL.label.0, PANEL.label.1));
    let Some(victory) = world.victory() else {
        return list;
    };
    let (days, seconds) = duration(world);
    let (color, fate) = if victory.sacrificed {
        (
            "red",
            tr(
                "불행히도, 이 위업을 달성하기 위해 스스로의 목숨을 희생해야 했습니다.",
                "Unfortunately, you had to sacrifice your life to achieve this.",
            ),
        )
    } else {
        (
            "green",
            tr(
                "당신은 지독한 시련을 이겨냈습니다.",
                "You managed to survive the ordeal.",
            ),
        )
    };
    let won = tr(
        "당신은 가까스로 포탈을 닫았고 침략을 끝냈습니다!",
        "You managed to close the portal and end the invasion!",
    );
    let took = if language.korean() {
        format!("{days} 일 소요됨 ({seconds} 초)")
    } else {
        format!("It took you {days} days ({seconds} seconds).")
    };
    list.passage = Some(Passage::marked(
        language,
        &format!(
            "{won}\n<color_{color}>{fate}</color>\n{took}\n{}",
            super::memorial::movement_score_note(language)
        ),
    ));
    list.rows = score_rows(game, language);
    // The row says it all, so the browser needs no second column.
    list.rows.iter_mut().for_each(|row| row.detail.clear());
    list
}

/// What BN writes into the memorial when the portal closes.
pub(super) fn memorial_lines(game: &Session, language: Language) -> Vec<String> {
    let world = &game.mission.world;
    let Some(Victory { sacrificed, .. }) = world.victory() else {
        return Vec::new();
    };
    let tr = |ko, en| language.text(ko, en);
    let (days, seconds) = duration(world);
    let female = game.mission.character().is_some_and(|c| c.female);
    let fate = match (sacrificed, female) {
        (false, _) => tr("안전하게 포탈을 닫았습니다.", "Safely closed the portal."),
        (true, false) => tr(
            "스스로의 목숨을 희생해 포탈을 닫았습니다.",
            "Sacrificed his life to close the portal.",
        ),
        (true, true) => tr(
            "스스로의 목숨을 희생해 포탈을 닫았습니다.",
            "Sacrificed her life to close the portal.",
        ),
    };
    vec![
        fate.to_owned(),
        if language.korean() {
            format!("{days} 일 만에 포탈 닫음 ({seconds} 초)")
        } else {
            format!("Closed the portal in {days} days ({seconds} seconds).")
        },
    ]
}
