//! BN `iuse::autoclave`: choose a CBM that is not sterile and clean it.

use anyhow::Result;
use crt_core::World;

use super::screens::{Page, Pick, Screen};
use crate::{
    controls::{
        panels::{After, Said, Step},
        Session,
    },
    messages::Message,
    view::marks::Tone,
};

pub(super) const SCREEN: Screen = Screen {
    refused: |world, _| {
        let none = (
            "멸균 처리할 장치가 없습니다.".to_owned(),
            "You don't have any devices to sterilize.".to_owned(),
        );
        dirty(world).is_empty().then_some(none)
    },
    page,
    choose,
};

fn dirty(world: &World) -> Vec<u64> {
    let carried = world.instances().filter(|it| it.position.is_none());
    let ids = carried.map(|it| it.id);
    ids.filter(|&id| world.nonsterile_cbm(id)).collect()
}

fn page(page: &mut Page) -> Option<()> {
    let (world, language) = (page.world, page.language);
    page.title(
        "멸균 처리할 장치를 선택하세요:",
        "Select a device to sterilize:",
    );
    for id in dirty(world) {
        let name = language.item_name_of(world, world.instance(id)?.kind);
        let time = world.sterilization_preview(id).map(|(_, moves)| moves);
        let time = time.map_or_else(String::new, |moves| crate::view::seconds(moves.into()));
        page.cells(id, [name.to_owned(), time]);
    }
    Some(())
}

fn choose(game: &mut Session, pick: &Pick) -> Result<Step> {
    let world = &mut game.mission.world;
    if world.sterilization_preview(pick.target).is_none() {
        let lacks = Message::new(
            Tone::Warn,
            "응급처치 3, 전자공학 1, 물 8회분, 고압멸균 파우치와 충전된 축전지가 필요합니다.",
            "You need first aid 3, electronics 1, 8 portions of water, an autoclave pouch and a charged storage battery.",
        );
        return Err(Said(lacks).into());
    }
    let message = if world.sterilize_cbm(pick.target)? {
        Message::new(
            Tone::Good,
            "CBM을 멸균 처리했습니다.",
            "The CBM is now sterile.",
        )
    } else {
        Message::new(
            Tone::Warn,
            "멸균 처리를 마치지 못했습니다.",
            "You could not finish the cycle.",
        )
    };
    game.tell(message);
    Ok(Step::Then(After::Map))
}
