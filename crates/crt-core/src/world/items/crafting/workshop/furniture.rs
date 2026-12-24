//! Repair with the tool of a piece of furniture: `use_furn_fake_item` with a
//! `repair_item` action. The plan and the roll are those of the workshop. The
//! energy comes from the grid under the furniture.
use super::{Reach, Task, World};
use crate::{
    crafting::{ItemWork, RecipeCatalog, RepairResult, WorkReport},
    gates,
    work::Words,
    Point,
};
use anyhow::{Context, Result};
use std::collections::BTreeSet;

/// Above this BN's fine detail vision is too poor for the work.
const TOO_DARK: f32 = 4.;

impl World<'_> {
    /// Tell the recipes that the survivor knows. A repair at furniture counts
    /// them for its difficulty. The set stays out of the save.
    pub fn know_recipes(&mut self, known: BTreeSet<String>) {
        if let Some(workshop) = self.items.workshop.as_mut() {
            workshop.known = known;
        }
    }

    /// The recipes that [`World::know_recipes`] told and those recalled.
    pub(in crate::world) fn told_recipes(&self) -> BTreeSet<String> {
        self.items
            .workshop
            .as_ref()
            .map(|w| w.known.union(&w.recalled).cloned().collect())
            .unwrap_or_default()
    }

    fn known_for(&self, recipes: &RecipeCatalog, item: u64) -> BTreeSet<String> {
        let mut known = self
            .items
            .workshop
            .as_ref()
            .map(|w| w.known.clone())
            .unwrap_or_default();
        if let Some(it) = self.instance(item) {
            let base = recipes.repair_base(self.item_id(it.kind));
            known.extend(
                recipes
                    .for_result(base)
                    .filter(|r| self.learned_from_npcs(&r.id))
                    .map(|r| r.id.clone()),
            );
        }
        known
    }

    /// Whether the item is one that this tool could work on now. Charges and
    /// material are not asked here.
    fn repairable_with(&self, recipes: &RecipeCatalog, id: u64, tool: &str) -> bool {
        let Some((_, batch)) = self.items.batch(id) else {
            return false;
        };
        let Some(def) = self.map().catalog().definition_for_item(batch.kind) else {
            return false;
        };
        (batch.damage > 0 || self.next_adjustment(id).is_some())
            && batch.damage <= self.repair_limit(batch.kind)
            && !def.count_by_charges
            && !def.flags.contains("NO_REPAIR")
            && def.kind != "GUN"
            && batch.position.map_or(true, |p| self.can_access_items(p))
            && self.unloaded_for_work(id)
            && self.conjured_seconds(id).is_none()
            && recipes.repairs(def, true).iter().any(|c| c.tool == tool)
    }

    /// The tool and item of each repair that the furniture there offers.
    pub(in crate::world) fn furniture_repairs(&self, at: Point) -> Vec<(String, u64)> {
        let Ok(recipes) = self.map().catalog().recipe_catalog() else {
            return Vec::new();
        };
        if !self.in_wave(gates::ITEMS_FURNITURE_TOOLS) || !self.repair_outcomes() {
            return Vec::new();
        }
        if !self.uses_fake_tools(at) {
            return Vec::new();
        }
        let Some(furniture) = self.map().at(at).and_then(|cell| cell.furniture) else {
            return Vec::new();
        };
        let data = self.map().catalog();
        let mut items: Vec<u64> = self.items.batches().map(|(id, _)| id).collect();
        items.sort_unstable();
        data.furniture_tools()
            .of(&furniture.id)
            .flat_map(|tool| {
                items
                    .iter()
                    .filter(|&&id| self.repairable_with(recipes, id, tool))
                    .map(|&id| (tool.to_owned(), id))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// repair_item_actor::can_use_tool. CRT has no diving.
    fn check_hands(&self, at: Point, tool: &str) -> Result<(), Words> {
        let Some(have) = self.furniture_charges(at, tool) else {
            return Err(tool_gone());
        };
        if self.is_riding() {
            return Err(Words::new("탄 채로는 할 수 없습니다.", "Not while riding."));
        }
        if self.fine_vision() > TOO_DARK {
            return Err(Words::new("너무 어둡습니다.", "Too dark."));
        }
        let data = self.map().catalog();
        let need = data
            .item_kind(tool)
            .and_then(|kind| data.definition_for_item(kind))
            .map_or(0, |def| def.charges_per_use);
        if have < need {
            return Err(Words::new(
                format!("충전량이 부족합니다: {have}/{need}"),
                format!("Not enough charges: {have}/{need}"),
            ));
        }
        Ok(())
    }

    fn furniture_plan(&self, at: Point, tool: &str, item: u64) -> Result<super::Plan, Words> {
        self.check_hands(at, tool)?;
        let refused = || {
            Words::new(
                "이 도구로 고칠 재료나 충전량이 없습니다.",
                "No material or charges for this repair.",
            )
        };
        let recipes = self
            .map()
            .catalog()
            .recipe_catalog()
            .map_err(|_| refused())?;
        if !self.repairable_with(recipes, item, tool) {
            return Err(Words::new(
                "이 도구로 고칠 물건이 아닙니다.",
                "This tool cannot repair that.",
            ));
        }
        let known = self.known_for(recipes, item);
        self.repair_plan_reaching(recipes, item, &known, &Reach::Furniture { at, tool })
            .map_err(|_| refused())
    }

    /// The moves and the chances of a repair, or why it cannot start.
    pub(in crate::world) fn furniture_repair_chance(
        &self,
        at: Point,
        tool: &str,
        item: u64,
    ) -> Result<(u32, u16, u16), Words> {
        let plan = self.furniture_plan(at, tool, item)?;
        let Task::Mend(mend) = plan.task else {
            return Err(tool_gone());
        };
        Ok((plan.total, mend.chance.success, mend.chance.damage))
    }

    /// Roll the repair at the end of its work and pay for it.
    pub(in crate::world) fn furniture_repair(
        &mut self,
        at: Point,
        tool: &str,
        item: u64,
    ) -> Result<Result<RepairResult, Words>> {
        let mut plan = match self.furniture_plan(at, tool, item) {
            Ok(plan) => plan,
            Err(words) => return Ok(Err(words)),
        };
        let Task::Mend(mend) = plan.task else {
            return Ok(Err(tool_gone()));
        };
        let kind = self.instance(item).context("missing repair target")?.kind;
        let mut report = WorkReport {
            action: ItemWork::Repair,
            item,
            kind: self.item_id(kind).to_owned(),
            moves: plan.total,
            produced: Vec::new(),
            consumption: Default::default(),
            completed: true,
            skill: plan.skill,
            practice: 0,
            learned: BTreeSet::new(),
            lesson: None,
            repair: None,
            gun_repair: None,
            recovery: None,
            remaining: None,
        };
        let mut rng = self
            .items
            .workshop
            .as_mut()
            .context("no workshop")?
            .begin_attempt()?;
        self.finish_repair(&mut report, mend, &mut plan.use_items, &mut rng)?;
        Ok(Ok(report.repair.context("repair without result")?))
    }
}

fn tool_gone() -> Words {
    Words::new("도구가 사라졌습니다.", "The tool is gone.")
}
