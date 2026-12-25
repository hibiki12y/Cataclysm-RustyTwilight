//! Import paused BN work activities (`ACT_READ`, `ACT_REPAIR_ITEM`,
//! `ACT_MEND_ITEM`, `ACT_DISASSEMBLE`, the six butcher activities and
//! `ACT_BUILD`). The import never starts work by itself, pays nothing and
//! creates no products.

use super::{BnSave, Job, World};
use crate::{
    crafting::{GunMaintenance, ItemWork},
    world::{
        gates,
        items::ItemProgress,
        work::{Job as SiteJob, Order, Target, Work, Worker},
    },
};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Safe-reference mask bits from BN `src/safe_reference.h`.
const SAFE_REF_MASK: u64 = 0xC000_0000;

/// A stack index in `Nearby::ground` and an item index inside that stack.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct Lying {
    pub(in crate::world::bn_save) pile: usize,
    pub(in crate::world::bn_save) place: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::world::bn_save) enum Thing {
    Carried(usize),
    Lying(Lying),
}

/// Paused BN item work (reading, repair, mending or one disassembly batch).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct ItemTask {
    thing: Thing,
    action: ItemWork,
    total: u32,
    left: u32,
    /// Batches of a disassembly, 1 for all other work.
    count: u32,
}

impl ItemTask {
    pub(in crate::world::bn_save) fn carried(&self) -> Option<usize> {
        match self.thing {
            Thing::Carried(slot) => Some(slot),
            Thing::Lying(_) => None,
        }
    }

    pub(in crate::world::bn_save) fn lying(&self) -> Option<Lying> {
        match self.thing {
            Thing::Carried(_) => None,
            Thing::Lying(at) => Some(at),
        }
    }

    pub(in crate::world::bn_save) fn progress(&self) -> ItemProgress {
        ItemProgress {
            action: self.action.clone(),
            total: self.total,
            left: self.left,
            count: self.count,
        }
    }
}

/// Paused BN butchery on an imported ground corpse.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct BodyTask {
    body: Lying,
    activity: String,
    total: u32,
    left: u32,
}

impl BodyTask {
    pub(in crate::world::bn_save) fn lying(&self) -> Lying {
        self.body
    }
}

/// Parse a BN safe-reference integer if it is non-zero and has no mask bits.
pub(in crate::world::bn_save) fn safe_ref(raw: &Value) -> Option<u64> {
    let id = raw.as_u64()?;
    (id != 0 && id & SAFE_REF_MASK == 0).then_some(id)
}

fn no_lua_callback(activity: &Value) -> Result<()> {
    if let Some(list) = activity.get("str_values").and_then(Value::as_array) {
        ensure!(
            list.iter()
                .all(|v| !v.as_str().is_some_and(|s| s.starts_with("lua_activity_"))),
            "BN activity has a Lua callback"
        );
    }
    Ok(())
}

fn bounded_i64(value: &Value, low: i64, high: i64) -> Result<u32> {
    let n = i64::deserialize(value)?;
    ensure!((low..=high).contains(&n), "BN activity number out of range");
    Ok(n as u32)
}

fn checked_moves(left: &Value, total: &Value) -> Result<(u32, u32)> {
    let total = bounded_i64(total, 1, i64::from(u32::MAX))?;
    let left = bounded_i64(left, 1, i64::from(total))?;
    Ok((total, left))
}

