//! Rebuild the queue from the original BN actor. A pending cursor records
//! the ids assigned to split portions so both halves can be checked.
use super::{Cursor, StashRules, World, SECOND};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    pub(super) fn pending_pet_stash(&self) -> Option<&Cursor> {
        let p = self.pet_stash_activity.as_ref()?.pending.as_ref()?;
        let source = self.native_stash.as_ref()?;
        let partner = source.partner(self)?;
        let tail = source.items.get(p.next..)?;
        (self.zombies[partner].wait_until() == p.wait
            && !tail.is_empty()
            && tail.iter().all(|entry| entry.available(self)))
        .then_some(p)
    }

    pub(in crate::world) fn saved_pet_stash(&self) -> Option<StashRules> {
        Some(StashRules {
            rules: self.pet_stash_activity.as_ref()?.rules,
            pending: self.pending_pet_stash().cloned(),
        })
    }

    pub(in crate::world) fn restore_pet_stash(
        &mut self,
        initial: &Self,
        saved: Option<&StashRules>,
    ) -> Result<()> {
        ensure!(
            initial.pet_stash_activity.as_ref().map(|s| s.rules) == saved.map(|s| s.rules),
            "changed BN pet stash activity rules"
        );
        for (zone, m) in self.zombies.iter().map(|m| (self.active_zone(), m)).chain(
            self.zones
                .parked
                .iter()
                .flat_map(|(id, z)| z.monsters.iter().map(move |m| (id.as_str(), m))),
        ) {
            if let Some(until) = m.timers.stash_wait {
                let source = self
                    .native_stash
                    .as_ref()
                    .context("unexpected pet stash wait")?;
                let max = m
                    .original_wait()
                    .max(self.elapsed_moves)
                    .saturating_add(2 * SECOND * source.items.len() as u64);
                ensure!(
                    saved.is_some()
                        && self.monster_origin_in(zone, m) == ("valley", source.slot)
                        && (until == 0 || until >= 2 * SECOND && until <= max)
                        && (until != m.original_wait() || m.timers.pet_play.is_some()),
                    "invalid pet stash wait"
                );
            }
        }
        self.pet_stash_activity = saved.cloned();
        let Some(p) = saved.and_then(|s| s.pending.as_ref()) else {
            return Ok(());
        };
        let source = self
            .native_stash
            .as_ref()
            .context("missing original BN pet stash")?;
        let origin = initial
            .pet_stash_activity
            .as_ref()
            .and_then(|s| s.pending.as_ref())
            .context("no original BN stash queue")?;
        let index = source
            .partner(self)
            .context("missing original stash partner")?;
        let paid = source.items.get(..p.next).context("invalid stash cursor")?;
        let cost: u64 = paid.iter().map(|e| u64::from(e.moves)).sum();
        let turns = self.elapsed_moves / SECOND;
        ensure!(
            self.pending_pet_stash().is_some()
                && self.elapsed_moves % SECOND == 0
                && p.granted >= turns
                && (turns != 0 || p.granted == 0)
                && i128::from(p.credit)
                    == i128::from(origin.credit) + i128::from(p.granted) - i128::from(cost)
                && (p.next == 0 && p.wait == origin.wait && (turns == 0 || p.credit <= 0)
                    || p.next > 0
                        && (-399..=0).contains(&p.credit)
                        && source
                            .items
                            .get(p.next)
                            .is_some_and(|entry| entry.moves > 0)
                        && p.wait >= origin.wait + 2 * SECOND
                        && p.wait
                            <= origin
                                .wait
                                .max(self.elapsed_moves)
                                .saturating_add(2 * SECOND * p.next as u64)),
            "invalid BN pet stash progress"
        );
        let mut splits = p.split_ids.iter().copied();
        let mut last_id = initial.items.last_id;
        let mut bag = self.zombies[index].bag_item_ids().peekable();
        for (i, entry) in source.items.iter().enumerate() {
            let original = initial
                .instance(entry.id)
                .context("missing original stash object")?;
            let quantity = initial.pack_charges_for(original).unwrap_or(original.count);
            let left = if i < p.next {
                quantity
                    .checked_sub(entry.quantity)
                    .context("invalid stash count")?
            } else {
                quantity
            };
            if left > 0 {
                ensure!(
                    self.instance(entry.id).is_some_and(|it| {
                        it.position.is_none()
                            && it.kind == original.kind
                            && self.pack_charges_for(it).unwrap_or(it.count) == left
                    }),
                    "changed BN stash remainder"
                );
            }
            if i >= p.next {
                continue;
            }
            let delivered = if left == 0 {
                entry.id
            } else {
                let id = splits.next().context("missing BN stash portion")?;
                ensure!(id > last_id, "invalid BN stash portion id");
                last_id = id;
                id
            };
            let stored = bag.next_if_eq(&delivered).is_some();
            // Fire can consume a delivery on the floor while the queue waits.
            let exposed = !stored && self.burns_fuel();
            let item = if stored {
                self.cargo_item(delivered)
            } else {
                match self.instance(delivered) {
                    None if exposed => continue,
                    found => found.filter(|it| it.position == Some(source.at)),
                }
            };
            ensure!(
                item.is_some_and(|it| {
                    let left = self.pack_charges_for(it).unwrap_or(it.count);
                    it.kind == original.kind
                        && (left == entry.quantity || exposed && left < entry.quantity)
                }),
                "changed BN stash delivery"
            );
        }
        ensure!(
            splits.next().is_none() && bag.next().is_none(),
            "extra BN stash delivery"
        );
        Ok(())
    }
}
