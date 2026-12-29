//! Uses that mislead monsters: a smell that covers the own one (BN
//! `change_scent_iuse`) and a walking image (`iuse::directional_hologram`).

use anyhow::{ensure, Context, Result};

use super::{UseDenial, UseReport, Used, World};
use crate::{
    catalog::{ChangeScent, UseRule},
    world::UseNote,
    Direction, Item, Point, MOVES_PER_TURN,
};

pub(super) const HOLOGRAM: &str = "DIRECTIONAL_HOLOGRAM";
/// The effect that lasts as long as the borrowed smell.
const MASKED: &str = "masked_scent";

impl<'a> World<'a> {
    pub(super) fn mask_scent(
        &self,
        id: u64,
        rule: &ChangeScent,
    ) -> Option<Result<Used<'a>, UseDenial>> {
        let kind = self.instance(id)?.kind;
        // Without these rules nothing follows a smell.
        if !self.keen_senses() || !self.ailments_enabled() {
            return None;
        }
        let mut next = self.clone();
        next.clear_action_feedback();
        next.dose_effect(MASKED, rule.seconds, None);
        for (effect, seconds) in &rule.effects {
            next.dose_effect(effect, *seconds, None);
        }
        next.note_use(UseNote::MaskedScent(kind));
        Some(Ok(Used {
            world: next,
            report: UseReport {
                before: kind,
                after: kind,
                moves: rule.moves,
                care: None,
            },
        }))
    }

    /// The scent type that covers the own one now.
    pub(in crate::world) fn masking_scent(&self) -> Option<&'a str> {
        if !self.native_modifier_active_at(MASKED, self.elapsed_moves / 100) {
            return None;
        }
        let items = self.map.catalog().item_definitions();
        items.flat_map(|def| def.uses.values()).find_map(|action| {
            let UseRule::ChangeScent(rule) = &action.rule else {
                return None;
            };
            Some(rule.scent.as_str())
        })
    }

    /// BN `Character::drench`: a torso that is half soaked loses the smell.
    pub(in crate::world) fn wash_scent(&mut self) {
        let soaked = self
            .exposure()
            .and_then(|e| e.parts.as_ref())
            .is_some_and(|parts| parts[0].wetness >= 50);
        if soaked
            && self.masking_scent().is_some()
            && self.end_effect(MASKED, None).unwrap_or(false)
        {
            self.note_use(UseNote::ScentWashed);
        }
    }

    pub(super) fn hologram_denial(&self, id: u64) -> Option<UseDenial> {
        let needed = self.hologram_cost(id)?;
        if !self.worn_armor_ids().any(|it| it == id) {
            return Some(UseDenial::NotWorn);
        }
        let level = self.power(id).map_or(0, |(_, level)| level);
        (level < needed).then_some(UseDenial::Empty)
    }

    fn hologram_cost(&self, id: u64) -> Option<u32> {
        let kind = self.instance(id)?.kind;
        Some(self.item_definition(kind)?.charges_per_use)
    }

    /// Send a hologram away from the survivor. It appears on an adjacent
    /// square. `false` means that the square has no room; nothing was spent.
    pub fn cast_hologram(&mut self, id: u64, slot: usize, at: Point) -> Result<bool> {
        ensure!(self.hp > 0, "only the living use items");
        let item: Item = self
            .instance(id)
            .filter(|it| it.position.is_none())
            .context("no such item")?
            .kind;
        let action = self
            .uses_of(item)
            .and_then(|uses| uses.values().nth(slot))
            .context("the item has no such action")?;
        ensure!(
            action.action == HOLOGRAM && self.use_rule(action).is_some(),
            "not a hologram projector"
        );
        if let Some(denial) = self.hologram_denial(id) {
            anyhow::bail!("the item cannot be used now: {denial:?}");
        }
        let toward = Direction::ALL
            .into_iter()
            .find(|&d| self.player.neighbor(d) == Some(at))
            .context("choose an adjacent square")?;
        let mut next = self.clone();
        next.clear_action_feedback();
        if !next.summon_hologram(at, toward) {
            return Ok(false);
        }
        let needed = self.hologram_cost(id).context("no such item")?;
        let holder = self.power(id).context("the projector is empty")?.0;
        next.drain(holder, needed);
        next.work(next.elapsed_cost(MOVES_PER_TURN))?;
        *self = next;
        Ok(true)
    }
}
