//! A creature's armor has its own equipment slot. It adds protection to
//! innate resistance and takes weight but no space in an attached bag.
use super::{Monster, World, MOVES_PER_TURN};
use crate::{
    character::StartingItem, fingerprint::Fingerprint, DamageType, Direction, ItemDefinition,
    ItemInstance, MonsterCombat, Outcome,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
};

const HANDLING: u32 = 2 * MOVES_PER_TURN;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetArmorAction {
    Equip(u64),
    Remove,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PetArmorState {
    pub equipped: bool,
    pub native_armor: bool,
    pub armor: Option<u64>,
    pub kind: Option<String>,
    pub weight_mg: u64,
    pub capacity_mg: u64,
    pub protection: BTreeMap<DamageType, u32>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct ArmorChange {
    pub(in crate::world) removed: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) fitted: Option<u64>,
}

impl Monster<'_> {
    pub(in crate::world) fn original_armor(&self) -> Option<&StartingItem> {
        let native = self.native.as_ref()?;
        let slot = native.armor_index?;
        native
            .items
            .get(slot)
            .filter(|_| self.owns_native_slot(slot))
    }

    pub(in crate::world) fn fitted_armor(&self) -> Option<u64> {
        self.timers.pet_armor.and_then(|a| a.fitted)
    }

    pub(in crate::world) fn armored(&self) -> bool {
        self.fitted_armor().is_some()
            || !self.timers.pet_armor.is_some_and(|a| a.removed)
                && self.native.as_ref().is_some_and(|n| n.has_armor)
    }
}

