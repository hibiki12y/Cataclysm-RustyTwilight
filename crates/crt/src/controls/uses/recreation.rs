//! Games, meditation and music from the use menu. A game or a meditation is a
//! job of the work engine, so choosing the row again goes on where it stopped.
use super::super::{
    homestead::work::begin,
    panels::{Deed, Step},
    Session,
};
use crate::{messages::Message, view::marks::Tone};
use anyhow::{ensure, Context, Result};
use crt_core::work::{Answer, Order, Target, Worker};

/// The job of a use that takes time.
fn job(action: &str) -> Option<&'static str> {
    Some(match action {
        "PLAY_GAME" => "play_game",
        "PORTABLE_GAME" => "portable_game",
        "MEDITATE" => "meditate",
        _ => return None,
    })
}

/// Whether this module settles the use.
pub(super) fn takes(action: &str) -> bool {
    job(action).is_some() || matches!(action, "musical_instrument" | "MP3_ON")
}

fn name(game: &Session, item: u64) -> Option<String> {
    let world = &game.mission.world;
    let kind = world.instance(item)?.kind;
    Some(world.item_definition(kind)?.name.clone())
}

pub(super) fn choose(game: &mut Session, item: u64, action: &str, deed: &Deed) -> Result<Step> {
    ensure!(matches!(deed, Deed::Act('.')), "no such action");
    if let Some(job) = job(action) {
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Item(item),
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        };
        return begin(game, job, order, u32::MAX);
    }
    let name = name(game, item).context("no such item")?;
    let world = &mut game.mission.world;
    let message = if action == "MP3_ON" {
        world.toggle_music_player(item)?;
        Message::new(
            Tone::Plain,
            &format!("{name}을(를) 껐습니다."),
            &format!("The {name} turns off."),
        )
    } else if world.toggle_instrument(item)? {
        Message::new(
            Tone::Good,
            &format!("{name} 연주를 시작합니다."),
            &format!("You start playing your {name}."),
        )
    } else {
        Message::new(
            Tone::Plain,
            &format!("{name} 연주를 멈춥니다."),
            &format!("You stop playing your {name}."),
        )
    };
    game.tell(message);
    Ok(Step::Changed)
}

#[cfg(test)]
mod tests;
