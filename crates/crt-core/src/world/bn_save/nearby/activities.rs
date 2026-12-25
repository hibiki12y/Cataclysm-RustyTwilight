//! Which reader takes each activity of a BN survivor. To import another
//! activity, write its reader and add a row to `ROWS`. An activity that no
//! row takes is named in a warning.

mod craft;
#[cfg(test)]
mod tests;
mod work;
pub(in crate::world::bn_save) use work::{safe_ref, BodyTask, ItemTask, Lying, MultiTask};

use super::{BnSave, Catalog, World};
use anyhow::Result;
use serde_json::Value;
use std::collections::BTreeSet;

pub(in crate::world) use craft::NativeCraft;

/// Where a row stands in the save.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Running,
    /// To be started at the end of a walk.
    Destination,
    /// The index in the queue. BN resumes only the front, 0.
    Queued(usize),
}

/// An activity of the survivor, as BN wrote it.
pub(super) struct Job<'a> {
    /// The whole save: some rows need the player or the bubble origin.
    pub body: &'a Value,
    pub activity: &'a Value,
    pub place: Place,
    pub data: &'a Catalog,
}

/// A reader changes nothing when it fails. The dispatcher then names the activity.
enum Reader {
    /// Needs only the records of the save.
    Records(fn(&mut BnSave, &Job<'_>) -> Result<()>),
    /// Also needs the imported map, before the survivor enters it.
    Map(fn(&mut BnSave, &Job<'_>, &World<'_>) -> Result<()>),
    /// Also needs the survivor with his gear and skills.
    Survivor(fn(&mut BnSave, &Job<'_>, &World<'_>) -> Result<()>),
}

struct Row {
    ids: &'static [&'static str],
    /// Also take the front of the queue if none of `ids` is running.
    paused: bool,
    read: Reader,
}

/// Only the reader of a craft can fail. The others write their own warnings.
static ROWS: &[Row] = &[
    Row {
        ids: &["ACT_CRAFT"],
        paused: true,
        read: Reader::Records(craft::read),
    },
    Row {
        ids: &["ACT_TRAIN"],
        paused: true,
        read: Reader::Records(|save, job| {
            save.read_lesson(&job.body["player"]);
            Ok(())
        }),
    },
    Row {
        ids: &["ACT_PLAY_WITH_PET", "ACT_TRAIN_PET"],
        paused: true,
        read: Reader::Records(|save, job| {
            save.read_native_play(job.body, job.data);
            Ok(())
        }),
    },
    Row {
        ids: &["ACT_MILK", "ACT_SHEAR"],
        paused: false,
        read: Reader::Records(|save, job| {
            save.read_animal_work(&job.body["player"], job.data);
            Ok(())
        }),
    },
    Row {
        ids: &["ACT_STASH"],
        paused: false,
        read: Reader::Map(|save, job, map| {
            save.read_native_stash(job.body, map);
            Ok(())
        }),
    },
    Row {
        ids: &["ACT_STUDY_SPELL"],
        paused: false,
        read: Reader::Survivor(|save, job, world| {
            save.read_spell_study(&job.body["player"], world);
            Ok(())
        }),
    },
    Row {
        ids: &[
            "ACT_READ",
            "ACT_REPAIR_ITEM",
            "ACT_MEND_ITEM",
            "ACT_DISASSEMBLE",
        ],
        paused: true,
        read: Reader::Survivor(work::read_item),
    },
    Row {
        ids: &[
            "ACT_BUTCHER",
            "ACT_BUTCHER_FULL",
            "ACT_FIELD_DRESS",
            "ACT_SKIN",
            "ACT_QUARTER",
            "ACT_DISMEMBER",
        ],
        paused: true,
        read: Reader::Records(work::read_body),
    },
    Row {
        ids: &["ACT_BUILD"],
        paused: true,
        read: Reader::Records(work::read_site),
    },
    Row {
        ids: &[
            "ACT_MULTIPLE_BUTCHER",
            "ACT_MULTIPLE_DISSECT",
            "ACT_MULTIPLE_CHOP_PLANKS",
            "ACT_MULTIPLE_CHOP_TREES",
            "ACT_MULTIPLE_CONSTRUCTION",
            "ACT_MULTIPLE_FARM",
            "ACT_MULTIPLE_MINE",
        ],
        paused: false,
        read: Reader::Records(work::read_multi),
    },
    Row {
        ids: &["ACT_MULTIPLE_FISH"],
        paused: true,
        read: Reader::Records(work::read_multi),
    },
];

/// Rows of the queue that are named one by one. The warnings are part of
/// every checkpoint, whose size is limited.
const MAX_NAMED: usize = 1024;

/// How much of the import exists when the readers run.
#[derive(Clone, Copy)]
pub(super) enum Stage<'a, 'c> {
    Records,
    Map(&'a World<'c>),
    Survivor(&'a World<'c>),
}

/// The activities that have a reader.
pub(super) struct Jobs<'a> {
    claimed: Vec<(&'static Row, Job<'a>)>,
}

