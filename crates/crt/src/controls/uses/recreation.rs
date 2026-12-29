//! Games, meditation, practice, grooming and music from the use menu. All but music are
//! jobs of the work engine, so choosing the row again goes on where it stopped.
use super::super::{
    homestead::work::begin,
    panels::{Deed, Step},
    Session,
};
use crate::{messages::Message, view::marks::Tone};
use anyhow::{bail, ensure, Context, Result};
use crt_core::work::{Answer, Order, Target, Worker};

/// The job of a use that takes time.
fn job(action: &str) -> Option<&'static str> {
    Some(match action {
        "PLAY_GAME" => "play_game",
        "PORTABLE_GAME" => "portable_game",
        "MEDITATE" => "meditate",
        "train_skill" => "item_train",
        "SHAVEKIT" => "shave",
        "HAIRKIT" => "haircut",
        "CORRUPTED_FILE" => "open_corrupted_file",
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

/// Start the job, or go on with it. Practice first asks for its hours, as BN
/// does, unless it only goes on.
fn work(game: &mut Session, item: u64, job: &str, deed: &Deed) -> Result<Step> {
    let mut order = Order {
        worker: Worker::Survivor,
        target: Target::Item(item),
        pick: String::new(),
        tool: None,
        answer: Answer::None,
    };
    let world = &game.mission.world;
    let paused = world.current_work();
    let goes_on = paused.is_some_and(|work| work.continues(job, &order));
    match deed {
        Deed::Act('.') if job == "item_train" && !goes_on => {
            // A tool that cannot be used says why before any question.
            let offers = world.nearby_offers();
            let offer = offers
                .into_iter()
                .find(|offer| offer.job.id == job && offer.order.target == order.target)
                .context("the tool cannot be used now")?;
            offer.plan.map_err(anyhow::Error::new)?;
            return Ok(Step::Text {
                field: "hours",
                label: ("시간", "Hours"),
                text: String::new(),
                limit: 3,
            });
        }
        Deed::Act('.') => {}
        Deed::Text { field, text } if field == "hours" => order.answer = Answer::Text(text.clone()),
        _ => bail!("no such action"),
    }
    begin(game, job, order, u32::MAX)
}

pub(super) fn choose(game: &mut Session, item: u64, action: &str, deed: &Deed) -> Result<Step> {
    if let Some(job) = job(action) {
        return work(game, item, job, deed);
    }
    ensure!(matches!(deed, Deed::Act('.')), "no such action");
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
