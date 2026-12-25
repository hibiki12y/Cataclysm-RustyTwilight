//! Charged flesh and bones go through the usual physical product path.

use super::{distance, ensure, Context, Corpse, Result, SlotRange, World, MOVES_PER_TURN};
use crate::crafting::RecipeCatalog;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ButcheryReport {
    pub moves: u32,
    pub completed: bool,
    pub produced: Vec<u64>,
    /// An unskilled cut left nothing but a mess.
    pub ruined: bool,
    /// The work weighed on the survivor's mind.
    pub mourned: bool,
    /// Harvest entries that came to nothing.
    pub failed: Vec<String>,
}

impl World<'_> {
    pub(in crate::world) fn reachable_body(&self, slot: usize) -> Result<&Corpse> {
        self.corpses()
            .find(|c| {
                c.slot == slot
                    && distance(c.position, self.player) <= 1
                    && self.can_access_items(c.position)
            })
            .context("unreachable corpse")
    }

    pub(in crate::world) fn body_mut(&mut self, slot: usize) -> Result<&mut Option<Corpse>> {
        let id = self.zones.active.as_deref().unwrap_or("valley");
        self.lifecycle
            .as_mut()
            .and_then(|s| s.zones.get_mut(id))
            .and_then(|z| {
                let z = std::sync::Arc::make_mut(z);
                match SlotRange::of(slot) {
                    SlotRange::Bodies => z.imported_remains(slot),
                    _ => z.changed.get_mut(&slot).map(|fate| &mut fate.remains),
                }
            })
            .context("unknown body")
    }

    pub fn pulp_corpse(&mut self, slot: usize) -> Result<()> {
        ensure!(
            self.hp > 0 && !self.reachable_body(slot)?.pulped,
            "cannot pulp this corpse"
        );
        let yields = self.yields_enabled();
        let body = self.body_mut(slot)?.as_mut().expect("body");
        body.smash(yields);
        self.reset_aim();
        self.advance_time(self.elapsed_cost(self.attack_cost()))
    }

    /// Process a reachable body with a carried BUTCHER tool. The final yield
    /// uses monster mass, harvest ratios, physical item weights and skill.
    pub fn butcher(
        &mut self,
        slot: usize,
        survival: u8,
        recipes: &RecipeCatalog,
    ) -> Result<ButcheryReport> {
        ensure!(!self.butchery_methods_enabled(), "choose a way to butcher");
        ensure!(self.hp > 0 && survival <= 10, "invalid butcher");
        if self.yields_enabled() {
            return self.butcher_by_mass(slot, survival, recipes);
        }
        let body = self.reachable_body(slot)?.clone();
        let data = self.map.catalog();
        let def = data
            .monster_definition(&body.monster)
            .context("unknown species")?;
        let weight = self.body_share(slot, def.life.weight_mg);
        let harvest = def
            .life
            .harvest
            .as_deref()
            .and_then(|id| data.harvest(id))
            .context("no harvest table")?;
        let claws = self.mutation_modifiers().butchering_quality;
        let quality = self
            .instances()
            .filter(|item| item.position.is_none())
            .filter_map(|item| recipes.quality(self.item_id(item.kind), "BUTCHER"))
            .chain((claws > 0).then_some(claws))
            .max()
            .context("a butcher tool is needed")?;
        let efficiency = (50 + 5 * i32::from(survival) + i32::from(quality)).clamp(10, 100) as u128;
        let mut outputs = Vec::new();
        for entry in harvest {
            if !data.spawn_enabled(crate::SpawnKind::Item, &entry.drop) {
                continue;
            }
            let Some(item) = data.item_definition(&entry.drop) else {
                continue;
            };
            if item.liquid || item.weight_mg <= 0 {
                continue;
            }
            let units = if item.count_by_charges {
                item.default_charges.max(1)
            } else {
                1
            };
            let count = u128::from(weight)
                * u128::from(entry.ratio_millionths)
                * efficiency
                * u128::from(units)
                / (100_000_000 * item.weight_mg as u128);
            if count != 0 {
                outputs.push((
                    &entry.drop,
                    u32::try_from(count).context("excessive harvest")?,
                ));
            }
        }
        ensure!(!outputs.is_empty(), "no recoverable material");
        let time = (60 + weight / 250_000).min(3600) as u32 * MOVES_PER_TURN;
        let mut trial = self.clone();
        trial.reset_aim();
        trial.running = false;
        trial.advance_activity(time)?;
        let moves = (trial.elapsed_moves - self.elapsed_moves) as u32;
        // The body continues to age during the work. Check the death that
        // produced it, so a revival or a second kill cannot yield its meat.
        let remaining = trial.reachable_body(slot).ok().filter(|c| {
            c.died_at == body.died_at && c.monster == body.monster && c.position == body.position
        });
        let completed = moves == time && trial.hp > 0 && remaining.is_some();
        let age = remaining.and_then(|c| c.age_seconds).unwrap_or(0);
        let mut produced = Vec::new();
        if completed {
            for (item, n) in outputs {
                // Butchery copies absolute rot, unlike cooking, which copies
                // a fraction of the ingredient's shelf life.
                let perishable = trial.needs().is_some()
                    && data
                        .item_kind(item)
                        .and_then(|k| data.food_stats(k))
                        .is_some_and(|stats| stats.spoils_seconds > 0);
                let seconds = if perishable {
                    age.min(i32::MAX as u64)
                } else {
                    0
                };
                trial.make_aged_product(item, n, body.position, None, seconds, &mut produced)?;
            }
            *trial.body_mut(slot)? = None;
        }
        *self = trial;
        Ok(ButcheryReport {
            moves,
            completed,
            produced,
            ruined: false,
            mourned: false,
            failed: Vec::new(),
        })
    }
}
