//! Non-food item timers (`item_counter`) imported from BN saves
//! (`src/savegame_json.cpp`: `item::io`). Each timer counts down once per
//! second on carried items, active-floor ground items and vehicle cargo, and
//! ends exactly once.

use super::{World, SECOND};
use crate::world::gates;

impl World<'_> {
    /// True when the campaign uses `gates::B_ACTIVE_TOOLS`.
    pub(in crate::world) fn native_timers_enabled(&self) -> bool {
        self.in_wave(gates::B_ACTIVE_TOOLS)
    }

    /// Remaining non-food `item_counter` turns on `id`, if active.
    pub fn item_counter(&self, id: u64) -> Option<u32> {
        self.items.native.get(id)?.counter
    }

    /// Set or clear the non-food `item_counter` on `id`, removing an empty
    /// `NativeItemState` so no zero/empty record stays in the snapshot.
    pub(in crate::world) fn set_item_counter(&mut self, id: u64, left: Option<u32>) {
        let mut state = self.item_state(id).cloned().unwrap_or_default();
        state.counter = left.filter(|&n| n > 0);
        match state.nonempty() {
            Some(state) => self.items.native.insert(id, state),
            None => self.items.native.remove(id),
        }
    }

    /// BN reverts a wet towel when its timer ends.
    fn dry_towel(&mut self, id: u64) {
        if !self.in_wave(gates::MISC_SURFACE_TOOLS) {
            return;
        }
        let data = self.map.catalog();
        let wet = self
            .instance(id)
            .is_some_and(|it| matches!(self.item_id(it.kind), "towel_wet" | "towel_soiled"));
        if let Some(dry) = data.item_kind("towel").filter(|_| wet) {
            self.retype(id, dry);
        }
    }

    /// Advance every active non-food timer on the active floor, carried or in
    /// vehicle cargo by the whole seconds elapsed since `start`. A timer whose
    /// remaining turns reach zero clears once and never repeats.
    pub(in crate::world) fn advance_item_timers(&mut self, start: u64) {
        if !self.native_timers_enabled() {
            return;
        }
        let (from, to) = (start / SECOND, self.elapsed_moves / SECOND);
        if to == from {
            return;
        }
        let elapsed = to - from;
        let ids: Vec<(u64, u32)> = self
            .items
            .native
            .ids_with_counter()
            .filter(|&id| self.active_item_present(id))
            .filter_map(|id| Some((id, self.item_counter(id)?)))
            .collect();
        for (id, left) in ids {
            let next = u64::from(left).saturating_sub(elapsed);
            self.set_item_counter(id, (next > 0).then_some(next as u32));
            if next == 0 {
                self.dry_towel(id);
            }
        }
    }
}