fn str_list(activity: &Value) -> Vec<&str> {
    activity
        .get("str_values")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

fn resolve_thing(save: &BnSave, job: &Job<'_>, raw: &Value) -> Result<Thing> {
    let id = safe_ref(raw).context("invalid BN safe reference")?;
    let carried = save.physical_slots(&job.body["player"])?;
    if let Some(&slot) = carried.get(&id) {
        return Ok(Thing::Carried(slot));
    }
    let lying = save
        .nearby
        .as_ref()
        .and_then(|area| area.references.get(&id))
        .copied()
        .flatten()
        .context("missing or ambiguous BN activity target")?;
    Ok(Thing::Lying(lying))
}

fn item_type_of(save: &BnSave, thing: Thing) -> Result<&str> {
    match thing {
        Thing::Carried(slot) => save
            .profile
            .items
            .get(slot)
            .map(|g| g.id.as_str())
            .context("missing carried BN target"),
        Thing::Lying(at) => save
            .nearby
            .as_ref()
            .and_then(|area| area.ground.get(at.pile))
            .and_then(|(_, stack)| stack.get(at.place))
            .map(|g| g.id.as_str())
            .context("missing ground BN target"),
    }
}

fn decode_read(save: &BnSave, job: &Job<'_>) -> Result<ItemTask> {
    let act = job.activity;
    ensure!(act["actor"].is_null(), "unexpected ACT_READ actor");
    let targets = act["targets"].as_array().context("missing read targets")?;
    ensure!(targets.len() == 1, "expected one book target");
    let reader = i64::deserialize(&act["position"])?;
    let player_id = i64::deserialize(&job.body["player"]["id"])?;
    ensure!(reader == player_id, "NPC reader is unsupported");
    ensure!(
        !str_list(act).contains(&"martial_art"),
        "martial arts manual reading is unsupported"
    );
    let thing = resolve_thing(save, job, &targets[0])?;
    let book_id = item_type_of(save, thing)?;
    let chapter = job
        .data
        .recipe_catalog()?
        .chapter(book_id)
        .context("book has no reading time")?;
    ensure!(
        chapter.martial_art.is_none(),
        "martial arts manual reading is unsupported"
    );
    let (total, left) = checked_moves(&act["moves_left"], &act["moves_total"])?;
    Ok(ItemTask {
        thing,
        action: ItemWork::Study,
        total,
        left,
        count: 1,
    })
}

fn decode_repair(save: &BnSave, job: &Job<'_>) -> Result<ItemTask> {
    let act = job.activity;
    ensure!(act["actor"].is_null(), "unexpected ACT_REPAIR_ITEM actor");
    let targets = act["targets"]
        .as_array()
        .context("missing repair targets")?;
    ensure!(targets.len() == 2, "expected tool and repair target");
    let values = act["values"].as_array().context("missing repair values")?;
    ensure!(values.len() == 1, "furniture/vehicle repair is unsupported");
    let _mode = bounded_i64(&values[0], 1, 4)?;
    let coords_empty = act
        .get("coords")
        .map_or(true, |v| v.as_array().is_some_and(Vec::is_empty));
    ensure!(coords_empty, "furniture/vehicle repair is unsupported");
    let tool = resolve_thing(save, job, &targets[0])?;
    let thing = resolve_thing(save, job, &targets[1])?;
    let tool_id = item_type_of(save, tool)?;
    let thing_id = item_type_of(save, thing)?;
    let def = job
        .data
        .item_definition(thing_id)
        .context("unknown repair item")?;
    let total = job
        .data
        .recipe_catalog()?
        .repairs(def, true)
        .into_iter()
        .find(|choice| choice.tool == tool_id)
        .map(|choice| choice.actor.moves)
        .context("tool cannot repair this item")?;
    ensure!(total > 0, "invalid repair tool move cost");
    let left = bounded_i64(&act["moves_left"], 1, i64::from(total))?;
    Ok(ItemTask {
        thing,
        action: ItemWork::Repair,
        total,
        left,
        count: 1,
    })
}

fn decode_mend(save: &BnSave, job: &Job<'_>) -> Result<ItemTask> {
    let act = job.activity;
    ensure!(act["actor"].is_null(), "unexpected ACT_MEND_ITEM actor");
    let targets = act["targets"].as_array().context("missing mend targets")?;
    ensure!(targets.len() == 1, "expected one mend target");
    let strings = str_list(act);
    let method_id = strings.first().copied().context("missing mend method")?;
    let recipes = job.data.recipe_catalog()?;
    let method: GunMaintenance = serde_json::from_value(Value::String(method_id.to_owned()))
        .ok()
        .filter(|m| !matches!(m, GunMaintenance::Other { .. }))
        .or_else(|| {
            let fault = act.get("name")?.as_str()?.to_owned();
            (!fault.is_empty()).then(|| GunMaintenance::Other {
                fault,
                method: method_id.to_owned(),
            })
        })
        .context("unsupported mend method")?;
    ensure!(
        recipes.gun_service(&method).is_some() || recipes.fault_method(&method).is_some(),
        "unsupported mend method"
    );
    let thing = resolve_thing(save, job, &targets[0])?;
    let (total, left) = checked_moves(&act["moves_left"], &act["moves_total"])?;
    Ok(ItemTask {
        thing,
        action: ItemWork::Maintain(method),
        total,
        left,
        count: 1,
    })
}

fn decode_disassemble(save: &BnSave, job: &Job<'_>) -> Result<ItemTask> {
    let act = job.activity;
    if matches!(job.place, super::Place::Queued(_)) {
        let auto = act
            .get("auto_resume")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        ensure!(auto, "queued disassembly without auto_resume");
    }
    let actor = &act["actor"];
    ensure!(
        actor["actor_type"] == "ACT_DISASSEMBLE",
        "unexpected disassemble actor"
    );
    let data = &actor["actor_data"];
    let targets = data["targets"]
        .as_array()
        .context("missing disassemble targets")?;
    let progress_targets = data["progress"]["targets"]
        .as_array()
        .context("missing disassemble progress")?;
    ensure!(
        !targets.is_empty() && targets.len() == progress_targets.len(),
        "mismatched disassemble targets"
    );
    let first = targets[0]
        .as_array()
        .filter(|pair| pair.len() == 2)
        .context("invalid disassemble target entry")?;
    let thing = resolve_thing(save, job, &first[0])?;
    let count = bounded_i64(&first[1], 1, i64::from(u32::MAX))?;
    let progress = &progress_targets[0];
    let (total, left) = checked_moves(&progress["moves_left"], &progress["moves_total"])?;
    Ok(ItemTask {
        thing,
        action: ItemWork::Dismantle,
        total,
        left,
        count,
    })
}

pub(super) fn read_item(save: &mut BnSave, job: &Job<'_>, _preview: &World<'_>) -> Result<()> {
    if !save.in_wave(gates::B_ACTIVITY_WORK) {
        return Ok(());
    }
    no_lua_callback(job.activity)?;
    let kind = job.activity["type"].as_str().context("missing type")?;
    let task = match kind {
        "ACT_READ" => decode_read(save, job)?,
        "ACT_REPAIR_ITEM" => decode_repair(save, job)?,
        "ACT_MEND_ITEM" => decode_mend(save, job)?,
        "ACT_DISASSEMBLE" => decode_disassemble(save, job)?,
        _ => bail!("unexpected item activity {kind}"),
    };
    let mut next = save.clone();
    next.item_task = Some(task);
    next.validate()?;
    next.build_nearby(job.data)?.import_bn_save(&next)?;
    *save = next;
    Ok(())
}

pub(super) fn read_body(save: &mut BnSave, job: &Job<'_>) -> Result<()> {
    if !save.in_wave(gates::B_ACTIVITY_WORK) {
        return Ok(());
    }
    no_lua_callback(job.activity)?;
    let act = job.activity;
    ensure!(act["actor"].is_null(), "unexpected butcher actor");
    let activity = act["type"]
        .as_str()
        .context("missing butcher activity")?
        .to_owned();
    let (site_job, _) = SiteJob::of_activity(&activity).context("unknown butcher activity")?;
    ensure!(
        save.in_wave(site_job.wave),
        "butcher methods are not enabled"
    );
    let index = bounded_i64(&act["index"], 0, i64::from(u32::MAX))?;
    ensure!(index == 0, "butchery has not selected its body yet");
    let targets = act["targets"]
        .as_array()
        .filter(|t| !t.is_empty())
        .context("missing butcher target")?;
    let Thing::Lying(body) = resolve_thing(save, job, targets.last().expect("non-empty"))? else {
        bail!("butcher target is not on the ground");
    };
    let (total, left) = checked_moves(&act["moves_left"], &act["moves_total"])?;
    let mut next = save.clone();
    next.body_task = Some(BodyTask {
        body,
        activity,
        total,
        left,
    });
    next.validate_tasks()?;
    *save = next;
    Ok(())
}

/// In-progress BN `ACT_MULTIPLE_*` zone chore. BN stores no target state and
/// re-scans nearby zones on resume.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct MultiTask {
    job: String,
}

