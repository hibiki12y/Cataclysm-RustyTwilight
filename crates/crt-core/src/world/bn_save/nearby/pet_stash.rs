//! A stash actor points at safe references on the physical top-level items.
//! Resolve them to profile slots here and to live instances during equip.
use super::{BnSave, Catalog, Point, World};
use crate::world::dogs::StashSource;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct NativeStash {
    at: Point,
    credit: i32,
    items: Vec<Pending>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pending {
    slot: usize,
    quantity: u16,
    moves: u32,
}

impl BnSave {
    pub(in crate::world::bn_save) fn validate_native_stash(&self, job: &NativeStash) -> Result<()> {
        let area = self.nearby.as_ref().context("missing BN stash floor")?;
        let player = self
            .position
            .and_then(|p| area.local(p))
            .context("missing BN stash owner")?;
        let actor = area
            .actors
            .states
            .iter()
            .find(|a| a.position == job.at)
            .context("missing BN stash partner")?;
        ensure!(
            self.includes_native_pet_stash_activity()
                && self.pet_play_activity.map_or(true, |a| a.paused)
                && self.spell_study.is_none()
                && player.x.abs_diff(job.at.x).max(player.y.abs_diff(job.at.y)) == 1
                && actor.mood.friendly
                && actor.evolution.is_some_and(|e| e.effect_pet)
                && actor.storage_index.is_some()
                && !job.items.is_empty()
                && job.items.len() <= self.profile.items.len()
                && (-400..=i32::from(u16::MAX)).contains(&job.credit),
            "invalid BN stash partner or progress"
        );
        let mut seen = HashSet::new();
        for entry in &job.items {
            let gear = self
                .profile
                .items
                .get(entry.slot)
                .context("missing BN stash item")?;
            // BN clamps handling at 400 moves. A wielded object or a
            // dependent of removed clothing can be entirely free.
            ensure!(
                seen.insert(entry.slot)
                    && entry.moves <= 400
                    && entry.quantity > 0
                    && gear.count == 1
                    && gear.container.is_none()
                    && gear.contents.is_empty(),
                "invalid BN stash entry"
            );
        }
        Ok(())
    }

    /// Native safe references address physical copies, in BN equip order.
    pub(super) fn physical_slots(&self, p: &Value) -> Result<HashMap<u64, usize>> {
        let worn = p["worn"].as_array().map_or(&[][..], Vec::as_slice);
        let inv = p["inv"].as_array().map_or(&[][..], Vec::as_slice);
        // Active bionic weapons have no corresponding physical gear slot.
        let has_weapon = self.profile.items.len() > worn.len() + inv.len();
        let weapon = has_weapon.then_some(&p["weapon"]);
        let mut slots = HashMap::new();
        for (index, raw) in worn.iter().chain(weapon).chain(inv).enumerate() {
            if let Some(id) = raw.get("id") {
                let id = u64::deserialize(id)?;
                ensure!(
                    id != 0 && slots.insert(id, index).is_none(),
                    "ambiguous BN item id"
                );
            }
        }
        Ok(slots)
    }

    fn decode_stash(&self, p: &Value, data: &Catalog) -> Result<NativeStash> {
        let job = &p["activity"];
        let selected = &job["actor"]["actor_data"];
        let [dx, dy, dz] = <[i32; 3]>::deserialize(&selected["relpos"])?;
        ensure!(
            job["actor"]["actor_type"] == "ACT_STASH"
                && job.get("auto_resume").map_or(true, |v| v == false)
                && [
                    "coords",
                    "coord_set",
                    "targets",
                    "values",
                    "str_values",
                    "monsters",
                    "tools",
                    "assistants_ids"
                ]
                .iter()
                .all(|key| job
                    .get(*key)
                    .map_or(true, |v| v.as_array().is_some_and(Vec::is_empty)))
                && dz == 0
                && dx.unsigned_abs().max(dy.unsigned_abs()) == 1,
            "unexpected BN stash actor"
        );
        let [x, y, z] = <[i32; 3]>::deserialize(&p["abs_pos"])?;
        ensure!(Some([x, y, z]) == self.position, "displaced BN stash owner");
        let at = self
            .nearby
            .as_ref()
            .and_then(|a| a.local([x.checked_add(dx)?, y.checked_add(dy)?, z]))
            .context("distant BN stash partner")?;
        let mut slots = self.physical_slots(p)?;
        let mut items = Vec::new();
        let rows = selected["items"]
            .as_array()
            .context("missing BN stash queue")?;
        ensure!(rows.len() <= slots.len(), "too many BN stash items");
        for row in rows {
            let (id, quantity, moves) = <(u64, u16, u32)>::deserialize(row)?;
            let slot = slots
                .remove(&id)
                .context("missing or repeated BN stash reference")?;
            let gear = self
                .profile
                .items
                .get(slot)
                .context("missing BN stash gear")?;
            let def = data
                .item_definition(&gear.id)
                .context("unknown BN stash item")?;
            let amount = if def.count_by_charges {
                gear.charges.unwrap_or(u32::from(def.default_charges))
            } else {
                1
            };
            ensure!(
                u32::from(quantity) <= amount && !def.flags.contains("NO_DROP"),
                "invalid BN stash quantity"
            );
            items.push(Pending {
                slot,
                quantity,
                moves,
            });
        }
        let result = NativeStash {
            at,
            credit: i32::deserialize(&p["moves"])?,
            items,
        };
        self.validate_native_stash(&result)?;
        Ok(result)
    }

    pub(super) fn read_native_stash(&mut self, body: &Value, preview: &World<'_>) {
        // ACT_STASH is marked no_resume and cannot be resumed from backlog.
        let p = &body["player"];
        if p["activity"]["type"] != "ACT_STASH" {
            return;
        }
        self.pet_stash_activity = self.decode_stash(p, preview.map.catalog()).ok();
        // A source stack may have been unpacked, placed on the ground or
        // otherwise transformed during import. Omit only the optional job.
        if self.pet_stash_activity.is_some() && preview.clone().import_bn_save(self).is_ok() {
            return;
        }
        self.pet_stash_activity = None;
        self.warnings
            .insert("An unsupported BN pet stash activity was omitted.".into());
    }
}

impl World<'_> {
    pub(in crate::world::bn_save) fn bind_native_stash(
        &mut self,
        job: &NativeStash,
        ids: &[u64],
    ) -> Result<()> {
        let items = job.items.iter().map(|p| (ids[p.slot], p.quantity, p.moves));
        self.native_stash = Some(StashSource::bind(self, job.at, job.credit, items)?.into());
        Ok(())
    }
}
