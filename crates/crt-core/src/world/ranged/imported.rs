//! Explosives that were already lit in the BN save.
//!
//! BN's fuse belongs to the item, so the charge stays a physical item here:
//! the survivor can carry, drop, pick up and throw it, and it goes off where
//! it is at that moment. The item is the charge. When it is destroyed first,
//! nothing explodes.
//!
//! A fuse burns in the survivor's hands and on the floor the survivor is on.
//! Anywhere else [`NativeItemState::fuse`] keeps the time that is left, and
//! the deadline is set as soon as the item gets here.
//!
//! [`NativeItemState::fuse`]: crate::character::NativeItemState::fuse
use super::{ActiveExplosive, RangedState};
use crate::{
    catalog::ThrownTool, world::gates, Catalog, ExplosionStats, Item, Point, World, MOVES_PER_TURN,
};
use anyhow::{ensure, Result};
use std::mem::take;

impl Catalog {
    /// The blast of a tool that is already lit and burns its charges as a
    /// fuse. Its unlit form has a fuse of its own.
    pub(in crate::world) fn lit_explosive(&self, item: Item) -> Option<ExplosionStats> {
        let burns = self.definition_for_item(item)?.turns_per_charge > 0;
        let pulse = self.pulse_tool(item).map(|tool| tool.preview());
        pulse
            .or_else(|| self.timed_blast(item)?)
            .or_else(|| self.lit_preview(item))
            .filter(|stats| burns && stats.fuse == 0)
    }
}

