//! Recover a destroyed robot's chassis and the rounds still inside its
//! weapons. Sealed payloads never become usable loose items.
use crate::{character::StartingItem, Monster, World};

/// A hit one full health bar beyond lethal leaves 2.5 increments of wear.
fn damage(excess: u32, max_hp: u16, limit: u32) -> u32 {
    (2500 * u64::from(excess) / u64::from(max_hp.max(1))).min(u64::from(limit)) as u32
}

impl World<'_> {
    pub(super) fn wreck_drops(&self, actor: &Monster<'_>, excess: u32) -> Vec<StartingItem> {
        let mut drops = Vec::new();
        let Some(def) = actor.definition.filter(|_| self.death_effects_enabled()) else {
            return drops;
        };
        let data = self.map.catalog();
        if let Some(wreck) = data.wreck(def) {
            let wear = damage(
                excess,
                actor.max_hp(),
                wreck.max_damage.saturating_mul(1000),
            );
            drops.push(StartingItem {
                id: wreck.id.clone(),
                count: 1,
                damage: (wear > 0).then_some(wear),
                ..Default::default()
            });
        }
        if !def.flags.contains("DROPS_AMMO") || def.flags.contains("INTERIOR_AMMO") {
            return drops;
        }
        for (id, count) in self.robot_ammo(actor) {
            let Some((magazine, capacity)) = data.salvage_magazine(def, &id) else {
                drops.push(self.loose_robot_ammo(&id, count));
                continue;
            };
            // Keep full magazines together until placement. The last
            // partial one must not gain rounds from a template default.
            for (copies, rounds) in [(count / capacity, capacity), (1, count % capacity)] {
                if copies != 0 && rounds != 0 {
                    drops.push(StartingItem {
                        id: magazine.into(),
                        count: copies,
                        charges: Some(rounds),
                        ammo: Some(id.clone()),
                        ..Default::default()
                    });
                }
            }
        }
        drops
    }
}
