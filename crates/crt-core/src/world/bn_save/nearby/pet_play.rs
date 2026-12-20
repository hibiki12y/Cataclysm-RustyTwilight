//! A BN pet activity refers to coordinates inside the original reality
//! bubble. Resolve them once to the actual actor on the imported floor.
use super::{BnSave, Catalog, SUB};
use crate::world::dogs::NativePlay;
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

impl BnSave {
    pub(in crate::world::bn_save) fn validate_native_play(&self, play: NativePlay) -> Result<()> {
        let a = self.nearby.as_ref().context("missing BN pet floor")?;
        let actor = a
            .actors
            .states
            .iter()
            .find(|m| m.position == play.at)
            .context("missing BN play partner")?;
        ensure!(
            self.includes_native_pet_play()
                && actor.mood.friendly
                && actor.evolution.is_some_and(|e| e.effect_pet)
                && play.valid(),
            "invalid BN pet play session"
        );
        Ok(())
    }

    pub(super) fn read_native_play(&mut self, body: &Value, data: &Catalog) {
        let p = &body["player"];
        let active = &p["activity"];
        let paused = active["type"] != "ACT_PLAY_WITH_PET";
        let job = if paused { &p["backlog"][0] } else { active };
        if job["type"] != "ACT_PLAY_WITH_PET" {
            return;
        }
        let read = || -> Result<NativePlay> {
            let refs = job["monsters"].as_array().context("missing play partner")?;
            let first = refs.first().context("empty play partners")?;
            // Reassigning a paused activity appends the same weak reference.
            ensure!(
                refs.len() <= 128
                    && refs.iter().all(|r| r == first)
                    && job["str_values"]
                        .as_array()
                        .is_some_and(|v| v.len() == refs.len()
                            && v.iter().all(|s| s.as_str().is_some_and(|s| !s.is_empty())))
                    && job["actor"].is_null()
                    && job.get("auto_resume").map_or(true, |b| b == false)
                    && [
                        "targets",
                        "coords",
                        "coord_set",
                        "tools",
                        "values",
                        "assistants_ids"
                    ]
                    .iter()
                    .all(|k| job
                        .get(*k)
                        .map_or(true, |v| v.as_array().is_some_and(Vec::is_empty))),
                "invalid BN play partner"
            );
            let [x, y, z] = <[i32; 3]>::deserialize(&first["monster_at"])?;
            let coordinate = |key: &str, v: i32| -> Result<i32> {
                i32::deserialize(&body[key])?
                    .checked_mul(i32::from(SUB))
                    .and_then(|n| n.checked_add(v))
                    .context("invalid BN bubble coordinate")
            };
            let a = self.nearby.as_ref().context("missing BN floor")?;
            let at = a
                .local([coordinate("levx", x)?, coordinate("levy", y)?, z])
                .context("distant BN play partner")?;
            let playable = a
                .actors
                .monsters
                .iter()
                .find(|(p, _, _)| *p == at)
                .and_then(|(_, id, _)| data.monster_definition(id))
                .is_some_and(|d| d.flags.contains("CANPLAY"));
            ensure!(playable, "animal cannot play");
            let play = NativePlay {
                at,
                total: u32::deserialize(&job["moves_total"])?,
                remaining: u32::deserialize(&job["moves_left"])?,
                paused,
            };
            self.validate_native_play(play)?;
            Ok(play)
        };
        match read() {
            Ok(job) => self.pet_play_activity = Some(job),
            Err(_) => {
                self.warnings
                    .insert("An unsupported BN pet play activity was omitted.".into());
            }
        }
    }
}
