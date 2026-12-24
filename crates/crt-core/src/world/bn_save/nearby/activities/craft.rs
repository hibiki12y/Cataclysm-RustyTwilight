//! ACT_CRAFT: which unfinished item the survivor was working on. The item
//! itself holds the work. Only its place is kept here.
use super::{BnSave, Job, Place};
use crate::{
    character::{StartingItem, UnfinishedCraft},
    world::gates,
    Point,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where the item lies that the survivor was working on.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub(in crate::world) enum NativeCraft {
    /// Index in the profile.
    Carried { slot: usize },
    /// Index in the stack of a square of the current area.
    Ground { at: Point, index: usize },
}

fn work(item: &StartingItem) -> Option<&UnfinishedCraft> {
    item.native.as_ref()?.craft.as_deref()
}

fn adjacent(a: Point, b: Point) -> bool {
    a.x.abs_diff(b.x) <= 1 && a.y.abs_diff(b.y) <= 1
}

/// A craft that was interrupted goes on by itself only with `auto_resume`,
/// once nothing but the pause for breath is in front of it.
fn goes_on(player: &Value, activity: &Value, place: Place) -> bool {
    let current = player["activity"]["type"].as_str();
    place == Place::Running
        || activity["auto_resume"] == true
            && matches!(current, None | Some("ACT_NULL" | "ACT_WAIT_STAMINA"))
}

impl BnSave {
    fn survivor_square(&self) -> Option<Point> {
        self.nearby.as_ref()?.local(self.position?)
    }

    fn floor_stack(&self, at: Point) -> impl Iterator<Item = &StartingItem> {
        let ground = self.nearby.iter().flat_map(|area| &area.ground);
        ground
            .filter(move |(p, _)| *p == at)
            .flat_map(|(_, items)| items)
    }

    fn craft_at(&self, place: NativeCraft) -> Option<&UnfinishedCraft> {
        let item = match place {
            NativeCraft::Carried { slot } => self.profile.items.get(slot),
            NativeCraft::Ground { at, index } => self.floor_stack(at).nth(index),
        };
        work(item?)
    }

    /// The unfinished item that the survivor was working on.
    pub fn running_craft(&self) -> Option<&UnfinishedCraft> {
        self.craft_at(self.craft?)
    }

    /// The first carried craft of the recipe in the order of BN: the weapon,
    /// the worn items, the pack. The profile holds the worn items first.
    fn carried_craft(&self, player: &Value, recipe: &str) -> Option<NativeCraft> {
        let count = |key| player[key].as_array().map_or(0, Vec::len);
        let (worn, total) = (count("worn"), self.profile.items.len());
        let weapon = (total > worn + count("inv")).then_some(worn);
        let order = weapon
            .into_iter()
            .chain((0..total).filter(|&slot| Some(slot) != weapon));
        order
            .map(|slot| NativeCraft::Carried { slot })
            .find(|&place| self.craft_at(place).is_some_and(|c| c.recipe == recipe))
    }

    /// A craft of the recipe on the survivor's square, or with `around` also
    /// next to it. The one with the progress of the activity comes first.
    fn floor_craft(&self, recipe: &str, counter: u64, around: bool) -> Option<NativeCraft> {
        let own = self.survivor_square()?;
        let mut squares = vec![own];
        if around {
            let near = |n: u16| n.saturating_sub(1)..=n.saturating_add(1);
            squares.extend(
                near(own.y)
                    .flat_map(|y| near(own.x).map(move |x| Point { x, y }))
                    .filter(|&p| p != own),
            );
        }
        let found: Vec<_> = squares
            .into_iter()
            .flat_map(|at| {
                let stack = self.floor_stack(at).enumerate();
                stack.filter_map(move |(index, item)| {
                    let craft = work(item).filter(|c| c.recipe == recipe)?;
                    Some((NativeCraft::Ground { at, index }, craft.counter))
                })
            })
            .collect();
        let same = found.iter().find(|(_, c)| u64::from(*c) == counter);
        same.or(found.first()).map(|&(place, _)| place)
    }

    /// craft_activity_actor::find_in_progress_craft. BN follows its reference
    /// to any place. CRT has the numbers of carried items only, so a named
    /// item that is not carried is looked for on the floor in reach.
    fn find_craft(&self, job: &Job<'_>, recipe: &str) -> Option<NativeCraft> {
        let player = &job.body["player"];
        let target = &job.activity["targets"][0];
        let named = target.as_u64().is_some_and(|n| n > 0);
        let counter = &job.activity["actor"]["actor_data"]["craft_counter"];
        let counter = counter.as_u64().unwrap_or(u64::MAX);
        if let Some(id) = target.as_u64().filter(|&n| n > 0) {
            let slot = self.physical_slots(player).ok().and_then(|s| {
                s.get(&id)
                    .copied()
                    .map(|slot| NativeCraft::Carried { slot })
            });
            let same = |&p: &NativeCraft| self.craft_at(p).is_some_and(|c| c.recipe == recipe);
            if let Some(place) = slot.filter(same) {
                return Some(place);
            }
        }
        let floor = || self.floor_craft(recipe, counter, named);
        if named {
            floor().or_else(|| self.carried_craft(player, recipe))
        } else {
            self.carried_craft(player, recipe).or_else(floor)
        }
    }

    pub(in crate::world::bn_save) fn validate_native_craft(
        &self,
        place: NativeCraft,
    ) -> Result<()> {
        let in_reach = match place {
            NativeCraft::Carried { .. } => true,
            NativeCraft::Ground { at, .. } => {
                self.survivor_square().is_some_and(|own| adjacent(own, at))
            }
        };
        ensure!(
            self.in_wave(gates::B_CRAFT_IN_PROGRESS_IMPORT)
                && self.has_world()
                // Both can only be the current activity.
                && self.spell_study.is_none()
                && in_reach
                && self.craft_at(place).is_some(),
            "invalid imported BN craft"
        );
        Ok(())
    }
}

pub(super) fn read(save: &mut BnSave, job: &Job<'_>) -> Result<()> {
    let recipe = job.activity["actor"]["actor_data"]["recipe"]
        .as_str()
        .filter(|id| !id.is_empty())
        .context("missing BN craft recipe")?;
    let place = save
        .find_craft(job, recipe)
        .context("missing BN unfinished item")?;
    if goes_on(&job.body["player"], job.activity, job.place) {
        save.craft = Some(place);
    }
    Ok(())
}
