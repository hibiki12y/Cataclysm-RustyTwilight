//! The genome sampler (BN `cloning_syringe_iuse`): it takes the samples that
//! the genome workstation and the cloning vat work with.

use anyhow::{ensure, Context, Result};

use super::{NAME, PROGRESS, SAMPLE, SPECIES};
use crate::{
    world::items::UseDenial,
    world::{gates, World},
    Point,
};

pub(in crate::world) const SAMPLER: &str = "cloning_syringe";
const CHARGES: u32 = 25;
const MOVES: u32 = 250;
const BEEP: u8 = 50;
/// The creatures that a sample file holds, so none counts twice. BN marks the
/// creature itself.
const SCANNED: &str = "specimen_scanned";
const NO_SAMPLE: [&str; 5] = ["HALLUCINATION", "ROBOT", "ZOMBIE", "NETHER", "SKELETON"];

/// What the sampler made of a creature.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GenomeScan {
    NoCreature,
    /// No drive or unencrypted card for a first sample.
    NoStorage,
    /// Several devices could take the first sample, so one must be chosen.
    ChooseDrive(Vec<u64>),
    Failed,
    /// The creature has nothing to clone.
    Invalid,
    /// This creature was scanned before.
    Known,
    /// `held` of `needed` samples of the species are on the drive.
    Stored {
        species: String,
        held: u32,
        needed: u32,
    },
}

impl World<'_> {
    pub(in crate::world) fn sampler_denial(&self, id: u64) -> Option<UseDenial> {
        let level = self.power(id).map_or(0, |(_, level)| level);
        (level < CHARGES).then_some(UseDenial::Empty)
    }

    /// Scan the creature on an adjacent square. Refusals that BN gives before
    /// the needle goes in take no time. `drive` answers
    /// [`GenomeScan::ChooseDrive`].
    pub fn sample_genome(&mut self, id: u64, at: Point, drive: Option<u64>) -> Result<GenomeScan> {
        ensure!(self.hp > 0, "only the living use items");
        let tool = self
            .instance(id)
            .filter(|it| it.position.is_none())
            .context("no such item")?;
        ensure!(
            self.in_wave(gates::W_MACHINES)
                && self
                    .item_definition(tool.kind)
                    .is_some_and(|d| d.uses.values().any(|u| u.action == SAMPLER)),
            "not a genome sampler"
        );
        if let Some(denial) = self.sampler_denial(id) {
            anyhow::bail!("the item cannot be used now: {denial:?}");
        }
        let near = |a: u16, b: u16| a.abs_diff(b) <= 1;
        ensure!(
            near(at.x, self.player.x) && near(at.y, self.player.y),
            "choose an adjacent square"
        );
        let found = self.zombies.iter().position(|m| m.position == at);
        let Some((index, def)) = found.and_then(|i| Some((i, self.zombies[i].definition?))) else {
            return Ok(GenomeScan::NoCreature);
        };
        let species = def.id.clone();
        let sample = self
            .genome_samples()
            .into_iter()
            .find_map(|(id, of)| (of == species).then_some(id));
        let mut drives: Vec<_> = self
            .carried_things()
            .into_iter()
            .filter_map(|(id, kind)| self.stores_samples(kind).then_some(id))
            .collect();
        if let Some(drive) = drive {
            ensure!(drives.contains(&drive), "no such storage device");
            drives = vec![drive];
        }
        if sample.is_none() && drives.len() != 1 {
            return Ok(if drives.is_empty() {
                GenomeScan::NoStorage
            } else {
                GenomeScan::ChooseDrive(drives)
            });
        }
        let drive = drives.first().copied();
        let creature = format!("{}#{}", self.active_zone(), self.zombies[index].slot());
        let mut next = self.clone();
        let chance = (next.skill("firstaid") * 10).clamp(15, 95);
        let _ = next.hurt_monster(index, 1);
        let roll = next.injury_rolls.below(100);
        let scan = if roll >= u64::from(chance) {
            let _ = next.emit_sound(next.player, BEEP);
            GenomeScan::Failed
        } else if def.flags.contains("CANT_CLONE")
            || NO_SAMPLE.iter().any(|&s| def.species.contains(s))
        {
            GenomeScan::Invalid
        } else if sample
            .and_then(|id| next.item_var(id, SCANNED))
            .is_some_and(|seen| seen.split(' ').any(|it| it == creature))
        {
            GenomeScan::Known
        } else {
            next.store_sample(sample, drive, &species, &def.name, &creature)?
        };
        if matches!(scan, GenomeScan::Failed | GenomeScan::Stored { .. }) {
            let holder = next.power(id).context("the sampler is empty")?.0;
            next.drain(holder, CHARGES);
        }
        next.work(next.elapsed_cost(MOVES))?;
        *self = next;
        Ok(scan)
    }

    fn store_sample(
        &mut self,
        sample: Option<u64>,
        drive: Option<u64>,
        species: &str,
        name: &str,
        creature: &str,
    ) -> Result<GenomeScan> {
        let needed = self.sample_size(species).max(1);
        let id = match sample {
            Some(id) => id,
            None => {
                let file = self.create_at(self.player, SAMPLE, 1)?;
                self.update_item_state(file, |state| {
                    state.vars.insert(SPECIES.into(), species.to_owned());
                    state.vars.insert(NAME.into(), name.to_owned());
                })?;
                self.nest(file, drive.context("no storage")?);
                file
            }
        };
        let held: u32 = self
            .item_var(id, PROGRESS)
            .and_then(|p| p.parse().ok())
            .unwrap_or(0);
        let held = (held + 1).min(needed);
        self.update_item_state(id, |state| {
            state.vars.insert(PROGRESS.into(), held.to_string());
            state.vars.remove("DIGITAL_FILE_ID");
            let seen = state.vars.entry(SCANNED.into()).or_default();
            if !seen.is_empty() {
                seen.push(' ');
            }
            seen.push_str(creature);
        })?;
        Ok(GenomeScan::Stored {
            species: species.to_owned(),
            held,
            needed,
        })
    }
}