impl<'a> World<'a> {
    pub fn enable_native_pet_armor(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.pet_stairs && self.pet_armor.is_none(),
            "pet armor requires a new native campaign with pet stairs"
        );
        let data = self.map.catalog();
        let mut hash = Fingerprint::new();
        for def in data.monster_definitions() {
            hash.record(&(
                &def.id,
                &def.bodytype,
                def.volume_ml,
                def.weight_mg,
                def.mount_ratio_millionths,
            ))?;
        }
        for item in data
            .item_ids()
            .filter_map(|id| data.item_definition(id))
            .filter(|d| d.pet_armor.is_some())
        {
            hash.record(&(&item.id, item.weight_mg, &item.pet_armor))?;
        }
        self.pet_armor = Some(hash.finish());
        Ok(())
    }

    pub fn native_pet_armor_enabled(&self) -> bool {
        self.pet_armor.is_some()
    }

    fn worn_pet_armor(&self, m: &Monster<'_>) -> Option<(&ItemDefinition, u32)> {
        if !self.native_pet_armor_enabled() || !m.armored() {
            return None;
        }
        if let Some(id) = m.fitted_armor() {
            return Some((
                self.item_definition(self.cargo_item(id)?.kind)?,
                self.cargo_damage(id)?,
            ));
        }
        let original = m.original_armor()?;
        Some((
            self.map.catalog().item_definition(&original.id)?,
            original.damage.unwrap_or_default(),
        ))
    }

    /// The displayed contribution excludes innate defenses and immunity.
    /// Only the affected animal gets a local combat profile during a hit.
    pub(in crate::world) fn monster_defenses(
        &self,
        m: &Monster<'_>,
    ) -> Option<Cow<'a, MonsterCombat>> {
        let stats = &self.monster_definition(m.kind)?.combat;
        if let Some((armor, damage)) = self.worn_pet_armor(m) {
            if let Some(profile) = &armor.pet_armor {
                let mut protected = stats.clone();
                protected.add_pet_armor(profile, damage);
                return Some(Cow::Owned(protected));
            }
        }
        Some(Cow::Borrowed(stats))
    }

    pub fn pet_armor(&self, m: &Monster<'_>) -> Option<PetArmorState> {
        if !self.native_pet_armor_enabled() || !m.leash_pet() || !self.can_see(m.position) {
            return None;
        }
        let worn = self.worn_pet_armor(m);
        let mut protection = BTreeMap::new();
        if let Some((def, damage)) = worn {
            if let Some(armor) = &def.pet_armor {
                for kind in DamageType::ALL {
                    let value = armor.resistance(kind, damage);
                    if value > 0 {
                        protection.insert(kind, value);
                    }
                }
            }
        }
        Some(PetArmorState {
            equipped: m.armored(),
            native_armor: m.original_armor().is_some(),
            armor: m.fitted_armor(),
            kind: worn.map(|(def, _)| def.id.clone()),
            weight_mg: self.animal_gear_weight(m),
            capacity_mg: m.definition?.capacity(),
            protection,
        })
    }

    fn armor_target(&self, dir: Direction) -> Option<usize> {
        if !self.native_pet_armor_enabled() {
            return None;
        }
        let index = self.adjacent_companion(dir)?;
        self.zombies[index].leash_pet().then_some(index)
    }

    fn compatible_armor(&self, m: &Monster<'_>, it: ItemInstance) -> bool {
        it.count == 1
            && self.item_definition(it.kind).is_some_and(|d| {
                !d.count_by_charges
                    && d.pet_armor
                        .as_ref()
                        .zip(m.definition)
                        .is_some_and(|(a, def)| a.fits(def))
            })
    }

    pub fn pet_armor_actions(&self, dir: Direction) -> Vec<PetArmorAction> {
        let Some(index) = self.armor_target(dir) else {
            return vec![];
        };
        let pet = &self.zombies[index];
        if pet.armored() {
            return if self.can_drop_at(pet.position)
                && (pet.original_armor().is_some() || pet.fitted_armor().is_some())
            {
                vec![PetArmorAction::Remove]
            } else {
                vec![]
            };
        }
        let remaining = pet
            .definition
            .map_or(0, |d| d.capacity())
            .saturating_sub(self.animal_gear_weight(pet));
        self.instances().filter(|it| self.compatible_armor(pet,*it)
            && self.conjured_seconds(it.id).is_none()
            && it.position.map_or_else(|| !it.equipped || self.can_drop_at(self.player)&&self.drop_cost(it.id,1).is_ok(),
                                        |p|self.can_access_items(p))
            // monexamine::add_armor rejects equality as well as excess.
            && self.dimensions(*it).0 < remaining)
            .map(|it|PetArmorAction::Equip(it.id)).collect()
    }

    /// Removing armor drops it on the animal's square. The fitted bag,
    /// tack and rope stay on the animal with the same physical identities.
    pub fn interact_pet_armor(&mut self, dir: Direction, action: PetArmorAction) -> Result<u32> {
        let index = self.armor_target(dir).context("no adjacent pet")?;
        ensure!(
            self.pet_armor_actions(dir).contains(&action),
            "unavailable pet armor action"
        );
        let load = self.load();
        let elapsed = self.elapsed_cost(HANDLING);
        let mut next = self.clone();
        let pet = &self.zombies[index];
        let mut change = pet.timers.pet_armor.unwrap_or_default();
        match action {
            PetArmorAction::Equip(id) => {
                if next.instance(id).is_some_and(|it| it.equipped) {
                    ensure!(
                        matches!(next.drop_item(id, 1, next.player), Outcome::Dropped(_)),
                        "cannot release pet armor"
                    );
                }
                next.store_cargo(id)?;
                change.fitted = Some(id);
            }
            PetArmorAction::Remove => {
                if let Some(id) = change.fitted.take() {
                    next.drop_stored_items(self.active_zone(), pet.position, std::iter::once(id));
                } else {
                    let item = pet.original_armor().context("missing original pet armor")?;
                    next.place_bn_stack(pet.position, std::slice::from_ref(item))?;
                    change.removed = true;
                }
            }
        }
        next.zombies[index].timers.pet_armor = (change != ArmorChange::default()).then_some(change);
        next.clear_action_feedback();
        next.reset_aim();
        next.advance_clock(Outcome::Waited, HANDLING, elapsed, load);
        *self = next;
        Ok(HANDLING)
    }

    pub(in crate::world) fn validate_pet_armor(&self, cargo: &mut HashSet<u64>) -> Result<()> {
        for m in self
            .zombies
            .iter()
            .chain(self.zones.parked.values().flat_map(|z| &z.monsters))
        {
            let Some(change) = m.timers.pet_armor else {
                continue;
            };
            let original = m.native.as_ref().is_some_and(|n| n.armor_index.is_some());
            let converted = self.fungal_monsters_enabled()
                && m.definition.is_some_and(|d| d.species.contains("FUNGUS"));
            ensure!(
                self.native_pet_armor_enabled()
                    && m.summon.is_none()
                    && (m.leash_pet() || converted || self.lapsed_pay_bot(m))
                    && change != ArmorChange::default()
                    && change.removed == original
                    && (original || !m.native.as_ref().is_some_and(|n| n.has_armor)),
                "invalid pet armor state"
            );
            if let Some(id) = change.fitted {
                let it = self.cargo_item(id).context("missing pet armor")?;
                ensure!(
                    cargo.insert(id)
                        && (self.compatible_armor(m, it)
                            || converted
                                && self
                                    .item_definition(it.kind)
                                    .is_some_and(|d| d.pet_armor.is_some() && !d.count_by_charges)),
                    "invalid fitted pet armor"
                );
            }
        }
        Ok(())
    }
}
