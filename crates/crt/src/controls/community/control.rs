//! Taking control of a companion, as a deed on the companion's row of the
//! orders panel (BN `NPC_CHAT_CONTROL`).

use anyhow::{bail, Result};
use crt_core::community::ControlRefusal;

use super::super::{panels::Step, Session};
use crate::{
    messages::Message,
    view::{marks::Tone, names::resident_names, panels::ListPanel, Language},
};

/// The key of the deed. BN's own 'C' is not a letter a list can offer.
pub(crate) const KEY: char = 'o';

/// What the panel shows for the body that the player left.
pub(crate) fn shown_name(
    world: &crt_core::World<'_>,
    id: u32,
    name: &str,
    lang: Language,
) -> String {
    if world.left_body() == Some(id) {
        lang.text("원래 몸", "Your old body").to_owned()
    } else if let Some(npc) = world
        .npc(id)
        .filter(|npc| world.scenario_origin().is_some() && npc.name == name)
    {
        lang.scenario_resident_name(world, npc).to_owned()
    } else {
        lang.resident_name(world, name).to_owned()
    }
}

/// Offer the deed on a companion's row, unless the game has no such rule.
pub(crate) fn offer(list: &mut ListPanel, world: &crt_core::World<'_>, id: u32, lang: Language) {
    if world.control_check(id) == Err(ControlRefusal::Unavailable) {
        return;
    }
    if world.left_body() == Some(id) {
        list.action(KEY, lang.text("돌아가기", "Return to it"));
    } else {
        list.action(KEY, lang.text("조종하기", "Take control"));
    }
}

fn refusal_message(refusal: ControlRefusal) -> Message {
    let (ko, en) = match refusal {
        ControlRefusal::Unavailable => ("조종할 수 없다.", "You cannot take control."),
        ControlRefusal::NotFollowing => (
            "따라오는 동료만 조종할 수 있다.",
            "Only a companion who follows can be controlled.",
        ),
        ControlRefusal::Unheard => ("너무 멀어 들리지 않는다.", "Too far away to hear you."),
        ControlRefusal::OldBodyDead => ("원래 몸은 죽었다.", "Your old body is dead."),
        ControlRefusal::NotFree => (
            "탈것, 물, 거미줄에서 먼저 벗어나야 한다.",
            "Leave the vehicle, mount, water or web first.",
        ),
        ControlRefusal::Busy => (
            "하던 작업이나 켜진 신관을 먼저 끝내야 한다.",
            "Finish the craft or lit fuse first.",
        ),
        ControlRefusal::Implants => (
            "이식물이 있는 몸은 바꿀 수 없다.",
            "Implants cannot change bodies.",
        ),
        ControlRefusal::Effects => (
            "몸에 남은 특수 효과 때문에 바꿀 수 없다.",
            "Special effects on you keep you in this body.",
        ),
    };
    Message::new(Tone::Warn, ko, en)
}

pub(crate) fn choose(game: &mut Session, id: u32) -> Result<Step> {
    let back = game.mission.world.left_body() == Some(id);
    let name = game
        .mission
        .world
        .npc(id)
        .map(|n| n.name.clone())
        .unwrap_or_default();
    if let Err(refusal) = game.mission.world.control_npc(id) {
        game.tell(refusal_message(refusal));
        bail!("control refused");
    }
    let [ko, en] = resident_names(&game.mission.world, &name);
    let (ko, en) = if back {
        (
            "원래 몸으로 돌아왔다.".to_owned(),
            "You are yourself again.".to_owned(),
        )
    } else {
        (
            format!("이제 {ko}의 몸을 조종한다."),
            format!("You now control {en}."),
        )
    };
    game.tell(Message::new(Tone::Good, &ko, &en));
    Ok(Step::Then(super::super::panels::After::Map))
}

#[cfg(test)]
mod tests;