fn multi_job_id(activity: &str) -> Option<&'static str> {
    match activity {
        "ACT_MULTIPLE_BUTCHER" => Some("multi_butcher"),
        "ACT_MULTIPLE_DISSECT" => Some("multi_dissect"),
        "ACT_MULTIPLE_CHOP_PLANKS" => Some("multi_chop_planks"),
        "ACT_MULTIPLE_CHOP_TREES" => Some("multi_chop_trees"),
        "ACT_MULTIPLE_CONSTRUCTION" => Some("build_blueprint"),
        "ACT_MULTIPLE_FARM" => Some("farm_plots"),
        "ACT_MULTIPLE_FISH" => Some("multi_fish"),
        "ACT_MULTIPLE_MINE" => Some("multi_mine"),
        _ => None,
    }
}

pub(super) fn read_multi(save: &mut BnSave, job: &Job<'_>) -> Result<()> {
    if !save.in_wave(gates::B_ACTIVITY_WORK) {
        return Ok(());
    }
    no_lua_callback(job.activity)?;
    let act = job.activity;
    ensure!(act["actor"].is_null(), "unexpected multi activity actor");
    let kind = act["type"]
        .as_str()
        .context("missing multi activity type")?;
    let job_id = multi_job_id(kind).context("unknown multi activity")?;
    let site_job = SiteJob::named(job_id).context("missing multi job")?;
    if !save.in_wave(site_job.wave) {
        return Ok(());
    }
    if job_id == "multi_dissect" && !save.in_wave(gates::ITEMS_DISSECTION) {
        return Ok(());
    }
    let mut next = save.clone();
    next.multi_task = Some(MultiTask {
        job: job_id.to_owned(),
    });
    next.validate_tasks()?;
    *save = next;
    Ok(())
}

