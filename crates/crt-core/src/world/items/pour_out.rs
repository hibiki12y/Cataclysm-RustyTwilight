//! Where the drink of an open vessel in the hands goes before the vessel is
//! put away, after BN `handle_liquid::perform_liquid_transfer`. Without an
//! answer the drink runs out at the feet, see `put_away_drink`.
use anyhow::{ensure, Context, Result};

use super::{liquids::LiquidStack, World};
use crate::{Item, Point};

/// What BN takes for a pour into a container, into a keg or on the ground.
pub(in crate::world) const POUR_MOVES: u32 = 100;

/// What a pour took out of the vessel in the hands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PouredOut {
    pub liquid: Item,
    pub poured: u16,
    /// Charges that are still in the vessel.
    pub left: u16,
}

impl World<'_> {
    /// The vessel in the hands and its drink, when it cannot be put away
    /// full: BN `item::is_bucket_nonempty`.
    pub fn held_open_drink(&self) -> Option<(u64, LiquidStack)> {
        let id = self.weapon_instance()?;
        let stack = self.contents(id)?;
        self.holds_standing_drink(id).then_some((id, stack))
    }

    /// Containers in reach that take some of the held drink, those of the
    /// survivor first. Equal ones are listed once.
    pub fn pour_out_vessels(&self) -> Vec<u64> {
        let Some((held, stack)) = self.held_open_drink() else {
            return Vec::new();
        };
        let mut found: Vec<_> = self
            .instances()
            .filter(|it| {
                it.id != held
                    && it.position.map_or(true, |at| self.can_access_items(at))
                    && !self.worn_armor_ids().any(|worn| worn == it.id)
                    && self.remaining_charges(it.id, stack.kind) > 0
                    && matches!(self.pour_preview(held, it.id), crate::Outcome::Poured(_))
            })
            .collect();
        found.sort_by_key(|it| (it.position.is_some(), it.id));
        let mut seen = Vec::new();
        found.retain(|it| {
            let like = (
                it.kind,
                it.position,
                self.contents(it.id).map(|s| s.charges),
            );
            let new = !seen.contains(&like);
            seen.push(like);
            new
        });
        found.into_iter().map(|it| it.id).collect()
    }

    /// Fill the container `to` from the vessel in the hands.
    pub fn pour_out_into(&mut self, to: u64) -> Result<PouredOut> {
        let (from, stack) = self.held_open_drink().context("no open drink in hand")?;
        let mut next = self.clone();
        let mut poured = 0;
        while poured < stack.charges && next.pour(from, to).is_ok() {
            poured += 1;
        }
        ensure!(poured > 0, "the container takes none of it");
        self.finish_pour_out(next, stack, poured)
    }

    /// Pour `amount` charges, or all with a larger number, on a square in
    /// reach.
    pub fn pour_out_on(&mut self, at: Point, amount: u16) -> Result<PouredOut> {
        let (from, stack) = self.held_open_drink().context("no open drink in hand")?;
        ensure!(amount > 0, "nothing to pour");
        ensure!(self.can_drop_at(at), "cannot pour there");
        let poured = amount.min(stack.charges);
        let mut next = self.clone();
        let batch = next.items.isolate(from);
        let age = (batch.born_at, batch.rot_delta);
        batch.contents = Some(LiquidStack {
            charges: poured,
            ..stack
        });
        next.spill_drink(from, at);
        if poured < stack.charges {
            let batch = next.items.isolate(from);
            batch.contents = Some(LiquidStack {
                charges: stack.charges - poured,
                ..stack
            });
            (batch.born_at, batch.rot_delta) = age;
        }
        self.finish_pour_out(next, stack, poured)
    }

    /// Pay for a pour that `next` has done.
    pub(in crate::world) fn finish_pour_out(
        &mut self,
        mut next: Self,
        stack: LiquidStack,
        poured: u16,
    ) -> Result<PouredOut> {
        next.work(next.elapsed_cost(POUR_MOVES))?;
        *self = next;
        Ok(PouredOut {
            liquid: stack.kind,
            poured,
            left: stack.charges - poured,
        })
    }
}
