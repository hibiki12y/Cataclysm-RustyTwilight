//! Move everything a survivor carries into cargo, where a resident keeps
//! their gear, and back. Every item keeps its id, contents and wear.
use super::Worn;
use crate::world::World;
use crate::BodyPart;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// How a body wears and holds what it has.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::world) struct Outfit {
    pub weapon: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attack: Option<String>,
    /// Armor from the inside out.
    pub worn: Vec<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shield_side: Option<crate::Side>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layer_order: Vec<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub splints: Vec<(u64, BodyPart)>,
    /// Neither worn nor held.
    pub carried: Vec<u64>,
}

impl Outfit {
    pub(in crate::world) fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.weapon
            .into_iter()
            .chain(self.worn.iter().copied())
            .chain(self.splints.iter().map(|&(id, _)| id))
            .chain(self.carried.iter().copied())
    }
}

impl World<'_> {
    /// What the survivor has on.
    pub(in crate::world) fn outfit(&self) -> Outfit {
        let worn: Vec<u64> = self.worn_armor_ids().collect();
        let splints = self.items.worn.splints().to_vec();
        let weapon = self.items.weapon;
        let carried = self
            .items
            .batches()
            .filter(|(_, b)| b.position.is_none())
            .flat_map(|(first, b)| (0..u64::from(b.units())).map(move |n| first + n))
            .filter(|id| {
                weapon != Some(*id) && !worn.contains(id) && !splints.iter().any(|s| s.0 == *id)
            })
            .collect();
        Outfit {
            weapon,
            attack: self.items.attack.clone(),
            worn,
            shield_side: self.shield_side(),
            layer_order: self.items.worn.order().to_vec(),
            splints,
            carried,
        }
    }

    /// Put everything on the body into cargo.
    pub(in crate::world) fn stow_outfit(&mut self) -> Outfit {
        let outfit = self.outfit();
        self.items.worn = Worn::default();
        self.items.equip_weapon(None);
        self.items.attack = None;
        for id in outfit.ids() {
            let batch = *self.items.isolate(id);
            self.items.remove_batch(id);
            let quantities = self.items.quantities.get_mut(&batch.kind);
            quantities.expect("item").carried -= u32::from(batch.count);
            self.items.cargo.insert(id, batch);
        }
        outfit
    }

    /// Take these things from cargo and put them on. A garment that no
    /// longer fits over the others stays among the carried things.
    pub(in crate::world) fn put_on_outfit(&mut self, outfit: &Outfit) -> Result<()> {
        for id in outfit.ids() {
            let batch = self.items.cargo.remove(&id).context("missing gear")?;
            let quantities = self.items.quantities.get_mut(&batch.kind);
            quantities.context("missing gear kind")?.carried += u32::from(batch.count);
            self.items.insert_batch(id, batch);
        }
        if let Some(id) = outfit.weapon {
            let kind = self.instance(id).context("missing weapon")?.kind;
            if self.can_hold_pickup(id, kind) || self.item_id(kind) == "e_handcuffs" {
                self.items.equip_weapon(Some(id));
            }
            self.put_away_drink(id);
        }
        for &id in &outfit.worn {
            let kind = self.instance(id).context("missing garment")?.kind;
            if let Some(stats) = self.armor_instance_stats(id) {
                if self.free_armor_slot_for(id, kind, stats)
                    && self.wear_denial_for(id, kind).is_none()
                {
                    self.items.worn = self.wearing(id, stats);
                }
            }
        }
        for &(id, limb) in &outfit.splints {
            self.items.worn = self.items.worn.splinted_with(id, limb);
        }
        let worn_ids: Vec<u64> = self.worn_armor_ids().collect();
        let order: Vec<u64> = outfit
            .layer_order
            .iter()
            .copied()
            .filter(|id| worn_ids.contains(id))
            .collect();
        self.items.worn.set_order(order);
        self.items.attack = outfit
            .attack
            .clone()
            .filter(|key| self.weapon_attacks().any(|a| a.id == *key));
        if let (Some(side), Some(shield)) = (outfit.shield_side, self.shield_instance()) {
            self.set_shield_side(shield, side);
        }
        Ok(())
    }
}
