//! Reconstruct transformed actors from the regenerated zone. The save
//! supplies no replacement monster stats or replacement loot tables.

use super::{ensure, Context, Lifecycle, Result, World, DAY, REVIVAL};
use std::collections::BTreeSet;

impl World<'_> {
    pub(in crate::world) fn restore_lifecycle<'b>(
        &mut self,
        saved: Option<&Lifecycle>,
        zones: impl Iterator<Item = &'b str>,
    ) -> Result<u64> {
        ensure!(
            self.lifecycle.as_ref().map(|s| s.rules) == saved.map(|s| s.rules),
            "monster lifecycle rules changed"
        );
        let Some(saved) = saved else { return Ok(0) };
        ensure!(
            saved.zones.keys().map(String::as_str).eq(zones),
            "invalid lifecycle zones"
        );
        let seed = self.lifecycle.as_ref().expect("enabled").seed;
        let revivals = saved
            .zones
            .values()
            .flat_map(|z| z.changed.values())
            .map(|f| u64::from(f.revivals))
            .sum();
        self.lifecycle = Some(Lifecycle {
            seed,
            ..saved.clone()
        });
        Ok(revivals)
    }

    pub(in crate::world) fn restore_population(
        &self,
        id: &str,
        initial: &mut World<'_>,
        now: u64,
        live: impl Iterator<Item = usize>,
    ) -> Result<()> {
        let Some(s) = &self.lifecycle else {
            return Ok(());
        };
        let z = s.zones.get(id).context("missing population")?;
        ensure!(
            z.arrived <= now && (id != "valley" || z.arrived == 0),
            "invalid arrival time"
        );
        let present: BTreeSet<_> = live.collect();
        for (slot, actor) in initial.zombies.iter_mut().enumerate() {
            // A lab reader removes its turrets without a kill or a corpse.
            // The settlement record was checked against this generated zone.
            if self.is_retired(id, slot) || self.rescued_slot(id) == Some(slot) {
                ensure!(
                    !present.contains(&slot) && !z.changed.contains_key(&slot),
                    "invalid history for an evacuated creature or deactivated turret"
                );
                continue;
            }
            let Some(f) = z.changed.get(&slot) else {
                ensure!(present.contains(&slot), "missing monster history");
                continue;
            };
            ensure!(
                f.dead != present.contains(&slot)
                    && (f.dead || f.remains.is_none())
                    && (f.dead || f.evolved || f.revivals > 0),
                "inconsistent mortality"
            );
            if f.evolved {
                let (days, def) = initial
                    .map
                    .catalog()
                    .growth(actor.kind.id(), s.seed, id, slot)
                    .context("missing upgrade")?;
                ensure!(days <= (now - z.arrived) / DAY, "premature evolution");
                actor.transform(def);
            }
            let def = initial.map.catalog().monster_definition(actor.kind.id());
            let revives = def.is_some_and(|d| d.flags.contains("REVIVES"));
            if f.revivals > 0 {
                ensure!(
                    (revives || f.evolved) && u64::from(f.revivals) <= (now - z.arrived) / REVIVAL,
                    "invalid revival history"
                );
                let def = def.context("unknown revived monster")?;
                actor.transform(def);
                actor.loot.clear();
            }
            if let Some(c) = &f.remains {
                ensure!(
                    c.slot == slot
                        && c.monster == actor.kind.id()
                        && initial.map.at(c.position).is_some()
                        && c.died_at >= z.arrived
                        && c.died_at <= now
                        && !def.is_some_and(|d| d.flags.contains("NO_CORPSE")),
                    "invalid corpse"
                );
                let deadline = if revives && !c.pulped {
                    c.died_at.checked_add(REVIVAL)
                } else {
                    None
                };
                ensure!(c.revive_at == deadline, "invalid revival deadline");
            }
        }
        ensure!(
            z.changed.keys().all(|&slot| slot < initial.zombies.len()),
            "unknown dead monster slot"
        );
        Ok(())
    }
}
