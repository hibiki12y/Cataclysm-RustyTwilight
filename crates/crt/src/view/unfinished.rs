//! The list of unfinished items as data, and the name of such an item.
use crt_core::{character::UnfinishedCraft, ResumeDenial, UnfinishedItem, World};

use super::{
    marks::Tone, messages::both, panels::ListPanel, panels::PanelRow, seconds, Language, Place,
    View,
};
use crate::{
    controls::{unfinished::PANEL, PanelMenu, Session},
    messages::Message,
    mission::Mission,
    translate::Tongue,
};

impl Language {
    /// The name of the product and the batch above one.
    fn item_title(self, world: &World, craft: &str, batch: u16) -> String {
        let catalog = world.map().catalog();
        let recipe = catalog.recipe_catalog().ok().and_then(|r| r.get(craft));
        let name = recipe.map_or(craft, |recipe| self.result_name(world, recipe));
        if batch > 1 {
            format!("{name} ×{batch}")
        } else {
            name.to_owned()
        }
    }

    /// item::tname of a craft: `in progress %s (%d) (%d%%)`.
    pub(crate) fn unfinished_name(self, world: &World, craft: &UnfinishedCraft) -> String {
        let catalog = world.map().catalog();
        let recipe = catalog
            .recipe_catalog()
            .ok()
            .and_then(|r| r.get(&craft.recipe));
        let name = recipe.map_or(craft.recipe.as_str(), |r| self.result_name(world, r));
        let batch = if craft.batch > 1 {
            format!(" ({})", craft.batch)
        } else {
            String::new()
        };
        let done = craft.percent();
        if self.korean() {
            format!("{name}{batch} (제작 중 {done}%)")
        } else {
            format!("in progress {name}{batch} ({done}%)")
        }
    }
}

/// A short word for the table and the whole reason for the detail.
fn reason(language: Language, denial: &ResumeDenial) -> (&'static str, String) {
    let tr = |ko, en| language.text(ko, en);
    let (word, text) = match denial {
        ResumeDenial::Busy => (
            tr("작업 중", "Busy"),
            tr(
                "지금 하던 제작을 먼저 끝내거나 포기하세요.",
                "Finish or abandon the current craft first.",
            ),
        ),
        ResumeDenial::Mounted => (
            tr("탑승 중", "Mounted"),
            tr(
                "탑승 중에는 할 수 없습니다.",
                "You cannot do that while mounted.",
            ),
        ),
        ResumeDenial::UnknownRecipe => (
            tr("모름", "Unknown"),
            tr(
                "이 게임에 없는 제작법입니다. 해체만 할 수 있습니다.",
                "The recipe is not in this game. You can only take it apart.",
            ),
        ),
        ResumeDenial::RecipeChanged => (
            tr("변경", "Changed"),
            tr(
                "제작법이 바뀌었습니다. 해체만 할 수 있습니다.",
                "The recipe has changed. You can only take it apart.",
            ),
        ),
        ResumeDenial::Parts => (
            tr("재료", "Parts"),
            tr(
                "이어서 쓸 수 없는 재료가 있습니다. 해체만 할 수 있습니다.",
                "An ingredient cannot be used. You can only take it apart.",
            ),
        ),
        ResumeDenial::Charges => (
            tr("충전", "Charges"),
            tr(
                "도구의 충전량이 부족합니다.",
                "The tools need more charges.",
            ),
        ),
        ResumeDenial::Work(why) => (tr("불가", "No"), language.craft_problem(why)),
    };
    (word, text.to_owned())
}

fn row(game: &Mission, language: Language, item: &UnfinishedItem) -> PanelRow {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.world;
    let unknown = item.denial.is_none() && !game.may_continue(&item.recipe);
    let denial = match &item.denial {
        Some(denial) => Some(reason(language, denial)),
        None => unknown.then(|| {
            let text = tr(
                "제작법을 몰라 이어서 만들 수 없습니다.",
                "You don't know this recipe.",
            );
            (tr("모름", "Unknown"), text.to_owned())
        }),
    };
    let time = item.moves.map(|n| seconds(u64::from(n)));
    let mut detail = Vec::new();
    let state = match denial {
        Some((word, text)) => {
            detail.push(text);
            word.to_owned()
        }
        None => {
            let time = time.unwrap_or_default();
            detail.push(if language.korean() {
                format!("남은 시간 {time}초")
            } else {
                format!("{time}s left")
            });
            if !item.missing.is_empty() {
                let data = world.map().catalog();
                let parts = language.amounts(data, item.missing.iter().map(|(id, n)| (id, *n)));
                detail.push(format!("{}: {parts}", tr("보충할 재료", "Will add")));
            }
            if item.charges > 0 {
                let n = item.charges;
                detail.push(if language.korean() {
                    format!("충전량 {n} 사용")
                } else {
                    format!("Uses {n} charges")
                });
            }
            format!("{time}s")
        }
    };
    if item.spills {
        detail.push(
            tr(
                "해체하면 액체는 버려집니다.",
                "Taking it apart spills the liquid.",
            )
            .to_owned(),
        );
    }
    let cells = [
        language.item_title(world, &item.recipe, item.batch),
        format!("{}%", item.percent),
        state,
    ];
    let mut entry = PanelRow::new(item.id, cells);
    entry.detail = detail.join("  ");
    entry
}

pub(crate) fn list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mission = &game.mission;
    let items = mission
        .recipes()
        .map(|recipes| mission.world.unfinished_items(recipes))
        .unwrap_or_default();
    let title = if items.is_empty() {
        tr(
            "만들던 물품: 손이 닿는 곳에 없습니다",
            "Unfinished items: none in reach",
        )
    } else {
        tr("만들던 물품", "Unfinished items")
    };
    let mut list = ListPanel::new(PANEL.id, title);
    list.rows = items
        .iter()
        .map(|item| row(mission, language, item))
        .collect();
    list.action('.', tr("10분까지 계속", "Work up to 10 min"));
    list.action('x', tr("해체", "Take apart"));
    list
}

/// What the game says after work on an item: the report line of the craft.
pub(crate) fn worked(game: &Mission) -> Option<Message> {
    both(Tone::Good, |view: &View| {
        view.craft_feedback(game, Place::Log)
    })
}

/// What the game says after an item was taken apart.
pub(crate) fn taken_apart(world: &World, craft: &UnfinishedCraft) -> Message {
    let name = |language: Language| language.item_title(world, &craft.recipe, craft.batch);
    Message::new(
        Tone::Good,
        &format!(
            "해체: {}. 재료를 내려놓았습니다.",
            name(Tongue::bundled_korean())
        ),
        &format!(
            "Took apart: {}. The parts lie beside you.",
            name(Language::En)
        ),
    )
}
