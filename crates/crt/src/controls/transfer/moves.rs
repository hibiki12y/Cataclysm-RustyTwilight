//! A transfer as one activity of BN. An interruption asks whether to stop it,
//! and until the answer comes the question holds what has not moved.
use std::collections::{BTreeSet, VecDeque};

use anyhow::{ensure, Result};
use crt_core::{NearbyPlace, TransferPlace as Place, TransferReport, TransferStays, World};
use serde::{Deserialize, Serialize};

use super::{said, What};
use crate::{
    controls::{
        interrupt::{Distraction, Rest, Task},
        panels::{After, Step},
        rest::Look,
        Session,
    },
    messages::Message,
    view::transfer::{moved_nearby, stayed, stopped},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Moves {
    to: NearbyPlace,
    /// In the order in which they are emptied.
    sources: VecDeque<Source>,
    done: Done,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Source {
    pub from: NearbyPlace,
    pub ids: Vec<u64>,
    /// How many units of them move at most.
    pub amount: u32,
}

impl Source {
    /// `amount` units of these items, or all of them.
    pub(super) fn new(
        world: &World,
        from: NearbyPlace,
        ids: Vec<u64>,
        amount: Option<u32>,
    ) -> Result<Self> {
        let units = ids.iter().map(|&id| world.item_units(id));
        let units = units.fold(0, u32::saturating_add);
        let amount = amount.unwrap_or(units);
        ensure!(
            ids.is_empty() || (1..=units).contains(&amount),
            "invalid amount"
        );
        Ok(Self { from, ids, amount })
    }
}

/// A [`TransferReport`] for a save.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Done {
    moved: u32,
    left: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<TransferStays>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
}

impl Done {
    fn new(world: &World, report: TransferReport) -> Self {
        Self {
            moved: report.moved,
            left: report.left,
            reason: report.reason,
            kind: report.kind.map(|kind| world.item_id(kind).to_owned()),
        }
    }

    fn report(&self, world: &World) -> TransferReport {
        let kind = self.kind.as_deref();
        TransferReport {
            moved: self.moved,
            left: self.left,
            reason: self.reason,
            kind: kind.and_then(|id| world.map().catalog().item_kind(id)),
        }
    }
}

impl Moves {
    pub(super) fn new(to: NearbyPlace, sources: impl IntoIterator<Item = Source>) -> Self {
        Self {
            to,
            sources: sources.into_iter().collect(),
            done: Done::default(),
        }
    }

    /// BN drops out of the bag, picks up into it and moves all else.
    pub(crate) fn task(&self) -> Option<Task> {
        Some(match (self.sources.front()?.from.place, self.to.place) {
            (Place::Bag, _) => Task::Drop,
            (_, Place::Bag) => Task::PickUp,
            _ => Task::MoveItems,
        })
    }

    pub(crate) fn valid(&self, world: &World) -> bool {
        let mut seen = BTreeSet::new();
        let kind = self.done.kind.as_deref();
        self.done.moved > 0
            && kind.map_or(true, |id| world.map().catalog().item_kind(id).is_some())
            && self.sources.iter().all(|source| {
                source.amount > 0
                    && source.from != self.to
                    && !source.ids.is_empty()
                    && source.ids.iter().all(|&id| seen.insert(id))
            })
    }

    fn left(&self) -> u32 {
        let amounts = self.sources.iter().map(|source| source.amount);
        amounts.fold(0, u32::saturating_add)
    }
}

/// Move until all is done or something stops it that the player does not
/// ignore. The report of all the parts comes at the end.
pub(crate) fn go_on(
    game: &mut Session,
    mut moves: Moves,
    ignored: BTreeSet<Distraction>,
) -> Result<Step> {
    let off = &game.scenario_controls.ignored_distractions | &ignored;
    let task = moves.task();
    let world = &mut game.mission.world;
    let here = world.player();
    let mut total = moves.done.report(world);
    while let Some(source) = moves.sources.front_mut() {
        if world.check_transfer_nearby(source.from, moves.to).is_err() {
            break;
        }
        let look = Look::new(world);
        let what = What::Rest {
            ids: &source.ids,
            amount: source.amount,
        };
        let run = world.transfer_run(source.from, what, moves.to)?;
        let mut report = run.report;
        report.left -= run.pending;
        total.add(report);
        let tried = run.rest.len() < source.ids.len();
        if run.rest.is_empty() {
            moves.sources.pop_front();
        } else {
            (source.ids, source.amount) = (run.rest, run.pending);
        }
        if !run.interrupted || moves.sources.is_empty() {
            continue;
        }
        if world.hp() == 0 || world.player() != here {
            break;
        }
        // The core knows that something disturbed the transfer.
        let news = look.news(world).or_else(|| Look::seen_again(world));
        match (news, task) {
            (Some((kind, _)), _) if off.contains(&kind) && tried => {}
            (Some(news), Some(task)) if !off.contains(&news.0) => {
                moves.done = Done::new(world, total);
                game.ask_about_rest(news, task, ignored, Rest::Moves(moves));
                return Ok(Step::Then(After::Map));
            }
            _ => break,
        }
    }
    game.scenario_controls.interrupted = None;
    let cut = !moves.sources.is_empty();
    if cut {
        total.left = total.left.saturating_add(moves.left());
        total.reason = Some(TransferStays::Interrupted);
    }
    if total.moved == 0 {
        return Err(said(stayed(total)));
    }
    game.tell(moved_nearby(&game.mission.world, moves.to, total));
    Ok(if cut {
        Step::Then(After::Map)
    } else {
        Step::Changed
    })
}

/// Leave the rest where it is and say what came between.
pub(crate) fn stop(game: &mut Session, moves: Moves, reason: &Message) {
    let world = &game.mission.world;
    let mut total = moves.done.report(world);
    total.left = total.left.saturating_add(moves.left());
    game.tell(stopped(world, moves.to, total, reason));
}
