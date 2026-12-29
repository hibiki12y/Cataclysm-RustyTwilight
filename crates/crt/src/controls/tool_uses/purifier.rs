//! BN `iuse::water_purifier`: choose a container with water and clean it.

use crt_core::World;

use super::screens::Screen;
use crate::{
    controls::panels::{Said, Step},
    messages::Message,
    view::marks::Tone,
};

pub(super) const SCREEN: Screen = Screen {
    refused: |world, _| {
        let say = |ko: &str, en: &str| Some((ko.to_owned(), en.to_owned()));
        if world.is_riding() {
            return say(
                "탑승 중에는 할 수 없습니다.",
                "You cannot do that while mounted.",
            );
        }
        if vessels(world).is_empty() {
            return say("정화할 물이 없습니다.", "You don't have water to purify.");
        }
        None
    },
    page: |page| {
        let (world, language) = (page.world, page.language);
        page.title("무엇을 정수합니까?", "Purify what?");
        for id in vessels(world) {
            let name = language.item_name_of(world, world.instance(id)?.kind);
            let inside = world.contents(id)?;
            let water = language.item_name_of(world, inside.kind);
            page.cells(
                id,
                [name.to_owned(), format!("{water} ({})", inside.charges)],
            );
        }
        Some(())
    },
    choose: |game, pick| {
        if game.mission.world.water_purification(pick.target).is_none() {
            let large = Message::new(
                Tone::Plain,
                "물의 양이 너무 많아 정화할 수 없습니다.",
                "That volume of water is too large to purify.",
            );
            return Err(Said(large).into());
        }
        game.mission.purify_water(pick.target)?;
        Ok(Step::Changed)
    },
};

/// The containers of water in reach.
fn vessels(world: &World) -> Vec<u64> {
    let near = |it: &crt_core::ItemInstance| {
        it.position.map_or(true, |at| {
            let player = world.player();
            at.x.abs_diff(player.x) <= 1 && at.y.abs_diff(player.y) <= 1
        })
    };
    let raw = |id: &u64| {
        let inside = world.contents(*id);
        inside.is_some_and(|it| world.item_id(it.kind) == "water")
    };
    let ids = world.instances().filter(near).map(|it| it.id);
    ids.filter(raw).collect()
}
