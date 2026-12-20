//! ACT_MILK and ACT_SHEAR store absolute map-square coordinates. The
//! latter also retains a safe reference to one particular pair of shears.
use super::{BnSave, Catalog, Point, World};
use crate::{world::mounts::Work, AnimalProduct, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct NativeWork {
    at: Point,
    product: AnimalProduct,
    total: u32,
    remaining: u32,
    temporary_tie: bool,
    tool: Option<usize>,
}

impl BnSave {
    pub(in crate::world::bn_save) fn validate_native_work(&self, task: &NativeWork) -> Result<()> {
        let floor = self.nearby.as_ref().context("missing livestock floor")?;
        let p = self
            .position
            .and_then(|at| floor.local(at))
            .context("missing animal keeper")?;
        let m = floor
            .actors
            .states
            .iter()
            .find(|m| m.position == task.at)
            .context("missing BN livestock")?;
        ensure!(
            self.native_companions
                && self.pet_stash_activity.is_none()
                && self.spell_study.is_none()
                && self.pet_play_activity.map_or(true, |job| job.paused)
                && p.x.abs_diff(task.at.x).max(p.y.abs_diff(task.at.y)) == 1
                && m.mood.friendly
                && m.evolution.is_some_and(|e| e.effect_pet)
                && task.temporary_tie != m.tied
                && task.total % (60 * MOVES_PER_TURN) == 0
                && task.remaining <= task.total
                // BN divides portions by two before converting minutes to
                // moves. A final single portion still needs a destination.
                && (task.remaining > 0
                    || task.total == 0
                        && task.product == AnimalProduct::Milk
                        && m.dairy.is_some_and(|u| u.charges == 1))
                && match task.product {
                    AnimalProduct::Milk =>
                        task.tool.is_none() && m.dairy.is_some_and(|u| u.charges > 0),
                    AnimalProduct::Wool =>
                        m.sheared.is_none()
                            && task
                                .tool
                                .and_then(|i| self.profile.items.get(i))
                                .is_some_and(|g| g.count == 1
                                    && g.contents.is_empty()
                                    && g.container.is_none()),
                },
            "invalid BN animal activity"
        );
        Ok(())
    }

    fn decode_animal_work(
        &self,
        p: &Value,
        data: &Catalog,
        product: AnimalProduct,
    ) -> Result<NativeWork> {
        let raw = &p["activity"];
        ensure!(
            raw["actor"].is_null()
                && raw.get("auto_resume").map_or(true, |v| v == false)
                && ["coord_set", "tools", "values", "monsters", "assistants_ids"]
                    .iter()
                    .all(|key| raw
                        .get(*key)
                        .map_or(true, |v| v.as_array().is_some_and(Vec::is_empty))),
            "unsupported BN animal activity parameters"
        );
        let [location] = <[[i32; 3]; 1]>::deserialize(&raw["coords"])?;
        let floor = self.nearby.as_ref().context("no BN animal floor")?;
        let at = floor.local(location).context("animal outside BN floor")?;
        let m = floor
            .actors
            .states
            .iter()
            .find(|m| m.position == at)
            .context("missing BN animal")?;
        let def = floor
            .actors
            .monsters
            .iter()
            .find(|(p, _, _)| *p == at)
            .and_then(|(_, id, _)| data.monster_definition(id))
            .context("unknown livestock")?;
        let strings = raw
            .get("str_values")
            .map(Vec::<String>::deserialize)
            .transpose()?
            .unwrap_or_default();
        ensure!(
            strings.is_empty() || strings == ["temp_tie"],
            "unexpected animal tie"
        );
        let temporary_tie = !strings.is_empty();
        ensure!(m.tied || temporary_tie, "missing manual tie");
        let targets = raw
            .get("targets")
            .map(Vec::<u64>::deserialize)
            .transpose()?
            .unwrap_or_default();
        let total = u32::deserialize(&raw["moves_total"])?;
        let minutes = total / (60 * MOVES_PER_TURN);
        let tool = match product {
            AnimalProduct::Milk => {
                let (id, capacity) = def.milk_source().context("animal not milkable")?;
                ensure!(
                    targets.is_empty()
                        && minutes <= (u32::from(capacity) * 13).div_ceil(10) / 2
                        && data
                            .item_definition(id)
                            .is_some_and(|d| d.liquid && d.count_by_charges),
                    "invalid BN milk source"
                );
                None
            }
            AnimalProduct::Wool => {
                ensure!(
                    def.flags.contains("SHEARABLE") && targets.len() == 1,
                    "invalid BN shearing target"
                );
                let slot = *self
                    .physical_slots(p)?
                    .get(&targets[0])
                    .context("unresolved BN shears")?;
                let gear = self.profile.items.get(slot).context("missing shears")?;
                let d = data
                    .item_definition(&gear.id)
                    .context("unknown BN shears")?;
                ensure!(
                    d.shear_quality > 0
                        && minutes == 30 / u32::from(d.shear_quality)
                        && (d.tool_capacity == 0 || gear.charges.unwrap_or(0) >= d.charges_per_use),
                    "unusable BN shears"
                );
                Some(slot)
            }
        };
        Ok(NativeWork {
            at,
            product,
            total,
            remaining: u32::deserialize(&raw["moves_left"])?,
            temporary_tie,
            tool,
        })
    }

    pub(super) fn read_animal_work(&mut self, p: &Value, data: &Catalog) {
        let product = match p["activity"]["type"].as_str() {
            Some("ACT_MILK") => AnimalProduct::Milk,
            Some("ACT_SHEAR") => AnimalProduct::Wool,
            _ => return,
        };
        if let Ok(task) = self.decode_animal_work(p, data, product) {
            // The temporary effect belongs to the current activity, not
            // the permanent leash. Retain any actual rope independently.
            let original_tie = self
                .nearby
                .as_mut()
                .and_then(|f| f.actors.states.iter_mut().find(|m| m.position == task.at))
                .filter(|_| task.temporary_tie)
                .map(|m| std::mem::take(&mut m.tied));
            if self.validate_native_work(&task).is_ok() {
                self.animal_work = Some(task);
                return;
            }
            if let Some(original) = original_tie {
                if let Some(m) = self
                    .nearby
                    .as_mut()
                    .and_then(|f| f.actors.states.iter_mut().find(|m| m.position == task.at))
                {
                    m.tied = original;
                }
            }
        }
        self.warnings
            .insert("An unsupported BN milking or shearing activity was omitted.".into());
    }
}

impl World<'_> {
    pub(in crate::world::bn_save) fn bind_native_work(
        &mut self,
        task: &NativeWork,
        ids: &[u64],
    ) -> Result<()> {
        let actor = self
            .zombies
            .iter()
            .find(|m| m.position == task.at && m.leash_pet())
            .context("missing BN livestock partner")?;
        let tool = task
            .tool
            .map(|i| ids.get(i).copied().context("missing BN shears id"))
            .transpose()?;
        ensure!(
            tool.map_or(true, |id| self
                .instance(id)
                .is_some_and(|it| it.position.is_none())),
            "BN shears were not carried"
        );
        self.animal_work = Some(Work {
            imported: true,
            at: task.at,
            slot: actor.spawn_index,
            product: task.product,
            total: task.total,
            remaining: task.remaining,
            temporary_tie: task.temporary_tie,
            tool,
            vessel: None,
        });
        Ok(())
    }
}
