//! What the tutorial adds to a command: progress, a new attempt after a
//! failure, and the way to another chapter, which is another game.
use anyhow::{Context, Result};

use super::{dispatch, slots::Storage, Command, Desk, Reply};
use crate::{
    checkpoint::{self, Checkpoint},
    controls::Session,
    mission::tutorial::{Chapter, Wish, CHAPTERS},
};
use crt_core::{Catalog, MapLibrary};

pub(super) fn apply<'a>(cmd: Command, game: &mut Session<'a>, desk: Desk<'_, 'a, '_>) -> Reply {
    let Desk {
        slots,
        walk,
        storage,
    } = desk;
    let finished = |game: &Session| game.course.as_ref().is_some_and(|c| c.finished());
    let met = |game: &Session| game.course.as_ref().map_or(0, |c| c.met.len());
    let (was_finished, before) = (finished(game), met(game));
    // A step of a walk was asked for once, by its first click.
    let counts = !matches!(cmd, Command::Stride {} | Command::StrideAhead {});
    let reply = dispatch(
        cmd,
        game,
        Desk {
            slots: &mut *slots,
            walk: &mut *walk,
            storage: &mut *storage,
        },
    );
    if matches!(reply, Reply::Quit | Reply::Menu | Reply::Confirm) {
        return reply;
    }
    let wish = game.course.as_mut().and_then(|course| course.wish.take());
    match wish {
        Some(Wish::Chapter(chapter)) => {
            *walk = None;
            if let Err(error) = begin(chapter, game, storage) {
                return Reply::Refused(super::Refused::NotNow.with(error));
            }
            return Reply::Done;
        }
        Some(wish) => {
            // The front end reads the wish from the last snapshot.
            if let Some(course) = &mut game.course {
                course.wish = Some(wish);
            }
            // Leaving must not need a save by hand.
            let _ = storage.autosave.save(game);
            return Reply::Quit;
        }
        None => {}
    }
    game.follow_course();
    if let Some(why) = game.course_lost() {
        *walk = None;
        let chapter = game.course.as_ref().map(|course| course.current());
        let again = chapter.context("no tutorial");
        if let Err(error) = again.and_then(|chapter| begin(chapter, game, storage)) {
            return Reply::Refused(super::Refused::NotNow.with(error));
        }
        if let Some(course) = &mut game.course {
            course.failed = Some(why);
        }
        return Reply::Done;
    }
    if met(game) != before {
        if finished(game) && !was_finished {
            *walk = None;
            game.offer_next_chapter();
        }
    } else if let Some(course) = game.course.as_mut().filter(|_| counts) {
        course.idle = course.idle.saturating_add(1);
    }
    reply
}

/// Replace the game with the start of a chapter. Only the progress stays.
fn begin<'a>(
    chapter: &'static Chapter,
    game: &mut Session<'a>,
    storage: &mut Storage<'a, '_>,
) -> Result<()> {
    let maps = storage.maps.context("the tutorial needs the maps of BN")?;
    let done = game.course.as_ref().map(|course| course.done.clone());
    let mut next = chapter.session(storage.manual.data, maps, done.unwrap_or_default())?;
    next.set_export_dir(game.export_dir());
    next.set_export_language(game.export_language());
    storage.autosave.reset_interval(&next);
    *game = next;
    // The place of the player must outlive a lost connection. A disk that
    // fails is reported by the next save.
    let _ = storage.autosave.save(game);
    Ok(())
}

/// Go on with a saved chapter. A place that has changed since starts anew
/// with the same progress. None stands for a save of the first tutorial.
pub(crate) fn resume<'a>(
    saved: Checkpoint,
    data: &'a Catalog,
    maps: &'a MapLibrary,
) -> Result<Option<Session<'a>>> {
    let Some(course) = saved.course.clone() else {
        return Ok(None);
    };
    let known = Chapter::find(&course.chapter).is_some();
    let restored = known.then(|| checkpoint::restore_authorized(saved, data, Some(maps), &[]));
    match restored {
        Some(Ok(game)) => Ok(Some(game)),
        _ => course.start(data, maps).map(Some),
    }
}

/// The first chapter for a player without any progress.
pub(crate) fn first<'a>(data: &'a Catalog, maps: &'a MapLibrary) -> Result<Session<'a>> {
    CHAPTERS[0].session(data, maps, Default::default())
}