impl World<'_> {
    /// The blast of a lit item in this campaign, with that of its payload.
    pub(in crate::world) fn lit_blast(&self, item: Item) -> Option<ExplosionStats> {
        match self.payload_tool(item) {
            Some(tool) if self.map.catalog().lit_payload(item) => Some(tool.preview()),
            _ => self.map.catalog().lit_explosive(item),
        }
    }

    /// The blast of this tool, with the seconds that are left on a burning
    /// fuse in place of the fuse of a new one.
    pub fn charge_stats(&self, id: u64) -> Option<ExplosionStats> {
        let mut bombs = self.active_explosives().iter();
        let Some(bomb) = bombs.find(|bomb| bomb.item == Some(id)) else {
            return self.explosion_stats(self.instance(id)?.kind);
        };
        let left = bomb.detonate_at.saturating_sub(self.elapsed_moves);
        Some(ExplosionStats {
            fuse: left.div_ceil(u64::from(MOVES_PER_TURN)) as u16,
            ..bomb.stats
        })
    }

    /// Whether this item is a charge whose deadline is set.
    pub fn fuse_burning(&self, id: u64) -> bool {
        self.active_explosives()
            .iter()
            .any(|bomb| bomb.item == Some(id))
    }

    /// Where the charge is now, or None when its item is gone.
    pub(super) fn explosive_place(&self, bomb: &ActiveExplosive) -> Option<Point> {
        match bomb.item {
            Some(id) => Some(self.instance(id)?.position.unwrap_or(self.player)),
            None => Some(bomb.position),
        }
    }

    /// Bring every charge to its item and set the deadline of each lit item
    /// that has just arrived. Every action does this before its time passes
    /// and again afterwards.
    pub(in crate::world) fn tend_fuses(&mut self) {
        if !self.in_wave(2) || !self.ranged_enabled() {
            return;
        }
        let mut bombs = take(&mut self.ranged_state().explosives);
        bombs.retain_mut(|bomb| {
            let place = self.explosive_place(bomb);
            bomb.position = place.unwrap_or(bomb.position);
            if place.is_none() {
                self.keep_fuse(bomb);
            }
            place.is_some()
        });
        self.ranged_state().explosives = bombs;
        let arrived: Vec<_> = self
            .lit_items()
            .filter(|&(id, _)| !self.fuse_burning(id))
            .filter_map(|(id, fuse)| {
                let item = self.instance(id)?;
                let blast = self.lit_blast(item.kind)?;
                Some((item, ExplosionStats { fuse, ..blast }))
            })
            .collect();
        for (item, stats) in arrived {
            let name = self.item_id(item.kind).to_owned();
            let place = item.position.unwrap_or(self.player);
            let rounds = self.item_state(item.id).and_then(|s| s.rounds);
            self.arm_explosive_with_rounds(name, place, stats, Some(item.id), rounds);
        }
    }

    /// The charge left this floor. Keep what is left of its fuse on the item,
    /// which still exists unless something destroyed it.
    fn keep_fuse(&mut self, bomb: &ActiveExplosive) {
        let left = bomb.detonate_at.saturating_sub(self.elapsed_moves);
        let seconds = left.div_ceil(u64::from(MOVES_PER_TURN));
        // It was due this very moment when it left: it waits one second.
        let seconds = u16::try_from(seconds.max(1)).unwrap_or(u16::MAX);
        if let Some(id) = bomb.item {
            self.burn_fuse(id, seconds);
        }
    }

    /// The fuse has run out. Use up the item, so that one charge explodes
    /// once, and report the place it has now.
    pub(super) fn spend_lit_item(&mut self, bomb: ActiveExplosive) -> Option<ActiveExplosive> {
        let Some(position) = self.explosive_place(&bomb) else {
            self.keep_fuse(&bomb);
            return None;
        };
        if let Some(id) = bomb.item {
            self.dismiss_item(id);
        }
        Some(ActiveExplosive { position, ..bomb })
    }

    /// A thrown charge keeps its deadline. Where no item can lie, only the
    /// charge itself lands.
    pub(super) fn release_lit(&mut self, id: u64, landing: Point) -> bool {
        if self.release_thrown(id, Some(landing)) {
            self.tend_fuses();
            return true;
        }
        if !self.release_thrown(id, None) {
            return false;
        }
        let bombs = &mut self.ranged_state().explosives;
        for bomb in bombs.iter_mut().filter(|bomb| bomb.item == Some(id)) {
            bomb.item = None;
            bomb.position = landing;
        }
        true
    }

    /// The state for a checkpoint. An item can arrive or vanish without
    /// taking time, and the next action would bring its charge up to date.
    /// Saving does that first, so that every checkpoint is complete.
    pub(in crate::world) fn saved_ranged(&self) -> Option<RangedState> {
        if self.lit_items().next().is_none()
            && self.active_explosives().iter().all(|b| b.item.is_none())
        {
            return self.ranged.clone();
        }
        let mut next = self.clone();
        next.tend_fuses();
        next.ranged
    }

    fn lit_item_kind(&self, id: u64) -> Option<Item> {
        self.instance(id)
            .map(|it| it.kind)
            .or_else(|| self.items.cargo.get(&id).map(|b| b.kind))
            .or_else(|| {
                self.zones
                    .parked
                    .values()
                    .find_map(|z| z.ground.parked_kind(id))
            })
    }

    /// Only the import (and, from `COMBAT_INCENDIARIES`, lighting a grenade
    /// or firecracker in play) lights an item, so every fuse must be in the
    /// world as it was imported, be what is left of one, or match `fresh_fuse`
    /// of its own type. Each one on this floor also needs its deadline.
    pub(in crate::world) fn validate_fuses(&self, initial: &World<'_>) -> Result<()> {
        for (id, fuse) in self.lit_items() {
            let here = self.ranged_enabled() && self.instance(id).is_some();
            let armed = self.active_explosives().iter();
            let kind = self.lit_item_kind(id);
            ensure!(
                initial.had_fuse(Some(id), kind, fuse, self)
                    && armed.filter(|bomb| bomb.item == Some(id)).count() == usize::from(here),
                "changed fuse of a lit explosive"
            );
        }
        Ok(())
    }

    /// Whether this world, as it was imported, held an item with at least
    /// this fuse that became the item `id` of the world `later`, or that is gone there.
    /// What a creature carries has no id before it leaves the creature.
    fn had_fuse(&self, id: Option<u64>, kind: Option<Item>, fuse: u16, later: &World<'_>) -> bool {
        let mut lit = self.lit_items().filter(|&(_, n)| n >= fuse);
        let imported = match id {
            Some(id) if self.imported_id(id) => lit.any(|(it, _)| it == id),
            Some(_) => self.creature_fuse(fuse),
            None => lit.any(|(it, _)| later.item_state(it).is_none()) || self.creature_fuse(fuse),
        };
        imported
            || (later.in_wave(gates::COMBAT_INCENDIARIES)
                && kind.is_some_and(|item| {
                    let fresh = later.map.catalog().fresh_fuse(item);
                    fresh.is_some_and(|fresh| fuse <= fresh) || later.armed_by_hand(item, fuse)
                }))
    }

    /// Whether a snapshot can hold this charge. A tool that the survivor lit
    /// has the fuse of its type, and only the import (or `fresh_fuse` from
    /// `COMBAT_INCENDIARIES`) gives a lit one its own.
    pub(in crate::world) fn valid_lit_explosive(
        &self,
        initial: &World<'_>,
        item: Item,
        bomb: &ActiveExplosive,
        earliest: u64,
    ) -> bool {
        let fuse = bomb.stats.fuse;
        let now = self.elapsed_moves;
        let known = match bomb.item {
            Some(id) => {
                self.instance(id).is_some_and(|it| it.kind == item)
                    && self.item_state(id).and_then(|state| state.fuse) == Some(fuse)
                    && self.explosive_place(bomb) == Some(bomb.position)
            }
            None => initial.had_fuse(None, Some(item), fuse, self),
        };
        let is_pack = self.map.catalog().thrown_tool(item) == Some(ThrownTool::FirecrackerPack);
        let max_rounds = bomb
            .item
            .and_then(|id| self.item_state(id))
            .and_then(|state| state.rounds)
            .unwrap_or(ThrownTool::BANGS);
        let rounds_ok = match bomb.rounds {
            None => true,
            Some(n) => {
                self.in_wave(gates::COMBAT_INCENDIARIES)
                    && is_pack
                    && n <= max_rounds
                    && n <= ThrownTool::BANGS
            }
        };
        let max_ticks = self.item_definition(item).map_or(0, |d| {
            d.turns_per_charge.saturating_add(1).min(u32::from(u8::MAX)) as u8
        });
        let ticks_ok = match bomb.ticks {
            None => true,
            Some(n) => {
                self.in_wave(gates::COMBAT_INCENDIARIES) && is_pack && n >= 1 && n <= max_ticks
            }
        };
        self.in_wave(2)
            && fuse > 0
            && known
            && rounds_ok
            && ticks_ok
            && self.lit_blast(item)
                == Some(ExplosionStats {
                    fuse: 0,
                    ..bomb.stats
                })
            && self.map.at(bomb.position).is_some()
            && bomb.detonate_at >= earliest
            && (bomb.detonate_at > now || self.hp == 0)
            && bomb.detonate_at <= now.saturating_add(u64::from(fuse) * u64::from(MOVES_PER_TURN))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        character::{NativeItemState, StartingItem},
        MapSpec, Survivor, Wave,
    };
    use serde_json::json;
    use std::path::Path;

    /// Two sticks with three turns left, two squares from the survivor.
    fn sticks(data: &Catalog) -> (World<'_>, [u64; 2]) {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        let stick = StartingItem {
            id: "dynamite_act".into(),
            count: 1,
            native: Some(NativeItemState {
                fuse: Some(3),
                ..Default::default()
            }),
            ..Default::default()
        };
        let there = Point { x: 2, y: 0 };
        let ids = [1, 2].map(|_| {
            let ids = w.place_bn_stack(there, std::slice::from_ref(&stick));
            ids.unwrap()[0]
        });
        (w, ids)
    }

    fn catalog() -> Catalog {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    }

    /// The stick is the charge. Destroy it before its fuse ends, as a fire or
    /// a rule that removes items would: nothing may explode afterwards.
    #[test]
    fn a_destroyed_charge_does_not_explode() {
        let data = catalog();
        let (mut w, [gone, kept]) = sticks(&data);
        w.advance_time(100).unwrap();
        assert!(w.fuse_burning(gone) && w.fuse_burning(kept));
        w.dismiss_item(gone);
        assert_eq!(w.explosive_place(&w.active_explosives()[0]), None);
        w.advance_time(100).unwrap();
        assert!(!w.fuse_burning(gone) && w.fuse_burning(kept));
        let hp = w.hp();
        w.dismiss_item(kept);
        w.advance_time(200).unwrap();
        assert!(w.active_explosives().is_empty());
        assert_eq!((w.hp(), w.ranged_report()), (hp, None));
    }

    /// Save before the first action has set the deadlines, and right after a
    /// stick was destroyed without time passing. Both checkpoints must load,
    /// list exactly the sticks that exist and leave the saved world alone.
    #[test]
    fn a_checkpoint_between_two_actions_is_complete() {
        let data = catalog();
        let (mut w, [gone, kept]) = sticks(&data);
        let resume = |w: &World<'_>| {
            let mut next = sticks(&data).0;
            next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
            let bombs = next.active_explosives().iter();
            bombs
                .map(|bomb| (bomb.item, bomb.detonate_at))
                .collect::<Vec<_>>()
        };
        assert_eq!(resume(&w), [(Some(gone), 300), (Some(kept), 300)]);
        assert!(w.active_explosives().is_empty());
        w.advance_time(100).unwrap();
        w.dismiss_item(gone);
        assert_eq!(resume(&w), [(Some(kept), 300)]);
        assert_eq!(w.active_explosives().len(), 2);
    }

    /// The floor under the sticks collapses while they burn. They wait on the
    /// floor below, which is not active, with the time that was left. A
    /// checkpoint keeps it, and they go off after that time once they are
    /// back where the survivor is.
    #[test]
    fn a_fuse_on_another_floor_keeps_only_its_remaining_time() {
        let data = catalog();
        let there = Point { x: 2, y: 0 };
        let floor_below = || World::new(sticks(&data).0.map, Point { x: 4, y: 0 }).unwrap();
        let (mut w, [first, second]) = sticks(&data);
        w.enter_zone("below", Some(floor_below())).unwrap();
        w.enter_zone("valley", None).unwrap();
        w.advance_time(200).unwrap();
        w.drop_ground(("valley", there), ("below", there));
        w.advance_time(500).unwrap();
        assert!(w.active_explosives().is_empty());
        for id in [first, second] {
            assert_eq!(w.item_state(id).unwrap().fuse, Some(1));
        }
        let saved = w.snapshot().unwrap();
        let mut next = sticks(&data).0;
        next.restore_snapshot(&saved, |_| Ok(floor_below()))
            .unwrap();
        next.drop_ground(("below", there), ("valley", there));
        next.advance_time(99).unwrap();
        assert!(next.instance(first).is_some());
        next.advance_time(1).unwrap();
        assert!(next.instance(first).is_none() && next.instance(second).is_none());
    }
}
