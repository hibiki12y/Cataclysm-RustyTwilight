//! Contact lenses correct weak eyes for about a week. BN `iuse::contacts`.

use super::{UseDenial, UseReport, Used};
use crate::{
    random::Random,
    world::{ailments::Dose, World, MOVES_PER_TURN},
};

/// BN spends twenty seconds on the lenses.
const MOVES: u32 = 20 * MOVES_PER_TURN;
const DAY: u64 = 24 * 60 * 60;
const LENSES: u64 = 0x6c65_6e73;

impl<'a> World<'a> {
    /// Put in a new pair. A pair that is in already is replaced. BN asks first,
    /// and here the choice of the use is the answer.
    pub(super) fn wear_contacts(&self, id: u64) -> Option<Result<Used<'a>, UseDenial>> {
        if !self.ailments_enabled() {
            return None;
        }
        let kind = self.instance(id)?.kind;
        if self.oxygen().is_some() {
            return Some(Err(UseDenial::Underwater));
        }
        let weak = ["HYPEROPIC", "MYOPIC", "URSINE_EYE"]
            .iter()
            .any(|t| self.has_mutation(t) || self.training().is_some_and(|own| own.has_trait(t)));
        if !weak && !self.native_modifiers().any(|e| e.id == "contacts") {
            return Some(Err(UseDenial::VisionFine));
        }
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let tag = Random(Random(seed ^ LENSES).next() ^ self.elapsed_moves).next();
        let seconds = 6 * DAY + Random(tag ^ id).below(2 * DAY + 1);
        let mut next = self.clone();
        // A dose would add to the old pair, so take that one out first.
        next.end_effect("contacts", None).ok()?;
        next.dose_at(
            Dose {
                id: "contacts",
                seconds: seconds as u32,
                ..Dose::default()
            },
            next.elapsed_moves / u64::from(MOVES_PER_TURN),
        )
        .ok()?;
        next.items.consume_one(id);
        let report = UseReport {
            before: kind,
            after: kind,
            moves: MOVES,
            care: None,
        };
        Some(Ok(Used {
            world: next,
            report,
        }))
    }
}
