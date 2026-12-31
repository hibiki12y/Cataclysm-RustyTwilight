//! Games, meditation, practice, grooming and music from the use menu. All but music are
//! jobs of the work engine, so choosing the row again goes on where it stopped.
use super::super::{
    care::names,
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

/// Start the job, or go on with it. Practice first asks for its hours, as BN
/// does, and Wave 17 `PORTABLE_GAME` asks which minigame to play, unless it
/// only goes on.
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
    let asks_game =
        job == "portable_game" && world.in_wave(crt_core::gates::SM_PORTABLE_MINIGAMES) && !goes_on;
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
        Deed::Act('.') if asks_game => {
            let offers = world.nearby_offers();
            let offer = offers
                .into_iter()
                .find(|offer| offer.job.id == job && offer.order.target == order.target)
                .context("the device cannot be used now")?;
            offer.plan.map_err(anyhow::Error::new)?;
            return Ok(Step::Text {
                field: "game",
                label: (
                    "게임 (1:고양이 2:스네이크 3:소코반 4:지뢰찾기 5:라이츠온 6:아무거나)",
                    "Game (1:Kitten 2:Snake 3:Sokoban 4:Mines 5:Lights 6:Any)",
                ),
                text: String::new(),
                limit: 24,
            });
        }
        Deed::Act('.') => {}
        Deed::Text { field, text } if field == "hours" => order.answer = Answer::Text(text.clone()),
        Deed::Text { field, text } if field == "game" => {
            let selected = crt_core::portable_game_from_pick(text.trim())
                .context("choose 1-6 or a game name")?;
            order.pick = selected.to_owned();
        }
        _ => bail!("no such action"),
    }
    begin(game, job, order, u32::MAX)
}

pub(super) fn choose(game: &mut Session, item: u64, action: &str, deed: &Deed) -> Result<Step> {
    if let Some(job) = job(action) {
        return work(game, item, job, deed);
    }
    ensure!(matches!(deed, Deed::Act('.')), "no such action");
    let world = &mut game.mission.world;
    let kind = world.instance(item).context("no such item")?.kind;
    let [name_ko, name] = names(world, Some(kind));
    let message = if action == "MP3_ON" {
        world.toggle_music_player(item)?;
        Message::new(
            Tone::Plain,
            &format!("{name_ko}을(를) 껐습니다."),
            &format!("The {name} turns off."),
        )
    } else if world.toggle_instrument(item)? {
        Message::new(
            Tone::Good,
            &format!("{name_ko} 연주를 시작합니다."),
            &format!("You start playing your {name}."),
        )
    } else {
        Message::new(
            Tone::Plain,
            &format!("{name_ko} 연주를 멈춥니다."),
            &format!("You stop playing your {name}."),
        )
    };
    game.tell(message);
    Ok(Step::Changed)
}

#[cfg(test)]
mod tests;