pub(super) fn read_site(save: &mut BnSave, job: &Job<'_>) -> Result<()> {
    if !save.in_wave(gates::B_ACTIVITY_WORK) {
        return Ok(());
    }
    no_lua_callback(job.activity)?;
    let actor = &job.activity["actor"];
    ensure!(actor["actor_type"] == "ACT_BUILD", "unexpected build actor");
    let target = <[i32; 3]>::deserialize(&actor["actor_data"]["target"])?;
    ensure!(
        save.unfinished_at(target)
            .is_some_and(|site| site.plan.is_some()),
        "unfinished construction site has no CRT plan"
    );
    Ok(())
}

impl BnSave {
    pub(in crate::world::bn_save) fn validate_tasks(&self) -> Result<()> {
        if let Some(task) = &self.item_task {
            ensure!(
                self.in_wave(gates::B_ACTIVITY_WORK)
                    && self.nearby.is_some()
                    && task.total > 0
                    && (1..=task.total).contains(&task.left)
                    && task.count >= 1
                    && (task.count == 1 || task.action == ItemWork::Dismantle),
                "invalid BN item work task"
            );
            match task.thing {
                Thing::Carried(slot) => {
                    ensure!(
                        slot < self.profile.items.len(),
                        "carried BN work slot out of range"
                    );
                }
                Thing::Lying(at) => {
                    ensure!(
                        self.nearby
                            .as_ref()
                            .and_then(|area| area.ground.get(at.pile))
                            .and_then(|(_, stack)| stack.get(at.place))
                            .is_some(),
                        "ground BN work target out of range"
                    );
                }
            }
        }
        if let Some(task) = &self.body_task {
            ensure!(
                self.in_wave(gates::B_ACTIVITY_WORK)
                    && task.total > 0
                    && (1..=task.total).contains(&task.left)
                    && matches!(
                        task.activity.as_str(),
                        "ACT_BUTCHER"
                            | "ACT_BUTCHER_FULL"
                            | "ACT_FIELD_DRESS"
                            | "ACT_SKIN"
                            | "ACT_QUARTER"
                            | "ACT_DISMEMBER"
                    ),
                "invalid BN body work task"
            );
            let gear = self
                .nearby
                .as_ref()
                .and_then(|area| area.ground.get(task.body.pile))
                .and_then(|(_, stack)| stack.get(task.body.place))
                .context("ground BN corpse out of range")?;
            let native = gear.native.as_ref().context("BN target is not a corpse")?;
            ensure!(
                native.corpse.is_some() && gear.mission_uid.is_none(),
                "BN target is not a butcherable corpse"
            );
        }
        if let Some(task) = &self.multi_task {
            let site_job = SiteJob::named(&task.job).context("unknown BN multi job")?;
            ensure!(
                self.in_wave(gates::B_ACTIVITY_WORK)
                    && self.in_wave(site_job.wave)
                    && (task.job != "multi_dissect" || self.in_wave(gates::ITEMS_DISSECTION))
                    && matches!(
                        task.job.as_str(),
                        "multi_butcher"
                            | "multi_dissect"
                            | "multi_chop_planks"
                            | "multi_chop_trees"
                            | "build_blueprint"
                            | "farm_plots"
                            | "multi_fish"
                            | "multi_mine"
                    ),
                "invalid BN multi activity task"
            );
        }
        Ok(())
    }
}