impl<'a> Jobs<'a> {
    /// Give each activity to its row. Name those that no row takes.
    pub(super) fn new(body: &'a Value, data: &'a Catalog, warnings: &mut BTreeSet<String>) -> Self {
        Self::with(ROWS, body, data, warnings)
    }

    /// The same with another table, for the tests.
    fn with(
        rows: &'static [Row],
        body: &'a Value,
        data: &'a Catalog,
        warnings: &mut BTreeSet<String>,
    ) -> Self {
        let player = &body["player"];
        let claimed: Vec<_> = rows
            .iter()
            .filter_map(|row| {
                let of_row = |activity: &Value| {
                    activity["type"]
                        .as_str()
                        .is_some_and(|id| row.ids.contains(&id))
                };
                let (running, front) = (&player["activity"], &player["backlog"][0]);
                let (activity, place) = if of_row(running) {
                    (running, Place::Running)
                } else if row.paused && of_row(front) {
                    (front, Place::Queued(0))
                } else {
                    return None;
                };
                let job = Job {
                    body,
                    activity,
                    place,
                    data,
                };
                Some((row, job))
            })
            .collect();
        let unread = activities(player)
            .filter(|(place, _)| claimed.iter().all(|(_, job)| job.place != *place));
        name_all(unread, data, warnings);
        Self { claimed }
    }

    pub(super) fn need_survivor(&self) -> bool {
        self.claimed
            .iter()
            .any(|(row, _)| matches!(row.read, Reader::Survivor(_)))
    }

    /// Run the readers of one stage, in the order of the table.
    pub(super) fn read(&self, save: &mut BnSave, stage: Stage<'_, '_>) {
        for (row, job) in &self.claimed {
            let result = match (&row.read, stage) {
                (Reader::Records(read), Stage::Records) => read(save, job),
                (Reader::Map(read), Stage::Map(world))
                | (Reader::Survivor(read), Stage::Survivor(world)) => read(save, job, world),
                _ => continue,
            };
            if result.is_err() {
                save.warnings
                    .insert(notice(job.activity, job.place, job.data));
            }
        }
    }
}

/// Name every activity of a survivor who comes without his world.
pub(in crate::world::bn_save) fn omitted(player: &Value, data: &Catalog) -> BTreeSet<String> {
    let mut warnings = BTreeSet::new();
    name_all(activities(player), data, &mut warnings);
    warnings
}

/// Every row that is not idle, with its place in the save. A queued row
/// keeps its index, so idle rows count.
fn activities(player: &Value) -> impl Iterator<Item = (Place, &Value)> {
    let queued = player["backlog"].as_array().into_iter().flatten();
    [
        (Place::Running, &player["activity"]),
        (Place::Destination, &player["destination_activity"]),
    ]
    .into_iter()
    .chain(queued.enumerate().map(|(i, row)| (Place::Queued(i), row)))
    .filter(|(_, row)| {
        // BN has already given up a cancelled row; it has no name left.
        row["type"]
            .as_str()
            .is_some_and(|id| id != "ACT_NULL" && id != "ACT_MIGRATION_CANCEL")
    })
}

fn name_all<'a>(
    rows: impl Iterator<Item = (Place, &'a Value)>,
    data: &Catalog,
    warnings: &mut BTreeSet<String>,
) {
    let mut further = 0_usize;
    for (place, activity) in rows {
        if matches!(place, Place::Queued(i) if i >= MAX_NAMED) {
            further += 1;
        } else {
            warnings.insert(notice(activity, place, data));
        }
    }
    if further > 0 {
        warnings.insert(format!(
            "Further suspended BN activities were omitted: {further}."
        ));
    }
}

fn notice(activity: &Value, place: Place, data: &Catalog) -> String {
    let id = activity["type"].as_str();
    // A warning with a control character would refuse the whole save.
    let fits = |name: &&str| {
        !name.trim().is_empty() && name.len() <= 64 && !name.chars().any(char::is_control)
    };
    let name = id
        .and_then(|id| data.activity_verb(id))
        .filter(fits)
        .or_else(|| id.filter(fits))
        .unwrap_or("unnamed activity");
    match place {
        Place::Running => format!("The BN activity in progress was omitted: {name}."),
        Place::Destination => {
            format!("The BN activity planned at a destination was omitted: {name}.")
        }
        Place::Queued(0) => format!("A suspended BN activity was omitted: {name}."),
        // BN can queue the same task twice, and equal warnings would merge.
        Place::Queued(index) => {
            let number = index + 1;
            format!("Suspended BN activity {number} was omitted: {name}.")
        }
    }
}
