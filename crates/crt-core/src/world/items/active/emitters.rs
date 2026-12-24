//! Emitting canisters (`smokebomb_act`, `gasbomb_act`, fungicidal/insecticidal
//! canisters, space heaters) and `drop_action` explosives (`aerial_bomb_armed`).
//!
//! Uses `World::emit_field` from `w-emit`, `World::fired_blast` from
//! `combat-blast-breach`, and `NativeItemState::running` from
//! `items-active-tools` (zero new saved state).

use super::{Place, World};
use crate::world::gates;
use crate::Point;

impl World<'_> {
    /// Tick active items that declare `emits` (and optional
    /// `countdown_interval` / `countdown_action.target`).
    pub(super) fn tick_emitters(&mut self, from: u64, to: u64) {
        if !self.in_wave(gates::ITEMS_RUNNING_EFFECTS) || to <= from {
            return;
        }
        let ids = self.running_tools();
        for id in ids {
            let Some(kind) = self.tool_kind(id) else {
                continue;
            };
            let Some(place) = self.place(id) else {
                continue;
            };
            let (emits, interval, target) = {
                let Some(def) = self.item_definition(kind) else {
                    continue;
                };
                if def.emits.is_empty() {
                    continue;
                }
                let fallback = def.revert_to.clone();
                (
                    def.emits.clone(),
                    def.countdown_interval,
                    def.countdown_target.clone().or(fallback),
                )
            };
            let at = match place {
                Place::Carried => self.player,
                Place::Ground(p) | Place::Cargo(p, _) => p,
            };
            let elapsed_before = self.running(id).unwrap_or(0);
            let span = u32::try_from(to - from).unwrap_or(u32::MAX);
            let ticks = if interval > 0 {
                interval.saturating_sub(elapsed_before).min(span)
            } else {
                span
            };
            if self.environment.is_some() {
                for i in 0..ticks {
                    let second = from + 1 + u64::from(i);
                    for emit_id in &emits {
                        self.emit_field_at(at, emit_id, 1.0, second);
                    }
                }
            }
            if interval > 0 {
                let next_elapsed = elapsed_before.saturating_add(ticks);
                if next_elapsed >= interval {
                    self.set_running(id, None);
                    self.eject_tool_cell(id);
                    if let Some(target_id) = target
                        .as_deref()
                        .and_then(|t| self.map.catalog().item_kind(t))
                    {
                        self.retype(id, target_id);
                    } else {
                        self.dismiss_item(id);
                    }
                    self.invalidate_visibility();
                } else {
                    self.set_running(id, Some(next_elapsed));
                }
            }
        }
    }

    /// Arm an emitting canister (e.g. `smokebomb_act`, `gasbomb_act`) with zero
    /// elapsed countdown seconds, storing its timer in `NativeItemState::running`.
    pub fn start_emitter(&mut self, id: u64) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.in_wave(gates::ITEMS_RUNNING_EFFECTS),
            "running effects are not enabled"
        );
        let kind = self
            .tool_kind(id)
            .ok_or_else(|| anyhow::anyhow!("no such item"))?;
        let def = self
            .item_definition(kind)
            .ok_or_else(|| anyhow::anyhow!("no item definition"))?;
        anyhow::ensure!(!def.emits.is_empty(), "item does not emit fields");
        self.set_running(id, Some(0));
        Ok(())
    }

    /// Trigger BN `drop_action` when an item lands on `at` (e.g.
    /// `aerial_bomb_armed` explodes when dropped, never while merely carried).
    /// Returns `true` if a drop action consumed the item.
    pub(in crate::world) fn trigger_drop_action(&mut self, id: u64, at: Point) -> bool {
        if !self.in_wave(gates::ITEMS_RUNNING_EFFECTS) {
            return false;
        }
        let Some(explosion) = self
            .tool_kind(id)
            .and_then(|k| self.item_definition(k))
            .and_then(|d| d.drop_explosion)
        else {
            return false;
        };
        self.dismiss_item(id);
        self.fired_blast(at, explosion, false);
        true
    }
}