impl World<'_> {
    pub(in crate::world::bn_save) fn bind_multi_work(&mut self, task: &MultiTask) -> Result<()> {
        if self.current_work().is_some() {
            return Ok(());
        }
        let Some(job) = SiteJob::named(&task.job) else {
            return Ok(());
        };
        if !self.in_wave(job.wave)
            || (task.job == "multi_dissect" && !self.in_wave(gates::ITEMS_DISSECTION))
        {
            return Ok(());
        }
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Here,
            pick: String::new(),
            tool: None,
            answer: Default::default(),
        };
        if (job.choices)(self, Worker::Survivor, &order.target).is_empty() {
            return Ok(());
        }
        let Ok(plan) = (job.plan)(self, &order) else {
            return Ok(());
        };
        let mut trial = self.clone();
        let mut work = Work::new(&trial, job, order, &plan);
        if (job.start)(&mut trial, &mut work).is_err() {
            return Ok(());
        }
        if (job.check)(&trial, &work).is_ok() {
            *self = trial;
            self.set_imported_work(work);
        }
        Ok(())
    }
    pub(in crate::world::bn_save) fn bind_body_work(&mut self, task: &BodyTask) -> Result<()> {
        let slot = self.items.imported_targets.slot.take();
        let Some(slot) = slot else {
            return Ok(());
        };
        let (job, _) = SiteJob::of_activity(&task.activity).context("unknown butcher activity")?;
        let total = self.planned_moves(slot, job)?;
        let left = (u64::from(total) * u64::from(task.left)).div_ceil(u64::from(task.total));
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Corpse(slot),
            pick: self
                .reachable_body(slot)
                .map(|c| c.died_at.to_string())
                .unwrap_or_default(),
            tool: None,
            answer: Default::default(),
        };
        if let Some(mut work) = Work::imported(self, job, order, i64::from(total), left as i64) {
            work.notes = self.butchery_notes(slot)?;
            self.set_imported_work(work);
        }
        Ok(())
    }
}
